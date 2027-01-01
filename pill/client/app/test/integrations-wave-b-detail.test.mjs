// Settings → Integrations, Wave B, Surface C (INTEGRATIONS_UNIFIED_SPEC 7): one integration's page, a profile's, a
// plugin's, a place's access and a new routine from a trigger. No page: the pure parts are read from their sources (a
// `.tsx` module compiled with its JSX and its imports stood in for, the catalog given for real), and what the screens
// send and say is read from the source text.
//
// Pinned here: Ruling 42's switch drawn only where every machine that keeps it holds calls from elsewhere in its own
// sandbox, with the honest sentence in its place; the level control built from the levels the manifest offers alone
// (#11966); a raise asks for a sign-in and a lower level applies at once; a machine for each profile on the four
// entries of Rulings 8 and 43; the Git section; Disconnect's list of what stops; no mid-dot; the locked copy.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { FEATURES_STUB, load } from "./ts.mjs";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), {}, AS_MARKUP);

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/**
 * Imports `src/<rel>.tsx` with no page: its JSX draws nothing (or what `h` makes of it), every import is `stub` but those
 * named in `real`; `tail` is added to the module's end.
 */
async function loadTsx(rel, real = {}, { h = "() => null", tail = "" } = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__wbc_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-wbc-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = ${h}; const __F = () => null;\n${body}\n${tail}`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const C = await load("settings/integrations/catalog");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const byId = (id) => CAT.find((e) => e.id === id);
/** A shipped manifest's entry, one held back from the catalog too (`HIDDEN_CATALOG_IDS`): its page is drawn once it is shown in the catalog again. */
const shipped = (id) => C.toEntry(BUNDLED_MANIFESTS.find((m) => m.folder === id));

const A = await loadTsx("settings/integrations/AccessSheet", { "./catalog": C, "../../ui": { str }, "../../shell/refusals": { plainWords: (r, f) => r || f } });
const D = await loadTsx("settings/integrations/Detail", { "./catalog": C, "../../ui": { str }, "./AccessSheet": A, "../../i18n/join": await load("i18n/join") });
const P = await loadTsx("settings/integrations/Profile", { "./catalog": C, "../../ui": { str }, "./AccessSheet": A, "./Detail": D });
const R = await loadTsx("settings/integrations/TriggerRoutineSheet", { "./catalog": C, "./AccessSheet": A });
const G = await loadTsx("settings/integrations/PluginDetail", { "./catalog": C, "./AccessSheet": A, "./Detail": D, "./PluginRuns": await loadTsx("settings/integrations/PluginRuns", { "./catalog": C }) });
/** The plugin's machine's gate, over what api.ts says of a machine (`caps`, by its id). */
const machineGate = (caps = {}) => {
  globalThis.__pluginGateCaps = caps;
  return load("settings/integrations/pluginMachine", {
    // As api.ts says them (integrations-wave-b-wire.test.mjs holds its own).
    "./api": `const caps = globalThis.__pluginGateCaps, nodeCapabilities = (n) => caps[n], sandboxesIntegrations = (n) => caps[n]?.sandboxes_integrations === true, hostConnected = (m) => (m && m.heard !== false ? m.connected : undefined), hostBlocked = (c, connected) => (connected === false || c?.online === false ? "offline" : c ? "cannot" : "unknown");`,
  });
};
const M = await machineGate();

const FILES = ["Detail", "Profile", "AccessSheet", "TriggerRoutineSheet", "PluginDetail"].map((f) => `settings/integrations/${f}.tsx`);
const ALL = FILES.map((f) => [f, source(f)]);
const detail = source("settings/integrations/Detail.tsx");
const profile = source("settings/integrations/Profile.tsx");
const sheet = source("settings/integrations/AccessSheet.tsx");
const routine = source("settings/integrations/TriggerRoutineSheet.tsx");
const plugin = source("settings/integrations/PluginDetail.tsx");

const mac = (id, name, connected = true) => ({ id, name, os: "macOS", connected, hub: false, sandboxes: false, screen: true });
const prof = (o) => ({ id: "p1", integration_id: "github", name: "Work", slug: "work", capability_tier: "standard", ...o });

// ------------------------------------------------------------------ Ruling 42: the switch, and the sentence in its place

test("Ruling 42: the switch is drawn only where every machine that keeps it holds calls in its own sandbox", () => {
  assert.deepEqual(D.othersGate([], () => true), { open: false, cannot: [] }, "nothing keeps it: no switch");
  assert.deepEqual(D.othersGate(["n1"], () => false), { open: false, cannot: ["n1"] });
  assert.deepEqual(D.othersGate(["n1", "n2"], (n) => n === "n1"), { open: false, cannot: ["n2"] }, "one machine that cannot closes it");
  assert.deepEqual(D.othersGate(["n1", "n2"], () => true), { open: true, cannot: [] });
  // The page asks the foundation, strictly, and draws the switch only inside the open gate.
  assert.match(detail, /othersGate\(hosts\(\), \(n\) => entryLetsIn\(e\(\), n, machines\(\), machines\.loaded\(\), sandboxesIntegrations\)\)/);
  // `#26009`: a tool waits on its machine's sandbox; an MCP server (Dia) does not; a machine that is gone never lets in.
  const ms = [{ id: "n1" }];
  const cli = { raw: { runtime: { mode: "cli" } } };
  const mcp = { raw: { runtime: { mode: "stdio_mcp" } } };
  assert.equal(D.entryLetsIn(cli, "n1", ms, true, () => false), false);
  assert.equal(D.entryLetsIn(cli, "n1", ms, true, () => true), true);
  assert.equal(D.entryLetsIn(mcp, "n1", ms, true, () => false), true, "an MCP server is reached through the bridge");
  assert.equal(D.entryLetsIn(mcp, "gone", ms, true, () => true), false, "a machine that is gone never lets in");
  // `#62133` P2-1: Windows before its administrator setup holds an offline tool alone: the gate asks for that tool's word.
  const held = (word) => (_node, offline) => word === "all" || (word === "offline" && offline);
  const pandoc = { raw: { runtime: { mode: "cli", offline: true } } };
  assert.equal(D.entryLetsIn(pandoc, "n1", ms, true, held("offline")), true, "an offline tool");
  assert.equal(D.entryLetsIn(cli, "n1", ms, true, held("offline")), false, "a networked one, or one an older hub says nothing of");
  assert.equal(D.entryLetsIn(pandoc, "n1", ms, true, held("none")), false);
  assert.equal(D.entryLetsIn(pandoc, "gone", ms, true, held("all")), false);
  assert.equal(M.pluginLetsIn({ runs: { mode: "cli", offline: true } }, "n1", ms, true, held("offline")), true, "a plugin alike");
  assert.equal(M.pluginLetsIn({ runs: { mode: "cli" } }, "n1", ms, true, held("offline")), false);
  assert.equal(D.entryLetsIn(mcp, "unheard", ms, false, () => undefined), true, "before the machines have come, never said gone");
  // Where the gate is shut the switch is drawn off and disabled (one already on can still be turned off), with the
  // honest sentence under it, muted.
  assert.match(detail, /const Others = \(\) => <LSwitch name="Other machines and sandboxes" checked=\{on\(\)\} disabled=\{!gate\(\)\.open && !on\(\)\} onChange=\{flip\} \/>;/);
  assert.match(detail, /const othersLine = \(\) => \(gate\(\)\.open \? othersSays\(e\(\), on\(\), listed\(\)\) : othersCannot\(/);
  assert.match(detail, /<p class=\{gate\(\)\.open \? "um-int-say" : "um-int-say um-int-cannot"\}>\{othersLine\(\)\}<\/p>/);
  assert.equal(detail.match(/name="Other machines and sandboxes"/g).length, 1, "one switch, never a broken one elsewhere");
  // Drawn for a machine's own entry (each profile's machine) and for one a single machine runs (GitHub), alike.
  assert.equal(detail.match(/<Others \/>/g).length, 2);
  // On by default, as the hub reads it: only the owner's `proxy_allowed: false` on the connection turns it off.
  assert.match(detail, /const on = \(\) => othersOn\(props\.k\);/);
});

test("#19563: a machine that is offline or not heard from yet is never said to be one that cannot", () => {
  const yb = byId("your-browser");
  const docker = byId("docker");
  const as = (why, ...names) => names.map((name) => ({ name, why }));
  // Nothing keeps it yet: the old sentence.
  assert.equal(D.othersCannot(docker, [], []), "Once a profile is on a machine, other machines can be let in here. Only threads on a profile's own machine can use it.");
  // Not heard yet (the catalog has not answered, or failed): said as that, never as a "cannot".
  assert.equal(D.othersCannot(docker, as("unknown", "Mac mini"), ["Mac mini"]), "Pill has not heard yet whether Mac mini can hold calls from other machines. Only threads on Mac mini can use it.");
  assert.equal(D.othersCannot(yb, as("unknown", "Mac mini", "Build box"), ["Mac mini", "Build box"]), "Pill has not heard yet whether Mac mini and Build box can hold calls from other machines. Only threads on a browser's own machine can use it.");
  // Offline: Pill cannot confirm, one machine or more.
  assert.equal(D.othersCannot(docker, as("offline", "Mac mini"), ["Mac mini"]), "Mac mini is offline, so Pill cannot confirm whether it can hold calls from other machines yet. Only threads on Mac mini can use it.");
  assert.equal(D.othersCannot(yb, as("offline", "Mac mini", "Build box"), ["Mac mini", "Build box"]), "Mac mini and Build box are offline, so Pill cannot confirm whether they can hold calls from other machines yet. Only threads on a browser's own machine can use it.");
  // Mixed: each machine for its own reason, the machines' own no first, "who may use it" said once at the end.
  const mixed = D.othersCannot(yb, [...as("offline", "Build box"), ...as("cannot", "Mac mini"), ...as("unknown", "Studio")], ["Mac mini", "Build box", "Studio"]);
  assert.equal(mixed, "Mac mini cannot hold calls from other machines in its own sandbox yet. Build box is offline, so Pill cannot confirm whether it can hold calls from other machines yet. Pill has not heard yet whether Studio can hold calls from other machines. Only threads on a browser's own machine can use it.");
  // The page gives each machine its reason from the catalog and the health; the gate itself stays strict (Ruling 42).
  assert.match(detail, /why: gone \? \("gone" as const\) : hostBlocked\(nodeCapabilities\(id\), hostConnected\(m\)\)/);
  assert.match(detail, /othersCannot\(e\(\), blocked\(\), listed\(\), on\(\) && triggersOutside\(e\(\)\) \? e\(\)\.name : ""\)/);
  assert.match(detail, /disabled=\{!gate\(\)\.open && !on\(\)\}/, "fail closed whatever the reason");
  assert.match(detail, /const catalog = useCatalog\(\);\n  const e = \(\) => props\.entry;\n  \/\/ No machine named at all/, "Runs on asks for the catalog (a read that failed is asked again)");
});

test("#19691 M4: a machine that is gone is counted, never named, and never said to be not heard from", () => {
  const yb = byId("your-browser");
  const docker = byId("docker");
  const as = (why, ...names) => names.map((name) => ({ name, why }));
  // m6: with no machine still listed keeping it, who may use it goes unsaid (no machine runs it).
  assert.equal(D.othersCannot(docker, as("gone", "a machine that is gone"), []), "A machine that keeps it is gone, so other machines cannot be let in.");
  assert.equal(D.othersCannot(yb, as("gone", "a machine that is gone", "a machine that is gone"), []), "2 machines that keep it are gone, so other machines cannot be let in.");
  const mixed = D.othersCannot(docker, [...as("gone", "a machine that is gone"), ...as("cannot", "Mac mini")], ["Mac mini"]);
  assert.equal(mixed, "A machine that keeps it is gone, so other machines cannot be let in. Mac mini cannot hold calls from other machines in its own sandbox yet. Only threads on Mac mini can use it.");
  for (const said of [D.othersCannot(docker, as("gone", "a machine that is gone"), []), mixed]) assert.doesNotMatch(said, /whether a machine that is gone|threads on a machine that is gone/);
  // Gone only once the machines have come: before then, every machine only looks missing.
  assert.match(detail, /const listed = \(\) => hosts\(\)\.flatMap\(\(id\) => machines\(\)\.find\(\(m\) => m\.id === id\)\?\.name \?\? \[\]\);/);
  // m2a: before then, an unlisted machine is "its machine", never "a machine that is gone".
  assert.match(detail, /const gone = !m && machines\.loaded\(\);/);
  assert.match(detail, /name: m\?\.name \?\? \(gone \? machineIn\(machines\(\), id\) : UNHEARD_HOST\(\)\)/);
  assert.equal(D.UNHEARD_HOST(), "its machine");
  assert.equal(D.othersCannot(docker, as("unknown", "its machine"), []), "Pill has not heard yet whether its machine can hold calls from other machines.");
});

test("#19691 m3: before the workspace's health has come, no machine is called not answering or not connected", () => {
  const yb = byId("your-browser");
  const docker = byId("docker");
  const k = { id: "k", integration_id: "your-browser", default_node_id: "mini" };
  const prof = (o = {}) => ({ id: "p", integration_id: "your-browser", slug: "p", name: "P", node_id: "mini", level: "standard", ...o });
  const cold = { ...mac("mini", "Mac mini", false), heard: false };
  const away = mac("mini", "Mac mini", false);
  assert.notEqual(D.profileState(yb, k, prof(), [cold]).word, "Needs attention", "not heard: no fault");
  assert.deepEqual(D.profileState(yb, k, prof(), [away]), { word: "Needs attention", fault: true, detail: "Not answering" }, "heard, and away");
  assert.equal(P.signInState(yb, k, prof(), [cold]).word, "Connected");
  assert.deepEqual(P.signInState(yb, k, prof(), [away]), { word: "Needs attention", why: "Not answering", fault: true });
  assert.deepEqual(C.eligible(docker, [cold]).map((n) => n.why), [""], "never 'Not connected' before it is known");
  assert.deepEqual(C.eligible(docker, [away]).map((n) => n.why), ["Not connected"]);
  const plug = { id: "x", name: "X", line: "", type: "cli", state: "ok", node: "mini" };
  assert.equal(C.pluginHealth(plug, [cold]).word, "Connected");
  assert.equal(C.pluginHealth(plug, [away]).status, "Not answering");
  // Not listed: gone once the machines have come, on its way before.
  assert.deepEqual([C.pluginHealth(plug, []).status, C.pluginHealth(plug, [], false).word], ["Not answering", "Connected"]);
  assert.equal(C.pluginHealth({ ...plug, state: "test" }, [], false).status, "Waiting for approval", "what else holds it is said");
  const kd = { id: "kd", integration_id: "docker", default_node_id: "mini" };
  assert.doesNotMatch(C.health(docker, kd, [prof({ integration_id: "docker" })], [cold]).why ?? "", /not connected/, "health says nothing of a machine not known yet");
});

test("Ruling 42: what the page says, switch on, off, or not yet possible", () => {
  const yb = byId("your-browser");
  const docker = byId("docker");
  const no = (...names) => names.map((name) => ({ name, why: "cannot" }));
  assert.equal(D.othersCannot(docker, no("Mac mini"), ["Mac mini"]), "Mac mini cannot hold calls from other machines in its own sandbox yet. Only threads on Mac mini can use it.");
  assert.equal(D.othersCannot(yb, no("Mac mini", "Build box"), ["Mac mini", "Build box"]), "Mac mini and Build box cannot hold calls from other machines in their own sandbox yet. Only threads on a browser's own machine can use it.");
  assert.equal(D.othersSays(yb, false, ["Sam's MacBook Pro"]), "Only threads on Sam's MacBook Pro can use it.");
  assert.equal(D.othersSays(yb, true, ["Sam's MacBook Pro"]), "Agents on other machines and in cloud sandboxes use it through Pill. Your sign-ins never leave the browser.");
  const ask = D.othersAsk(yb, 2);
  assert.equal(ask.title, "Let other machines use Your Browser?");
  assert.equal(ask.lead, "Agents that run on another machine or in a cloud sandbox can then work in these browsers, signed in as you. They still need access to a profile.");
  assert.equal(D.othersAsk(docker, 0).title, "Let other machines use Docker?");
  // Turning it on asks first and the switch goes back until it is agreed; turning it off holds at once.
  assert.match(detail, /if \(on\) \{\s*setAskWhy\(""\);\s*setAsking\(true\);\s*return true;\s*\}\s*return wroteOf\(await updateConnection\(\{ connection: props\.k\.id, proxy_allowed: false \}\)\);/);
  assert.match(detail, /updateConnection\(\{ connection: props\.k\.id, proxy_allowed: true \}\)/);
  for (const id of ["your-browser", "docker", "tailscale"]) assert.equal(byId(id).proxyOptIn, true, `${id} is one of Ruling 42's three`);
  // A machine's own entry says it acts with that machine's access; any other says only who can then reach it.
  assert.match(D.othersAsk(docker, 0).lead, /^Docker acts with this machine's own access\. Agents that run on another machine or in a cloud sandbox can then use it here through Pill, held in its sandbox\. They still need access to it\.$/);
  assert.equal(D.othersAsk(byId("github"), 1).lead, "Agents that run on another machine or in a cloud sandbox can then use it through Pill. They still need access to a profile.");
  // A machine's own MCP server (Dia, FreeCAD) runs on its machine through Pill's bridge, never "held in its sandbox".
  for (const id of ["dia", "freecad"]) {
    assert.equal(byId(id).raw.runtime.mode, "stdio_mcp", id);
    assert.equal(D.othersAsk(byId(id), 0).lead, `${byId(id).name} acts with this machine's own access. Agents that run on another machine or in a cloud sandbox can then use it on this machine through Pill. They still need access to it.`);
    assert.doesNotMatch(D.othersAsk(byId(id), 1).lead, /sandbox\b.*held|held in its sandbox/, id);
  }
  // A machine's own tool is held in its sandbox: Docker whole, Tailscale but for its triggers.
  assert.match(D.othersAsk(byId("docker"), 0).lead, /use it here through Pill, held in its sandbox\./);
  assert.match(D.othersAsk(byId("tailscale"), 0).lead, /use it here, sandboxed except for its triggers\./);
});

test("default on (#26009): every entry is reachable from other machines unless its owner turns it off, never off the hub's proxy_opt_in", () => {
  // A manifest can no longer shut it: every entry is open to other machines and sandboxes by default.
  for (const e of CAT) assert.equal(e.proxyAllowed, true, e.id);
  // Every entry a machine runs keeps the owner's switch, a machine's own (Docker, Dia) included.
  for (const id of ["appdrop", "your-browser", "docker", "tailscale", "dia", "freecad", "azure", "vercel", "stripe-link", "ffmpeg", "openscad", "resend", "github"]) assert.equal(byId(id).proxyOptIn, true, `${id}: the owner's switch`);
  // A vendor's own server runs nowhere of ours: no switch (the hub calls it itself, for every machine).
  for (const e of CAT.filter((x) => x.tier === "remote")) assert.equal(e.proxyOptIn, false, e.id);
  // A manifest that says no is still on: the hub's `Entry::proxy_allowed` is always true.
  const shut = C.toEntry({ ...BUNDLED_MANIFESTS.find((m) => m.folder === "ffmpeg"), runtime: { ...BUNDLED_MANIFESTS.find((m) => m.folder === "ffmpeg").runtime, proxy_allowed: false } });
  assert.deepEqual([shut.proxyAllowed, shut.proxyOptIn], [true, true]);
  // The catalog never reads proxy_opt_in (the plugin's own default, true for any_node), from the roster or the hub.
  assert.doesNotMatch(source("settings/integrations/catalog.ts"), /runtime\?\.proxy_opt_in|\.proxy_opt_in ===/);
  assert.match(source("settings/integrations/catalog.ts"), /proxyAllowed: true,/);
  const odd = C.toEntry({ ...BUNDLED_MANIFESTS.find((m) => m.folder === "docker"), runtime: { ...BUNDLED_MANIFESTS.find((m) => m.folder === "docker").runtime, proxy_opt_in: false } });
  assert.equal(odd.proxyOptIn, true, "docker keeps its switch whatever proxy_opt_in says");
  // The switch's word: nothing said is on; the owner's false is the only off.
  assert.deepEqual([D.othersOn(undefined), D.othersOn({}), D.othersOn({ proxy_allowed: true }), D.othersOn({ proxy_allowed: false })], [true, true, true, false]);
});

test("#14665 P2-1: an entry's switch starts on, and the owner turns it off at once", () => {
  const resend = byId("resend");
  const studio = [mac("m", "Mac Studio")];
  // Nothing said on the connection: the manifest's word, so on, and the page says agents elsewhere use it.
  assert.equal(D.othersSays(resend, true, ["Mac Studio"]), "Agents on other machines and in cloud sandboxes use it through Pill. It always runs on Mac Studio.");
  // The owner's off wins over the manifest, as the hub's `proxy_allowed_for` reads it.
  assert.equal(D.othersSays(resend, D.othersOn({ default_node_id: "m", proxy_allowed: false }), ["Mac Studio"]), "Only threads on Mac Studio can use it.");
  // The switch reads the connection (on unless it says false); off writes `proxy_allowed: false` with no confirm; and
  // one that is on is never disabled, so it can be turned off even where a machine cannot hold calls from elsewhere.
  assert.match(detail, /const on = \(\) => othersOn\(props\.k\);/);
  assert.match(detail, /return wroteOf\(await updateConnection\(\{ connection: props\.k\.id, proxy_allowed: false \}\)\);/);
  assert.match(detail, /<LSwitch name="Other machines and sandboxes" checked=\{on\(\)\} disabled=\{!gate\(\)\.open && !on\(\)\} onChange=\{flip\} \/>/);
  // The catalog keeps the switch on every entry a machine runs.
  assert.match(source("settings/integrations/catalog.ts"), /proxyOptIn: tier !== "remote",/);
  // An access request reads the same word: only the owner's off is ever said to keep it to its own machine.
  // (P2-4: from elsewhere is read apart from the switch, so the Remote cap is said whether it is on or off.)
  assert.match(source("settings/integrations/AccessRequestCard.tsx"), /if \(!remote\(\) \|\| !k \|\| k\.proxy_allowed !== false\) return "";/);
  assert.doesNotMatch(source("settings/integrations/AccessRequestCard.tsx"), /proxyAllowed/, "never the manifest's word");
});

// ------------------------------------------------------------------ levels (#11966)

test("the level control is built from the levels the manifest offers, and from nothing else", () => {
  assert.deepEqual(P.levelChoices(byId("tailscale")).map((o) => o.value), ["read_only"]);
  assert.deepEqual(P.levelChoices(byId("your-browser")).map((o) => o.value), ["read_only", "standard"]);
  assert.deepEqual(P.levelChoices(byId("github")).map((o) => o.name), ["Read-only", "Standard", "Admin"]);
  assert.deepEqual(P.levelChoices({ levels: [] }), []);
  assert.match(profile, /<SegRow name="Level" value=\{level\(\)\} options=\{levelChoices\(props\.entry\)\}/);
  assert.deepEqual(P.levelChoices(shipped("vdirsyncer")).map((o) => o.value), ["standard"]);
  assert.doesNotMatch(profile, /\bLEVELS\b/, "never the full list of levels");
  // A place's choices too: never past the profile's own, and only what is offered.
  assert.deepEqual(A.levelsUpTo(["read_only", "standard", "admin"], "standard"), ["read_only", "standard"]);
  assert.deepEqual(A.levelsUpTo(["read_only", "standard"], "admin"), ["read_only", "standard"]);
  assert.match(sheet, /levelsUpTo\(offered\(\), p\(\)\.capability_tier\)\.map\(levelOption\)/);
  assert.match(sheet, /options=\{offered\(\)\.map\(levelOption\)\}/);
});

test("raising a level asks for a sign-in first; lowering it applies at once", () => {
  assert.equal(P.levelChange("read_only", "standard"), "sign-in");
  assert.equal(P.levelChange("standard", "admin"), "sign-in");
  assert.equal(P.levelChange("admin", "read_only"), "now");
  assert.equal(P.levelChange("standard", "standard"), "same");
  const r = P.raiseSays(byId("github"), { name: "Work" }, "admin");
  assert.equal(r.title, "Raise Work to Admin?");
  assert.equal(r.ok, "Sign in again");
  assert.match(r.lead, /GitHub must grant more, so Work signs in again\./);
  // The sign-in runs at the level asked for (P2-6), and the sheet writes it once that has answered: never from here,
  // where a refusal had nobody to say it.
  assert.match(profile, /openSetup\(\{ integration: props\.entry\.id, again: props\.p\.id, level: to \}\)/);
  assert.doesNotMatch(profile, /onDone:/);
  assert.match(profile, /<Menu\s+label="Add a limit in"/, "Add a limit is the kit's menu");
});

test("a profile that signs in to nothing is raised with no word of a sign-in; lowering it is as any other's", () => {
  assert.equal(P.levelChange("read_only", "standard", false), "raise");
  assert.equal(P.levelChange("admin", "standard", false), "now");
  assert.equal(P.levelChange("standard", "standard", false), "same");
  assert.deepEqual(P.raiseSays(shipped("opentofu"), { name: "Work" }, "standard", false), { title: "Raise Work to Standard?", lead: "Places set to Every profile also rise, up to their limit. Others keep the level set under Access.", ok: "Raise" });
  for (const to of ["standard", "admin"]) assert.doesNotMatch(Object.values(P.raiseSays(shipped("opentofu"), { name: "Work" }, to, false)).join(" "), /sign|grant/i);
  // What it says of places is so. Given by name, the profile is worth no more there once raised than before.
  for (const [id, from, to, given] of [["foundry", "standard", "admin", "standard"], ["foundry", "read_only", "standard", "read_only"], ["opentofu", "read_only", "standard", "read_only"]]) {
    const policy = { all_profiles: false, profiles: [{ profile: "ipf_1", max_capability_tier: given }] };
    const at = (tier) => A.namedLevel(policy, { id: "ipf_1", capability_tier: tier }, C.offeredLevels(shipped(id)));
    assert.equal(at(to), at(from), `${id}, ${from} to ${to}`);
  }
  // Set to Every profile, the place rises with it, to its own limit and no further.
  for (const [from, to, limit, then] of [["read_only", "standard", "admin", "standard"], ["standard", "admin", "admin", "admin"], ["read_only", "admin", "standard", "standard"], ["standard", "admin", "standard", "standard"]]) {
    const at = (tier) => C.accessOf({ all_profiles: true, max_capability_tier: limit }, [{ id: "ipf_1", capability_tier: tier }]).map((x) => x.level);
    assert.deepEqual([at(from), at(to)], [[from], [then]], `${from} to ${to}, at most ${limit}`);
  }
});

// Can do as drawn: each element is kept as a plain `{ tag, props, kids }`, and the page's signals live in `cells`, so a
// press is followed by a second draw that shows what it changed.
let cells = [];
let cell = 0;
const createSignal = (first) => {
  const at = cell++;
  if (!(at in cells)) cells[at] = first;
  return [() => cells[at], (v) => (cells[at] = typeof v === "function" ? v(cells[at]) : v)];
};
const opened = [];
const written = [];
const toasts = [];
/** What the hub answers a write of a profile: taken, but where a test says otherwise. */
let hubSays = async () => ({ ok: true });
let policies = [];
const settle = () => new Promise((done) => setTimeout(done, 0));
const named = (...names) => Object.fromEntries(names.map((n) => [n, n]));
/** The app's own late answers (lateAnswer.ts), their toasts kept beside the page's; `leave` is the page's cleanups. */
const lateKit = (globalThis.__wbcLate = { toasts, down: [], leave: [] });
const LATE = await load("settings/integrations/lateAnswer", {
  "solid-js": "const createRoot = (f) => f(() => {}), onCleanup = (f) => void globalThis.__wbcLate.leave.push(f);",
  "../../kit": "const toast = (t) => void globalThis.__wbcLate.toasts.push(t), dismissToast = (id) => void globalThis.__wbcLate.down.push(id), onAddressChange = () => {};",
});
const CD = await loadTsx(
  "settings/integrations/Profile",
  {
    "./catalog": C,
    "../../ui": { str },
    "./AccessSheet": A,
    "./Detail": D,
    "solid-js": { ...named("Show", "For"), createSignal },
    "../../kit": { ...named("Confirm", "Menu", "Seg"), toast: (t) => toasts.push(t) },
    "../../shell/refusals": { plainWords: (reason, or) => reason || or },
    "./lateAnswer": LATE,
    "../DetailParts": named("LActs", "LRow", "LRows", "LSection"),
    "../Form": { ...named("LWords"), uid: (base) => `${base}-1` },
    "./parts": { Scopes: "Scopes", permissionsFor: (way, l) => way?.permissions?.[l] ?? [] },
    "./launch": { openSetup: (a) => opened.push(a) },
    "./api": { integrationRows: () => ({ policies: () => policies, profiles: () => [] }), profileUpdate: (a) => (written.push(a), hubSays(a)) },
  },
  { h: "(tag, props, ...kids) => ({ tag, props: props ?? {}, kids })", tail: "export { CanDo as __CanDo, SegRow as __SegRow };" },
);
/** What the page shows of a drawn part: a `Show` gives its children or its fallback, never both. */
const shown = (n) => {
  if (Array.isArray(n)) return n.flatMap(shown);
  if (!n || typeof n !== "object") return [];
  if (n.tag === "Show") return shown(n.props.when ? n.kids : n.props.fallback);
  return [n, ...shown(n.kids)];
};
const canDo = (entry, tier, { places = [], provider, grants = [] } = {}) => {
  cells = [];
  policies = grants;
  opened.length = written.length = toasts.length = lateKit.down.length = lateKit.leave.length = 0;
  hubSays = async () => ({ ok: true });
  const draw = () => {
    cell = 0;
    const all = shown(CD.__CanDo({ entry: typeof entry === "string" ? shipped(entry) : entry, p: prof({ id: "ipf_1", name: "Work", capability_tier: tier, ...(provider ? { provider } : {}) }), places }));
    return { level: all.find((n) => n.tag === "LRow" && n.props.name === "Level")?.props, seg: all.find((n) => n.tag === CD.__SegRow), confirm: all.find((n) => n.tag === "Confirm" && n.props.ok !== "Lower").props, lowering: all.find((n) => n.tag === "Confirm" && n.props.ok === "Lower").props, limits: all.some((n) => n.tag === "Menu" && n.props.label === "Add a limit in"), lower: all.find((n) => n.tag === "p")?.kids.join(""), says: all.find((n) => n.tag === "Scopes").props.lines };
  };
  return draw;
};

test("Can do says what the level lets it do: the way's words, else the level's plain line, never what its key was ticked with", () => {
  assert.ok(canDo("github", "admin")().says.includes("Delete repositories and packages"));
  assert.deepEqual(canDo("kubectl", "read_only")().says, ["Reads only"]);
  assert.deepEqual(canDo("kubectl", "standard")().says, ["Reads and makes changes"]);
  assert.deepEqual(canDo("kubectl", "admin")().says, ["Full access"]);
  // Buildkite's key page is ticked "Pipelines, Builds: Read and Write"; its profile says what agents can do with it.
  const buildkite = canDo("buildkite", "standard")().says;
  assert.ok(buildkite.includes("Start, retry, cancel and unblock builds") && !buildkite.some((l) => /: Read/.test(l)));
  // Its key's own page is ticked "Read & Write"; what that lets agents do is the way's to say.
  const hetzner = canDo("hetzner-cloud", "admin")().says;
  assert.ok(hetzner.includes("Create, resize, rebuild, stop and delete servers") && !hetzner.includes("Read & Write"));
  // A level no longer offered lets it do nothing until it is raised.
  assert.deepEqual(canDo("vdirsyncer", "read_only")().says, []);
  assert.deepEqual(canDo("quarto", "read_only")().says, []);
  // "Reads only" under the one level "Read-only" says it twice.
  assert.deepEqual(canDo("ashby", "read_only")().says, []);
  // Kept above what is offered now, it says what the highest level offered does.
  const standard = canDo("linear", "standard")().says;
  assert.ok(standard.includes("Comment on issues as you"));
  assert.deepEqual(canDo("linear", "admin")().says, standard);
  assert.deepEqual(canDo("buildkite", "admin")().says, buildkite);
  assert.deepEqual(canDo("attio", "admin")().says, ["Reads and makes changes"]);
});

test("a profile kept under the one level offered says it cannot be used, and its button raises it through the confirm", async () => {
  const draw = canDo("vdirsyncer", "read_only");
  let at = draw();
  assert.equal(at.seg, undefined, "no choice of one");
  assert.equal(at.level.value, undefined, "never a level as if it were in use");
  assert.equal(at.level.line, "Agents cannot use this profile until you raise it.");
  assert.equal(at.level.end.tag, "button");
  assert.equal(at.level.end.kids.join(""), "Raise to Standard");
  assert.equal(at.confirm.open, false);
  at.level.end.props.onClick();
  at = draw();
  assert.equal(at.confirm.open, true, "asked first");
  assert.equal(at.confirm.title, "Raise Work to Standard?");
  assert.deepEqual([opened, written], [[], []], "nothing signed in or written yet");
  at.confirm.onOk();
  assert.equal(draw().confirm.open, false);
  assert.deepEqual(opened, [{ integration: shipped("vdirsyncer").id, again: "ipf_1", level: "standard" }]);
  assert.deepEqual([written, toasts], [[], []], "the level is the sheet's to write, once the sign-in has answered");
  // Called off: nothing is left asked.
  const again = canDo("vdirsyncer", "read_only");
  again().level.end.props.onClick();
  again().confirm.onCancel();
  assert.equal(again().confirm.open, false);
  assert.deepEqual([opened, written], [[], []]);
});

test("a profile kept under every one of several levels offered says so beside the choice, and either level raises it through the confirm", async () => {
  for (const entry of ["opentofu", "quarto"]) {
    const drawn = canDo(entry, "read_only")();
    assert.equal(drawn.level, undefined, `${entry}: the choice, not a row of one level`);
    assert.equal(drawn.seg.props.line, "Agents cannot use this profile until you choose a level.", entry);
    assert.equal(drawn.seg.props.value, "read_only", `${entry}: neither choice is taken`);
    assert.deepEqual(drawn.seg.props.options, [{ value: "standard", name: "Standard" }, { value: "admin", name: "Admin" }], entry);
    assert.deepEqual(drawn.says, [], `${entry}: it lets agents do nothing`);
    for (const [to, word] of [["standard", "Standard"], ["admin", "Admin"]]) {
      const draw = canDo(entry, "read_only");
      const ask = async () => {
        await draw().seg.props.onChange(to);
        const { confirm } = draw();
        assert.deepEqual([confirm.open, confirm.title], [true, `Raise Work to ${word}?`], `${entry}: asked first`);
        assert.deepEqual([opened, written], [[], []], `${entry}: nothing signed in or written yet`);
        return confirm;
      };
      // Called off: nothing is sent, and the choice still stands where it was.
      (await ask()).onCancel();
      assert.deepEqual([draw().confirm.open, draw().seg.props.value, opened, written], [false, "read_only", [], []], entry);
      const confirm = await ask();
      assert.doesNotMatch(`${confirm.title} ${confirm.lead} ${confirm.ok}`, /sign|grant/i, `${entry} signs in to nothing`);
      confirm.onOk();
      assert.deepEqual([draw().confirm.open, draw().confirm.busy], [true, true], `${entry}: up until the hub has answered`);
      confirm.onOk();
      await settle();
      assert.deepEqual([draw().confirm.open, draw().confirm.busy], [false, false]);
      assert.deepEqual(opened, [], `${entry}: no second sheet`);
      assert.deepEqual(written, [{ profile: "ipf_1", capability_tier: to }], `${entry}: written once, whatever is pressed meanwhile`);
      assert.deepEqual(toasts, [`Work raised to ${word}`]);
    }
  }
});

test("a raise the hub refuses is said in the confirm, which stays; never closed or toasted as raised, and pressed again it is written", async () => {
  const draw = canDo("opentofu", "read_only");
  const answers = [{ ok: false, reason: "The hub is busy." }, { ok: false }, { ok: true }];
  hubSays = async () => answers.shift();
  await draw().seg.props.onChange("standard");
  assert.equal(draw().confirm.why, "");
  for (const why of ["The hub is busy.", "Not saved."]) {
    draw().confirm.onOk();
    await settle();
    const { confirm } = draw();
    assert.deepEqual([confirm.open, confirm.busy, confirm.why, toasts, opened], [true, false, why, [], []]);
  }
  // Called off, then asked again: the old refusal is gone.
  draw().confirm.onCancel();
  await draw().seg.props.onChange("standard");
  assert.deepEqual([draw().confirm.open, draw().confirm.why], [true, ""]);
  draw().confirm.onOk();
  await settle();
  assert.deepEqual([draw().confirm.open, toasts, written.length], [false, ["Work raised to Standard"], 3]);
});

/** The hub's answers to writes, held until the test gives each. */
const heldAnswers = () => {
  const held = [];
  hubSays = () => new Promise((done) => held.push(done));
  return async (a) => {
    held.shift()(a);
    await settle();
  };
};
/** A late refusal's toast, as it reads. */
const lateToasts = () => toasts.map((t) => (typeof t === "string" ? t : [t.text, t.subtitle, t.tone]));

test("a raise refused after its confirm was closed is said in a toast, then once by the confirm when it is asked again", async () => {
  const draw = canDo("opentofu", "read_only");
  const answer = heldAnswers();
  // One page all along: its own late answers are kept by it.
  const page = draw();
  await page.seg.props.onChange("standard");
  page.confirm.onOk();
  page.confirm.onCancel();
  await answer({ ok: false, reason: "The hub is busy" });
  assert.equal(draw().confirm.open, false);
  assert.deepEqual(lateToasts(), [["Work was not raised to Standard.", "The hub is busy.", "fault"]]);
  await page.seg.props.onChange("standard");
  assert.deepEqual([draw().confirm.open, draw().confirm.why, lateKit.down], [true, "The hub is busy.", ["refused:ipf_1:level"]], "the confirm says it now, and the toast gives way");
  page.confirm.onCancel();
  await page.seg.props.onChange("standard");
  assert.equal(draw().confirm.why, "", "once");
});

test("an answer is its own confirm's alone: another level asked for meanwhile is neither told of it nor closed by it", async () => {
  for (const [ok, said] of [[false, ["Work was not raised to Standard.", "The hub is busy.", "fault"]], [true, "Work raised to Standard"]]) {
    const draw = canDo("opentofu", "read_only");
    const answer = heldAnswers();
    const page = draw();
    await page.seg.props.onChange("standard");
    page.confirm.onOk();
    page.confirm.onCancel();
    await page.seg.props.onChange("admin");
    assert.deepEqual([draw().confirm.title, draw().confirm.busy], ["Raise Work to Admin?", true], "one write at a time");
    await answer(ok ? { ok } : { ok, reason: "The hub is busy." });
    const { confirm } = draw();
    assert.deepEqual([confirm.open, confirm.title, confirm.why, confirm.busy], [true, "Raise Work to Admin?", "", false], `answered ${ok}`);
    assert.deepEqual(lateToasts(), [said]);
    // Its own press goes as any other.
    page.confirm.onOk();
    await answer({ ok: true });
    assert.deepEqual([draw().confirm.open, written.map((w) => w.capability_tier), toasts.at(-1)], [false, ["standard", "admin"], "Work raised to Admin"]);
  }
});

test("a raise refused once the page is left is said in a toast, its confirm open or not", async () => {
  // Another profile's page is another page: Can do is drawn anew for each, so one's answer never reaches the other's confirm.
  assert.match(profile, /<Show when=\{p\(\)\.id\} keyed>\s*<CanDo /);
  const draw = canDo("opentofu", "read_only");
  const answer = heldAnswers();
  const page = draw();
  await page.seg.props.onChange("standard");
  page.confirm.onOk();
  for (const leave of lateKit.leave) leave();
  await answer({ ok: false });
  assert.deepEqual(lateToasts(), [["Work was not raised to Standard.", undefined, "fault"]]);
});

test("a lower level refused late is said as a raise is, and never in a raise's confirm", async () => {
  // A hosted server's sign-in ends as its level drops, so lowering asks first; raising it signs in again.
  const draw = canDo("linear", "standard");
  const answer = heldAnswers();
  const page = draw();
  await page.seg.props.onChange("read_only");
  assert.deepEqual([draw().lowering.open, draw().confirm.open], [true, false]);
  page.lowering.onOk();
  await answer({ ok: false, reason: "The hub is busy" });
  assert.deepEqual([draw().lowering.open, draw().lowering.why, toasts], [true, "The hub is busy.", []]);
  page.lowering.onOk();
  page.lowering.onCancel();
  await answer({ ok: false, reason: "The hub is busy" });
  assert.deepEqual([draw().lowering.open, draw().confirm.why, lateToasts()], [false, "", [["Work was not lowered to Read-only.", "The hub is busy.", "fault"]]]);
  await page.seg.props.onChange("read_only");
  page.lowering.onOk();
  await answer({ ok: true });
  assert.deepEqual([draw().lowering.open, toasts.at(-1)], [false, "Work lowered to Read-only"]);
});

test("where an integration has several ways in, the one the profile took says whether its raise signs in", async () => {
  for (const [provider, ok] of [["site", "Sign in again"], ["local", "Raise"]]) {
    const draw = canDo(MIXED, "read_only", { provider });
    await draw().seg.props.onChange("admin");
    assert.equal(draw().confirm.ok, ok, provider);
    draw().confirm.onOk();
    await settle();
    assert.deepEqual([opened.length, written.length], provider === "site" ? [1, 0] : [0, 1], provider);
  }
});

test("a profile kept above every level offered shows the one it works at, and is limited only under that", async () => {
  const place = { kind: "project", project: "atlas" };
  const places = [{ key: "atlas", name: "Atlas", place }];
  /** Atlas given the profile at `max`. */
  const given = (id, max) => ({ places, grants: [{ place, integration_id: shipped(id).id, all_profiles: false, profiles: [{ profile: "ipf_1", max_capability_tier: max }] }] });
  const linear = canDo("linear", "admin", given("linear", "standard"));
  assert.deepEqual([linear().lower, linear().limits], [undefined, true], "Atlas has all it can give, and may be held to Read-only");
  assert.equal(linear().seg.props.value, "standard", "taken: never a choice with nothing in it");
  await linear().seg.props.onChange("standard");
  assert.deepEqual([linear().confirm.open, opened, written], [false, [], []], "the level it is at already");
  await linear().seg.props.onChange("read_only");
  assert.ok(linear().seg.props.value === "standard" && !linear().confirm.open);
  const low = canDo("linear", "admin", given("linear", "read_only"))();
  assert.deepEqual([low.lower, low.limits], ["Held lower in Atlas. Change it under Access.", false]);
  // One level offered: that one is said, never the Admin nothing here offers; and nothing is under it to limit a place to.
  const one = canDo("vdirsyncer", "admin", given("vdirsyncer", "standard"))();
  assert.deepEqual([one.level.value, one.level.line, one.level.end, one.limits], ["Standard", undefined, undefined, false]);
});

test("several levels offered, and the profile kept at one of them or above them all: no notice", () => {
  for (const [entry, tier] of [["opentofu", "standard"], ["opentofu", "admin"], ["opentofu", undefined], ["github", "read_only"], ["github", "standard"], ["github", "admin"], ["linear", "admin"]]) {
    const at = canDo(entry, tier)();
    assert.equal(at.seg.props.line, undefined, `${entry} at ${tier}`);
    assert.ok(at.says.length, `${entry} at ${tier}: what it lets agents do`);
  }
});

test("on the phone a row's choice goes under its words: its end takes the row's whole width, not the kit's share of it", () => {
  const end = source("design/integrations.css").match(/html\[data-u-at="phone"\] \.us-row\.um-int-segrow > \.us-row-e \{([^}]*)\}/)?.[1] ?? "";
  // Held to `--u-row-e-cap` (72% on a phone's settings page) its full-width basis is cut to that, so it never wraps and the words get what is left.
  assert.match(end, /flex: 1 1 100%;/);
  assert.match(end, /max-width: none;/);
});

test("a row's line describes its choice to a screen reader; with no line, the choice points at nothing", () => {
  const row = (line) => {
    cells = [];
    cell = 0;
    const all = shown(CD.__SegRow({ name: "Level", line, value: "read_only", options: [], onChange: () => {} }));
    return { words: all.find((n) => n.tag === "LWords").props, seg: all.find((n) => n.tag === "Seg").props };
  };
  const said = row("Agents cannot use this profile until you choose a level.");
  assert.ok(said.words.lineId);
  assert.equal(said.seg.describedBy, said.words.lineId, "the id the line is drawn with");
  assert.equal(row(undefined).seg.describedBy, undefined);
  assert.match(source("settings/Form.tsx"), /<span class=\{props\.lineFault \? "us-row-s fault" : "us-row-s"\} id=\{props\.lineId\}>/);
  assert.match(source("kit/Field.tsx"), /aria-label=\{props\.label\}\s+aria-describedby=\{props\.describedBy\}/);
});

test("with none of its choices taken a row's choice is in the ink of what can be pressed, not all in the quieter one", () => {
  // The row says so itself: a `:has()` on the choice would be tested again on every node the app adds (css-has-perf).
  const none = (value) => {
    cells = [];
    cell = 0;
    const options = [{ value: "standard", name: "Standard" }, { value: "admin", name: "Admin" }];
    return shown(CD.__SegRow({ name: "Level", value, options, onChange: () => {} })).find((n) => n.props?.class === "us-row um-int-segrow").props["data-none"];
  };
  assert.equal(none("read_only"), "", "kept at one not offered");
  for (const kept of ["standard", "admin"]) assert.equal(none(kept), undefined, kept);
  const css = source("design/integrations.css");
  assert.match(css, /\.us-row\.um-int-segrow\[data-none\] > \.us-row-e > \.u-seg > button \{\s*color: var\(--u-text\);/);
  // The kit's hover is that same ink, so a mouse is answered with a tone instead; a finger's tap leaves none behind.
  assert.match(css, /@media \(hover: hover\) \{\s*\.us-row\.um-int-segrow\[data-none\] > \.us-row-e > \.u-seg > button:hover[^{]*\{\s*background-color: color-mix\(in srgb, var\(--u-text\) 10%, var\(--u-step\)\);/);
});

test("a profile at or above the one level offered is told the level it works at, with nothing to press", () => {
  // At it, above it (held to it, as what it lets agents do is), and kept with no level (the hub's `standard`); then an
  // entry whose one level is Read-only.
  for (const [entry, tier, word] of [["vdirsyncer", "standard", "Standard"], ["vdirsyncer", "admin", "Standard"], ["vdirsyncer", undefined, "Standard"], ["tailscale", "read_only", "Read-only"], ["tailscale", "standard", "Read-only"]]) {
    const at = canDo(entry, tier)();
    assert.deepEqual([at.seg, at.level.value, at.level.line, at.level.end], [undefined, word, undefined, undefined], `${entry} at ${tier}`);
  }
  // Several offered: the choice, as before.
  const many = canDo("github", "standard")();
  assert.equal(many.level, undefined);
  assert.equal(many.seg.props.value, "standard");
});

// ------------------------------------------------------------------ a machine for each profile (Rulings 8 and 43)

test("the four entries that keep a machine for each profile show it under the profile's name", () => {
  for (const id of ["your-browser", "docker", "tailscale", "imessage"]) assert.equal(D.keepsEach(byId(id)), true, id);
  for (const id of ["github", "notion", "agent-browser"]) assert.equal(D.keepsEach(byId(id)), false, id);
  assert.match(detail, /const line = \(p: ProfileRow\) => \(each\(\) \? machineUnder\(p\.name, listedName\(machines, profileMachine\(props\.k, p\)\)\) :/);
  // iMessage's is named after its machine: said once. One the member named keeps the machine under it, and a warning is said either way.
  // Not listed is gone only once the machines have come: before then nothing is said, under a profile's name or in Runs on.
  const list = (loaded, ...m) => Object.assign(() => m, { loaded: () => loaded });
  const studio = { id: "nod_mac", name: "Editing Mac" };
  assert.deepEqual([D.listedName(list(false), "nod_mac"), D.listedName(list(true), "nod_mac")], ["", "A machine that is gone"]);
  assert.deepEqual([D.listedName(list(false, studio), "nod_mac"), D.listedName(list(true, studio), "nod_mac")], ["Editing Mac", "Editing Mac"]);
  // Inside a sentence something is said: "its machine", once for several, until they have come.
  const says = (loaded, ...ms) => [D.listedIn(list(loaded, ...ms), "nod_mac"), D.hostsIn(list(loaded, ...ms), ["nod_mac", "nod_b", "nod_c"])];
  assert.deepEqual(says(false), ["its machine", "its machine"]);
  assert.deepEqual(says(false, studio), ["Editing Mac", "Editing Mac and its machine"]);
  assert.deepEqual(says(true, studio, { id: "nod_b", name: "Build box" }, { id: "nod_c", name: "Home server" }), ["Editing Mac", "3 machines"]);
  assert.equal(D.listedIn(list(true), "nod_mac"), "a machine that is gone");
  assert.equal(D.hostsIn(list(false), []), "", "none named at all");
  assert.match(detail, /const here = \(\) => \(props\.k\.default_node_id \? listedName\(machines, props\.k\.default_node_id\) : "No machine yet"\);/);
  assert.deepEqual([D.machineUnder("Editing Mac", "Editing Mac"), D.machineUnder("Work", "Editing Mac")], ["", "Editing Mac"]);
  assert.equal(C.withReason(D.machineUnder("Editing Mac", "Editing Mac"), "Full Disk Access is off"), "Full Disk Access is off");
  assert.match(detail, /line=\{withReason\(line\(p\(\)\), s\(\)\.detail\) \|\| undefined\}/);
  const k = { id: "k", integration_id: "docker", default_node_id: "hub" };
  const ps = [prof({ id: "a", node_id: "mini" }), prof({ id: "b", node_id: "box" }), prof({ id: "c", node_id: "mini" })];
  assert.deepEqual(D.hostsOf(byId("docker"), k, ps), ["mini", "box"]);
  assert.deepEqual(D.hostsOf(byId("github"), k, ps), ["hub"], "one machine for the integration elsewhere");
  // A profile's word: its level, or Needs attention with what is wrong for its second line.
  const yb = byId("your-browser");
  assert.deepEqual(D.profileState(yb, k, prof({ node_id: "mini" }), [mac("mini", "Mac mini")]), { word: "Standard", fault: false });
  assert.deepEqual(D.profileState(yb, k, prof({ node_id: "mini", auth_state: "expired" }), [mac("mini", "Mac mini")]), { word: "Needs attention", fault: true, detail: "Not paired" });
  assert.deepEqual(D.profileState(yb, k, prof({ node_id: "mini", fields: { browser_id: "b1" } }), [mac("mini", "Mac mini")], false), { word: "Needs attention", fault: true, detail: "Not answering" });
  assert.notEqual(D.profileState(yb, k, prof({ node_id: "mini", fields: { browser_id: "b1" } }), [mac("mini", "Mac mini")]).word, "Needs attention", "nothing heard is no fault");
  assert.deepEqual(D.profileState(yb, k, prof({ node_id: "mini" }), [mac("mini", "Mac mini", false)]), { word: "Needs attention", fault: true, detail: "Not answering" });
  assert.deepEqual(D.profileState(byId("github"), k, prof({ auth_state: "expired" }), []), { word: "Needs attention", fault: true, detail: "Signed out" });
  assert.match(detail, /line=\{withReason\(line\(p\(\)\), s\(\)\.detail\) \|\| undefined\} value=\{s\(\)\.word \|\| undefined\} fault=\{s\(\)\.fault\}/, "said after its account or its machine");
  assert.match(detail, /label: pair\(\) \? "Pair another browser" : "New profile"/);
  assert.match(detail, /openSetup\(pair\(\) \? \{ integration: props\.entry\.id, stage: "working" \} : \{ integration: props\.entry\.id \}\)/);
});

// ------------------------------------------------------------------ the page's other sections

test("Health's action is the fix, and a paired browser's is Test connection", () => {
  const gh = byId("github");
  const out = [prof({ id: "a", name: "Work", auth_state: "expired" }), prof({ id: "b", name: "Personal", auth_state: "expired" })];
  const h2 = C.health(gh, { id: "k", integration_id: "github", default_node_id: "m" }, out, [mac("m", "Mac Studio")]);
  assert.deepEqual(D.healthFix(gh, h2, out).label, "Sign in: Work");
  const h1 = C.health(gh, { id: "k", integration_id: "github", default_node_id: "m" }, out.slice(0, 1), [mac("m", "Mac Studio")]);
  assert.equal(D.healthFix(gh, h1, out.slice(0, 1)).label, "Sign in again");
  const away = C.health(gh, { id: "k", integration_id: "github", default_node_id: "m" }, out, [mac("m", "Build box", false)]);
  assert.equal(D.healthFix(gh, away, out), null, "a machine that is away: no action");
  assert.match(detail, /label: "Test connection", onPress: \(\) => void test\(\)/);
  assert.match(detail, /pairStep\(props\.entry\.id, "test", \{ profile: p\.id, \.\.\.\(id \? \{ browser_id: id \} : \{\}\) \}\)/, "each browser tested by its own profile");
  assert.match(detail, /if \(testing\(\)\) return undefined;/, "while it runs the section has no action");
  assert.match(detail, /<LRow name="Last checked"/);
  assert.equal(D.span(42 * 60_000), "42 minutes");
});

test("Runs on says a machine that is gone in the middle of a sentence, and nothing it cannot hold (Layer 3 #14296, Review 2 minor)", () => {
  assert.equal(C.machineName([], "nod_x"), "A machine that is gone", "on its own, a row's value");
  assert.equal(C.machineIn([], "nod_x"), "a machine that is gone", "inside a sentence");
  const studio = [mac("m", "Mac Studio")];
  // A hosted server's sign-in is the hub's to keep (IC-3 V-1): never the machine the connection names, and said in What
  // runs once there is one, with no Runs on of its own.
  const runs = detail.slice(detail.indexOf("function WhatRuns"), detail.indexOf("\nfunction ", detail.indexOf("function WhatRuns") + 10));
  assert.match(runs, /<Show when=\{props\.profiles\?\.some\(\(p\) => profileSignsIn\(e\(\), p, props\.k\)\)\}>\s*<LRow name="Sign-in kept on" value=\{hubName\(machines\(\)\)\} \/>/);
  assert.match(detail, /<Show when=\{e\(\)\.tier !== "remote"\}>\s*<RunsOn entry/);
  assert.equal(detail.match(/Sign-in kept on/g).length, 1);
  assert.doesNotMatch(detail, /runs outside Pill|Agents everywhere/, "rows, never a paragraph");
  assert.equal(C.hubName(studio), "This hub");
  assert.equal(C.hubName([...studio, { ...mac("h", "Home server"), hub: true }]), "Home server");
  // Default on (#26009): OpenSCAD and FFmpeg are reached from elsewhere until the owner turns other machines off.
  for (const id of ["openscad", "ffmpeg"]) {
    assert.equal(D.othersSays(byId(id), true, ["Mac Studio"]), "Agents on other machines and in cloud sandboxes use it through Pill. It always runs on Mac Studio.", id);
    assert.equal(D.othersSays(byId(id), false, ["Mac Studio"]), "Only threads on Mac Studio can use it.", `${id}: the owner's off`);
  }
  // A machine's own entry (Docker, Dia) is said to be reachable when on: no short cut for local_host_only.
  for (const id of ["docker", "dia", "tailscale", "your-browser"]) {
    assert.equal(byId(id).local, true, id);
    assert.match(D.othersSays(byId(id), true, ["Mac Studio"]), /^Agents on other machines and in cloud sandboxes use it through Pill\. /, id);
    assert.equal(D.othersSays(byId(id), false, ["Mac Studio"]), "Only threads on Mac Studio can use it.", id);
  }
  assert.doesNotMatch(detail, /e\.local \|\| !/, "no local_host_only short cut");
  // Every other machine named inside a sentence goes through machineIn, or listedIn before the machines have come.
  assert.doesNotMatch(detail, /The sign-in never leaves \$\{here\(\)\}|moved to \$\{machineName\(/);
});

// ------------------------------------------------------------------ before the machines have come

const H = "(tag, props, ...kids) => ({ tag, props: props ?? {}, kids })";
/** Every word a drawn part says, its parts not shown left out. */
const wordsOf = (n) => shown(n).flatMap((x) => [...x.kids.filter((k) => typeof k === "string"), ...["name", "value", "line", "lead", "title", "machine"].map((k) => x.props[k]).filter((v) => typeof v === "string"), ...(Array.isArray(x.props.facts) ? x.props.facts.map((f) => [f.v, f.help].filter(Boolean).join(" ")) : [])]).join("\n");
/** Detail's and a plugin's page's parts drawn as Can do is, over one list of machines that has come (`loaded`) or not. */
async function drawnOver() {
  const at = { list: [], loaded: false, conn: undefined };
  const machines = Object.assign(() => at.list, { loaded: () => at.loaded });
  const yes = () => true;
  const none = () => [];
  const join18n = await load("i18n/join");
  const draws = (rel, tail, more = {}) =>
    loadTsx(
      rel,
      {
        "./catalog": C,
        "../../ui": { str },
        "./AccessSheet": { ...A, usePlaces: () => none, placesUsing: none },
        "../../i18n/join": join18n,
        "solid-js": { ...named("Show", "For"), createSignal, createMemo: (f) => f },
        "../../kit": named("Btn", "Confirm", "Facts"),
        "../DetailParts": named("LActs", "LChoice", "LDanger", "LEmpty", "LPage", "LRow", "LRows", "LSection"),
        "../Form": named("LChoice", "LSwitch"),
        "./lateAnswer": LATE,
        "./api": {
          useMachines: () => machines,
          useCatalog: () => () => CAT,
          integrationRows: () => ({ loaded: yes, profilesLoaded: yes, profiles: none, policies: none, grants: none, connections: none }),
          connectionOf: () => at.conn,
          profilesOf: none,
          sandboxesIntegrations: yes,
          nodeCapabilities: () => undefined,
          hostConnected: () => undefined,
          hostBlocked: () => "unknown",
        },
        ...more,
      },
      { h: H, tail },
    );
  const DD = await draws("settings/integrations/Detail", "export { Leave as __Leave };");
  const GD = await draws("settings/integrations/PluginDetail", "export { Page as __Page };", { "./Detail": { ...DD, useRoutinesUsing: () => none }, "./pluginMachine": M, "./PluginRuns": await loadTsx("settings/integrations/PluginRuns", { "./catalog": C }, { h: H }) });
  const say = (part, props) => ((cells = []), (cell = 0), wordsOf(part(props)));
  return { at, runsOn: (props) => say(DD.RunsOn, props), leave: (props) => say(DD.__Leave, props), plugin: (props) => say(GD.__Page, props) };
}

test("before the machines have come, Runs on, a plugin's page and the Disconnect confirms never say its machine is gone; once they have, they do", async () => {
  const d = await drawnOver();
  const GONE = /that is gone|machine that keeps it is gone/i;
  const along = { along: [], routines: [], go: () => {} };
  for (const id of ["github", "docker", "dia", "aws"]) {
    const props = { entry: shipped(id), k: { id: "k", integration_id: id, default_node_id: "nod_x" }, profiles: [prof({ integration_id: id, node_id: "nod_x" })], ...along };
    Object.assign(d.at, { list: [], loaded: false });
    assert.match(d.runsOn(props), /use it through Pill\. It always runs on its machine\./, `${id}: its gate is open, or this proves nothing`);
    assert.doesNotMatch(d.runsOn(props), GONE, `${id}: Runs on`);
    assert.doesNotMatch(d.leave(props), GONE, `${id}: Disconnect`);
    assert.match(d.leave(props), / from its machine\./, id);
    d.at.loaded = true;
    assert.match(d.runsOn(props), GONE, `${id}: once they have come`);
    assert.match(d.leave(props), / from a machine that is gone\./, id);
    d.at.list = [mac("nod_x", "Mac Studio")];
    assert.match(d.runsOn(props), /It always runs on Mac Studio\./, id);
    assert.match(d.leave(props), / from Mac Studio\./, id);
  }
  const runs = { mode: "stdio_mcp", command: "shop-mcp", args: [], env_overrides: {}, proxy_allowed: true, local_host_only: false, network_hosts: [], triggers: [], setup: [], seed_files: [], extra_envs: [], secret_envs: [] };
  for (const [state, conn] of [["ok", { id: "k", integration_id: "me.sam.shop", default_node_id: "nod_x" }], ["test", undefined]]) {
    const page = () => d.plugin({ p: { id: "me.sam.shop", name: "Shop", line: "Orders from the shop", type: "mcp", state, node: "nod_x", runs, levels: [] }, go: () => {} });
    Object.assign(d.at, { list: [], loaded: false, conn });
    assert.match(page(), /its machine/, `${state}: something is said of it`);
    assert.doesNotMatch(page(), GONE, state);
    d.at.loaded = true;
    assert.match(page(), /^A machine that is gone$/m, `${state}: its Machine row`);
    d.at.list = [mac("nod_x", "Mac Studio")];
    assert.match(page(), /^Mac Studio$/m, state);
    assert.doesNotMatch(page(), GONE, state);
  }
  // Your Browser's own Disconnect, and a profile's, name a machine the same way.
  const both = source("settings/integrations/BrowserDetail.tsx");
  assert.match(both, /return hostsIn\(machines, hosts\(\)\) \|\| \(at \? listedIn\(machines, at\) : ""\);/);
  assert.match(both, /const at = one \? listedIn\(machines, profileMachine\(s\.k, s\.ps\[0\]!\)\) : host\(\);/);
  for (const [name, src] of [["BrowserDetail", both], ["Profile", profile]]) assert.doesNotMatch(src, /\bmachineIn\b/, `${name}: never gone before they have come`);
});

test("a move asks first, and names what happens to the sign-in", () => {
  const m = D.moveSays(byId("github"), "Mac Studio", "Build box", 2, []);
  assert.equal(m.title, "Move GitHub to Build box?");
  assert.equal(m.lead, "You sign in again on Build box, once for each profile. A sign-in is never copied between machines.");
  assert.equal(D.moveSays(byId("agent-browser"), "Mac Studio", "Build box", 2, ["Slack", "Uber"]).lead, "You sign in again on Build box, once for each profile. A sign-in is never copied between machines. Slack and Uber move with it.");
  assert.match(detail, /updateConnection\(\{ connection: props\.k\.id, default_node: to \}\)/);
  assert.match(detail, /<Confirm open=\{!!moving\(\)\} title=\{asked\(\)\.title\} lead=\{asked\(\)\.lead\} ok="Move"/);
});

test("#24889: a move off a machine that is gone never says it is removed from it", () => {
  const ff = byId("ffmpeg");
  assert.equal(D.moveSays(ff, "Mac Studio", "Build box", 0, []).lead, `${ff.name} is added to Build box and removed from Mac Studio.`);
  // Its machine gone (or none yet): only where it is added. With no sign-in and nothing along, the title says it all
  // (Review 1 #25097 m3): no lead restating "Move … to …?".
  assert.deepEqual(D.moveSays(ff, "", "Build box", 0, []), { title: `Move ${ff.name} to Build box?`, lead: "" });
  // With something moving along, only that: the title already says where it goes (#38746 m-a).
  assert.equal(D.moveSays(ff, "", "Build box", 0, ["Slack"]).lead, "Slack moves with it.");
  assert.equal(D.moveSays(ff, "", "Build box", 0, ["Slack", "Uber"]).lead, "Slack and Uber move with it.");
  assert.doesNotMatch(D.moveSays(ff, "", "Build box", 0, ["Slack"]).lead, /is added to|^ /, "never repeats the title, never a leading space");
  // Off a listed machine, or with a sign-in made again, the first sentence stays, and the along sentence follows it.
  assert.equal(D.moveSays(ff, "Mac Studio", "Build box", 0, ["Slack"]).lead, `${ff.name} is added to Build box and removed from Mac Studio. Slack moves with it.`);
  assert.equal(D.moveSays(byId("github"), "", "Build box", 1, ["Slack"]).lead, "You sign in again on Build box. A sign-in is never copied between machines. Slack moves with it.");
  assert.doesNotMatch(D.moveSays(ff, "", "Build box", 0, []).lead, /removed from|that is gone/);
  // A sign-in made again reads the same either way.
  assert.equal(D.moveSays(byId("github"), "", "Build box", 1, []).lead, "You sign in again on Build box. A sign-in is never copied between machines.");
  // The page passes the machine it leaves only while it is still listed.
  assert.match(detail, /const from = machines\(\)\.some\(\(m\) => m\.id === props\.k\.default_node_id\) \? hereIn\(\) : "";\s*return to \? moveSays\(e\(\), from, /);
  assert.equal(D.signsInWith, C.signsInWith, "Detail's Moves with and the sheet's companion are one rule");
});

test("#25097 m3: the kit's Confirm draws no lead, and is described by none, where the lead is empty", () => {
  const kit = asEnglish(readFileSync(resolve(SRC, "kit/Sheet.tsx"), "utf8"), {}, AS_MARKUP);
  const cf = kit.slice(kit.indexOf("export function Confirm("), kit.indexOf("\n}\n", kit.indexOf("export function Confirm(")));
  assert.match(cf, /aria-describedby=\{props\.lead \? `\$\{tid\}-d` : props\.describedBy\}/);
  assert.match(cf, /<Show when=\{props\.lead\}>\s*<AlertDialogDescription class="u-sheet-d" id=\{`\$\{tid\}-d`\}>\s*\{props\.lead\}/);
  // The empty-lead contract is documented on ConfirmProps.lead itself, not only in the JSX (#38746 m-b).
  const props = kit.slice(kit.indexOf("export interface ConfirmProps"), kit.indexOf("export function Confirm("));
  const doc = props.slice(0, props.indexOf("  lead: string;"));
  assert.match(doc.slice(doc.lastIndexOf("/**")), /`""` where the title\s+\*?\s*says it all: no paragraph is drawn and the confirm is described by none\./);
  assert.doesNotMatch(props, /\/\*\* What follows\. \*\//);
  // Every other move still has a lead.
  for (const [from, signs, along] of [["Mac Studio", 0, []], ["", 1, []], ["", 0, ["Slack"]]]) assert.ok(D.moveSays(byId("ffmpeg"), from, "Build box", signs, along).lead);
});

/** Both kinds of way in at once, as a member's own plugin may have: a site's own password, or a folder on the machine, with nothing to sign in to. */
const MIXED = C.toEntry({
  ...BUNDLED_MANIFESTS.find((m) => m.folder === "wp-cli"),
  auth: {
    providers: [
      { id: "site", name: "Site and password", flow: "api_key_guided", secrets: [{ name: "app_password", env: "BLOG_PASSWORD", label: "Password" }] },
      { id: "local", name: "Folder", flow: "none" },
    ],
  },
});
const SITE = { name: "Site", provider: "site" };
const FOLDER = { name: "Folder", provider: "local" };

test("Disconnect says a sign-in goes only where there is one, and where it is kept", () => {
  const says = (id, profiles, host, k) => D.leaveSays(id === "mixed" ? MIXED : byId(id), k, profiles, host);
  const one = [prof({ provider: undefined })];
  // Hosted, with nothing to sign in to: on no machine and no sign-in, so the title and what stops say it all.
  for (const id of ["coingecko", "kiwi"]) {
    assert.deepEqual(says(id, one, "this hub"), { title: `Disconnect ${byId(id).name}?`, lead: "", ok: "Disconnect" }, id);
    assert.equal(says(id, [], "this hub").lead, "", `${id}, no profile`);
  }
  // On a machine, with nothing to sign in to.
  assert.deepEqual(says("docker", one, "Mac Studio"), { title: "Disconnect Docker?", lead: "This removes it from Mac Studio.", ok: "Disconnect" });
  assert.equal(says("docker", [...one, ...one], "Mac Studio and Studio").lead, "This removes it from Mac Studio and Studio.");
  // Hosted, and signed in to: from the hub.
  assert.deepEqual(says("notion", one, "this hub"), { title: "Disconnect Notion?", lead: "Its sign-in is removed from this hub.", ok: "Disconnect" });
  assert.equal(says("notion", [...one, ...one], "Home server").lead, "Its 2 sign-ins are removed from Home server.");
  // Both kinds at once: only the profiles that sign in are counted, by their own way, else their connection's.
  assert.equal(says("mixed", [SITE, FOLDER], "Mac Studio").lead, "Its sign-in is removed from Mac Studio.");
  assert.equal(says("mixed", [SITE, FOLDER, SITE], "Mac Studio").lead, "Its 2 sign-ins are removed from Mac Studio.");
  assert.equal(says("mixed", [FOLDER, FOLDER], "Mac Studio").lead, "This removes it from Mac Studio.");
  assert.equal(says("mixed", [{ name: "Old" }, SITE], "Mac Studio", { way: "local" }).lead, "Its sign-in is removed from Mac Studio.");
  // The hub by its name, else in a sentence's own case: never the connection's machine, nor one that is gone.
  assert.equal(C.hubIn([mac("m", "Mac Studio"), { ...mac("h", "Home server"), hub: true }]), "Home server");
  assert.equal(C.hubIn([mac("m", "Mac Studio")]), "this hub");
  assert.match(detail, /if \(hostedByHub\(props\.entry\)\) return hubIn\(machines\(\)\);\s*const hosts = hostsOf\(/);
  assert.match(profile, /const here = \(\) => \(hostedByHub\(e\(\)\) \? hubIn\(machines\(\)\) : listedIn\(machines, /);
  // What is left behind is said through the one rule for both, of the profiles as they were before the call.
  assert.match(detail, /toast\(doneToast\(done, leftAfter\(entry, k, profiles, a, at\)\)\);/);
  assert.match(profile, /const left = leftAfter\(entry, k, \[p\], a, here\);\s*if \(earlier\.length\) toast\(doneSays\(name, \[\.\.\.earlier, [^\n]+\n\s*else toast\(doneToast\(done, left\)\);/);
  // Its machine is the last word of it: never cut short, and up as long as a refusal. Nothing left: an ordinary toast.
  const left = "Pill could not confirm its sign-in was removed from Studio server.";
  assert.deepEqual(LATE.doneToast("GitHub disconnected", ` ${left}`), { text: "GitHub disconnected", subtitle: left, heard: `GitHub disconnected. ${left}`, duration: 10_000, data: { full: "1" } });
  assert.deepEqual(LATE.doneToast("GitHub disconnected", ""), { text: "GitHub disconnected", heard: "GitHub disconnected" });
});

test("Disconnect is last, and its confirm lists what stops", () => {
  const two = [prof({}), prof({ id: "p2" })];
  assert.deepEqual(D.leaveSays(byId("github"), undefined, two, "Mac Studio"), { title: "Disconnect GitHub?", lead: "Its 2 sign-ins are removed from Mac Studio.", ok: "Disconnect" });
  assert.deepEqual(D.leaveSays(byId("agent-browser"), undefined, [], "Mac Studio"), { title: "Remove Web Browser?", lead: "This removes it from Mac Studio.", ok: "Remove" });
  assert.equal(D.leaveSays(byId("your-browser"), undefined, two, "Sam's MacBook Pro").lead, "Its 2 pairings are revoked, and work agents have open there stops. The extension stays in each browser until you remove it there.");
  assert.match(detail, /<StopsRows groups=\{groups\(\)\} \/>/);
  assert.match(detail, /\{ name: "Integrations", items: props\.along\.map\(\(x\) => x\.name\) \}/);
  assert.match(detail, /\.\.\.stopsWith\(placesUsing\(places\(\), rows\.policies\(\), props\.entry\.id, props\.profiles\)\.map\(\(pl\) => pl\.name\), \[\.\.\.props\.routines\]\)/);
  assert.match(detail, /<p class="us-none">Nothing uses it now\.<\/p>/);
  // Each profile's secrets forgotten (and each browser revoked) before the connection goes (P1-2).
  assert.match(detail, /const a = await disconnectAll\(entry\.id, k\.id, profiles, /);
  const end = detail.indexOf("<WhatRuns entry={e()} k={props.k} profiles={profiles()} go={props.go} />\n      <Leave");
  assert.ok(end > 0, "Disconnect follows What runs");
});

test("what runs, the tier, and the other browser named under the line", () => {
  assert.match(detail, /<Apart entry=\{props\.entry\} catalog=\{catalog\(\)\} onGo=\{\(id\) => props\.go\("integrations", \[id\]\)\} class="um-int-about" \/>/);
  assert.match(detail, /<LRow name="Source" value="Pill cannot inspect it" \/>/);
  assert.match(detail, /<LRow name="Version" line=\{ver\(\)\.line\} value=\{ver\(\)\.value\} \/>/);
  assert.match(detail, /name="Extension"/);
  assert.equal(D.storesSay(byId("your-browser")), "the Chrome Web Store or Edge Add-ons");
  assert.match(detail, /\{e\(\)\.auth === "none" \? `Add \$\{e\(\)\.name\}` : "Connect"\}/);
  assert.match(detail, /\{e\(\)\.name\} needs a connected \{needs\(e\(\)\)\}\./);
  assert.match(detail, /<LEmpty text="Nothing at this address" \/>/);
  // Slack signs in to its own hosted server now (OAuth, no browser session): only Uber leans on the browser.
  assert.deepEqual(D.leaning(CAT, byId("agent-browser"), [{ id: "1", integration_id: "slack" }, { id: "2", integration_id: "uber" }]).map((e) => e.id), ["uber"]);
  assert.equal(D.sentence("Repositories, pull requests, issues and checks"), "Repositories, pull requests, issues and checks.");
});

test("not connected: no machine is said to be missing until the machines have come", async () => {
  let list = [];
  let loaded = false;
  const O = await loadTsx(
    "settings/integrations/Detail",
    {
      "./catalog": C,
      "../../ui": { str },
      "./AccessSheet": A,
      "./api": { useMachines: () => Object.assign(() => list, { loaded: () => loaded }), integrationRows: () => ({ profiles: () => [] }) },
      "../../kit": { Btn: (p) => (p.disabled ? ["waiting", p.class ?? ""] : [p.class ?? ""]).concat(p.children) },
      "solid-js": { Show: (p) => (p.when ? p.children : p.fallback), For: () => null },
    },
    // Only this page's own parts are drawn: a component of another module is stood in for, and draws what is inside it.
    { h: "(t, p, ...c) => (typeof t === 'string' ? c : t === LPage ? c : t === WhatRuns ? null : t({ ...p, children: c }))" },
  );
  const says = (id) => {
    const out = O.Offer({ entry: byId(id), go: () => {} }).flat(9).filter((x) => typeof x === "string");
    return { connect: out.includes("Connect"), waits: out.includes("waiting"), ready: out.includes("um-int-connect"), missing: / needs a connected machine\./.test(out.join("")), add: out.includes("Add a machine") };
  };
  // Drawn from the start, so nothing under it moves as it can be pressed; the release matrix knows a Connect by its class.
  const waits = { connect: true, waits: true, ready: false, missing: false, add: false };
  const none = { connect: false, waits: false, ready: false, missing: true, add: true };
  const offered = { connect: true, waits: false, ready: true, missing: false, add: false };
  assert.deepEqual(says("github"), waits, "the machines are still loading");
  assert.deepEqual(says("notion"), offered, "a hosted server needs none");
  loaded = true;
  assert.deepEqual(says("github"), none, "they have come, and there is none");
  list = [mac("n1", "Mac Studio", false)];
  assert.deepEqual(says("github"), none, "one, away");
  list = [mac("n1", "Mac Studio")];
  assert.deepEqual(says("github"), offered, "one that can keep it");
});

/** The places a routine is live in: home, and one project that is not archived. */
const LIVE_IN = [{ key: "atlas" }, { key: "home" }];

test("What they wake is read off the routines a trigger sets off", () => {
  const gh = byId("github");
  const routines = [
    { id: "r1", name: "Review PRs", state: "on", when: { kind: "integration_trigger", integration_id: "github", profile_id: "work", trigger_id: "prs.opened" }, scope: { kind: "project", project: "atlas" } },
    { id: "r2", name: "Other", state: "on", when: { kind: "integration_trigger", integration_id: "gitlab", profile_id: "work", trigger_id: "prs.opened" }, scope: { kind: "workspace" } },
    { id: "r3", name: "Daily", state: "on", when: { kind: "every", interval: 1000 }, scope: { kind: "workspace" } },
  ];
  const w = D.wakesOf(routines, gh, LIVE_IN);
  assert.equal(w.length, 1);
  assert.equal(w[0].trigger.name, "Pull request opened");
  assert.equal(w[0].place, "atlas");
  // By its manifest's id too, at home; a trigger its manifest no longer lists still wakes it. Never the event no hub keeps.
  const more = D.wakesOf([
    { id: "r4", name: "Triage", state: "on", when: { kind: "integration_trigger", integration_id: "dev.pill.github", profile_id: "work", trigger_id: "gone.trigger" }, scope: { kind: "workspace" } },
    { id: "r5", name: "Never made", state: "on", when: { kind: "on", event: "integration.github.prs.opened" }, scope: { kind: "workspace" } },
  ], gh, LIVE_IN);
  assert.deepEqual(more.map((x) => [x.routine.name, x.trigger, x.place]), [["Triage", undefined, "home"]]);
  // Nothing says Pill cannot start routines from a trigger: a hub that takes none has no Create routine, and that is all.
  assert.doesNotMatch(detail + routine, /cannot start routines/i);
  assert.match(detail, /!triggerRuntime\(\) \? undefined : <Btn/);
  // The built-in's own confirm lists by name every routine that needs it, not those its triggers wake alone.
  assert.match(detail, /<Leave [^\n]*routines=\{routineNames\(routinesUsing\(routines\(\), e\(\), places\(\)\)\)\}/);
  // Off, in test, only proposed, or in a project archived or gone: it wakes nothing, so it stops with nothing.
  const dead = [["off", "atlas"], ["test", "atlas"], ["proposed", "atlas"], ["on", "archived"]].map(([state, project]) => ({ ...routines[0], state, scope: { kind: "project", project } }));
  assert.deepEqual(D.wakesOf(dead, gh, LIVE_IN), []);
  assert.match(detail, /const places = usePlaces\(\);\s*return createMemo\(\(\) => routinesUsing\(routines\(\), e\(\), places\(\)\)\);/);
});

/** A live routine at home: `when` and what its check calls first (`poll`: an integration and a profile of it). */
const needing = (name, when, poll) => ({ id: name, name, state: "on", scope: { kind: "workspace" }, when, ...(poll ? { gate: { script: { kind: "inline", interpreter: "bash", content: "cat" }, integration_poll: { integration_id: poll[0], profile_id: poll[1], args: ["pr", "list"] } } } : {}) });
const wakesOn = (integration_id, profile_id) => ({ kind: "integration_trigger", integration_id, profile_id, trigger_id: "prs.opened" });
const HOURLY = { kind: "every", interval: 3_600_000 };

test("a routine whose check calls an integration stops with it, and is woken by nothing of it", () => {
  const gh = byId("github");
  const names = (routines, e = gh) => D.routineNames(D.routinesUsing(routines, e, LIVE_IN));
  const routines = [
    needing("Trigger", wakesOn("github", "work")),
    needing("Poll", HOURLY, ["github", "work"]),
    needing("Poll by manifest id", HOURLY, ["dev.pill.github", "work"]),
    needing("Both", wakesOn("github", "work"), ["github", "personal"]),
    needing("Another's", HOURLY, ["gitlab", "work"]),
    needing("A check that calls nothing", { ...HOURLY }),
    { ...needing("Off", HOURLY, ["github", "work"]), state: "off" },
    { ...needing("Archived", HOURLY, ["github", "work"]), scope: { kind: "project", project: "archived" } },
  ];
  // One that needs it twice is said once.
  assert.deepEqual(names(routines), ["Trigger", "Poll", "Poll by manifest id", "Both"]);
  // Under What they wake: only those a trigger does wake.
  assert.deepEqual(D.wakesOf(routines, gh, LIVE_IN).map((w) => w.routine.name), ["Trigger", "Both"]);
  // A plugin goes by its whole id.
  const own = { id: "com.example.weatherdesk", manifestId: "com.example.weatherdesk" };
  assert.deepEqual(names([needing("Mine", HOURLY, [own.id, "default"]), needing("Not mine", HOURLY, ["weatherdesk", "default"])], own), ["Mine"]);
  // Half read: a gate with no call, or a call that names nothing.
  for (const gate of [undefined, null, {}, { integration_poll: null }, { integration_poll: {} }, { integration_poll: { integration_id: 1 } }]) assert.deepEqual(C.profilesNeeded({ when: HOURLY, gate }, gh), [], JSON.stringify(gate));
  // Your Browser's page disconnects two sides at once: a routine that needs both is one routine.
  assert.match(source("settings/integrations/BrowserDetail.tsx"), /const using = \(\) => \[\.\.\.new Set\(props\.sides\.flatMap\(\(s\) => routinesUsing\(routines\(\), s\.e, places\(\)\)\)\)\];/);
});

/** `Overlay`'s own `stopLine`, the words of a stop's row. */
const { stopLine } = await loadTsx("settings/Overlay");

test("what stops is said with what becomes of it: access removed, routines that won't run", async () => {
  // The rows as text, in order: `For` and `Show` for real, an element its words.
  const list = (x) => (Array.isArray(x) ? x : [x]);
  const Drawn = await loadTsx(
    "settings/integrations/Detail",
    { "./catalog": C, "../../ui": { str }, "./AccessSheet": A, "../Overlay": { stopLine }, "solid-js": { Show: (p) => (p.when ? p.children : p.fallback), For: (p) => p.each.map((x) => list(p.children)[0](x)) } },
    { h: "(t, p, ...c) => (typeof t === 'function' ? t({ ...p, children: c }) : c.flat(9).filter((x) => typeof x === 'string'))" },
  );
  const rows = (groups) => Drawn.StopsRows({ groups }).flat(9);
  assert.deepEqual(rows(D.stopsWith(["Cobalt"], ["Review pull requests", "Sort new issues"])), ["Places", "Access removed: Cobalt", "1", "Routines", "Won't run: Review pull requests and Sort new issues", "2"]);
  assert.deepEqual(rows(D.stopsWith([], ["A", "B", "C", "D", "E"])), ["Routines", "Won't run: A, B, C, D and 1 more", "5"], "four by name, and nothing for a kind that has none");
  assert.deepEqual(rows([{ name: "Integrations", items: ["Uber"] }]), ["Integrations", "Uber", "1"], "no note, its names alone");
  assert.deepEqual(rows(D.stopsWith([], [])), ["Nothing uses it now."]);
});

test("a profile's Remove says which routines stop: all with the last one, else those that need it, by its id or its slug", () => {
  const work = { id: "ipr_1", slug: "work" };
  const gh = byId("github");
  const routines = [
    ...[["By slug", "work"], ["By id", "ipr_1"], ["Personal's", "personal"], ["Personal's too", "ipr_2"]].map(([name, profile_id]) => needing(name, wakesOn("github", profile_id))),
    needing("Its check calls it", HOURLY, ["github", "work"]),
    needing("Its check calls Personal", HOURLY, ["github", "ipr_2"]),
    // GitLab's "work" is no profile of GitHub's: this one needs GitHub's Personal alone.
    needing("Two integrations", wakesOn("gitlab", "work"), ["github", "personal"]),
  ];
  assert.equal(D.routinesUsing(routines, gh, LIVE_IN).length, 7);
  const works = ["By slug", "By id", "Its check calls it"];
  // One of several: a place may keep the others, so it is not said to lose its access.
  assert.deepEqual(P.profileStops(["Cobalt"], routines, gh, work, false), [{ name: "Places", items: ["Cobalt"] }, { name: "Routines", items: works, note: "Won't run" }]);
  assert.deepEqual(P.profileStops([], routines, gh, { id: "ipr_3", slug: "third" }, false)[1].items, [], "another profile's are never listed");
  // The last one disconnects the integration.
  assert.deepEqual(P.profileStops(["Cobalt"], routines, gh, work, true), [{ name: "Places", items: ["Cobalt"], note: "Access removed" }, { name: "Routines", items: routines.map((r) => r.name), note: "Won't run" }]);
  assert.match(profile, /const groups = \(\) => profileStops\(uses\(\), routines\(\), props\.entry, props\.p, last\(\)\);/);
  // Half read, it needs none.
  for (const when of [undefined, null, {}, wakesOn("github", ""), wakesOn("github", undefined)]) assert.equal(C.needsProfile({ when }, gh, { id: "", slug: "" }), false);
});

test("a custom plugin's Remove lists the routines its triggers wake, by its whole id", () => {
  const id = "com.example.weatherdesk";
  const r = (name, integration_id) => ({ id: name, name, state: "on", when: { kind: "integration_trigger", integration_id, profile_id: "default", trigger_id: "deploys.failed" }, scope: { kind: "workspace" } });
  assert.deepEqual(D.routineNames(D.routinesUsing([r("Triage deploys", id), r("Another's", "weatherdesk"), { ...r("Off", id), state: "off" }], { id, manifestId: id }, LIVE_IN)), ["Triage deploys"]);
  assert.match(plugin, /const routines = useRoutinesUsing\(\(\) => \(\{ id: p\(\)\.id, manifestId: p\(\)\.id \}\)\);/);
  assert.match(plugin, /<StopsRows groups=\{stopsWith\(placesUsing\([^\n]*, routineNames\(routines\(\)\)\)\} \/>/);
});

test("a trigger that needs a repository, a chat or the like is not listed, and a routine on one is still named", () => {
  const ids = (id) => C.listedTriggers(byId(id)).map((t) => t.id);
  assert.deepEqual(ids("github"), ["prs.opened", "issues.created", "prs.review_requested", "prs.merged", "issues.assigned"]);
  assert.deepEqual(ids("forgejo"), ["notifications.new"]);
  assert.deepEqual(ids("cloudflare"), ["tunnels.status_changed"]);
  assert.deepEqual(ids("zoho-cliq"), ["messages.new"]);
  // One it may be narrowed by, and need not be, is listed.
  assert.deepEqual(ids("emails"), ["messages.new"]);
  assert.deepEqual(ids("apple-reminders"), ["reminders.changed", "reminders.overdue"]);
  // The hub hands a manifest on whole, the roster its required names alone: both read the same.
  const t = { id: "a.b", name: "A", kind: "poll", poll_interval_secs: 60 };
  const listed = (params) => C.listedTriggers(C.toEntry({ ...BUNDLED_MANIFESTS.find((m) => m.folder === "github"), triggers: [{ ...t, params }] })).length;
  assert.deepEqual([listed(undefined), listed({ repo: { type: "string", description: "One", required: false, flag: "--repo" } }), listed({ repo: { type: "string", description: "One", required: true, flag: "--repo" } })], [1, 1, 0]);
  // Both lists on its page, before connecting and after: these, less what this hub does not run.
  assert.match(detail, /const triggersHere = \(e: Entry\): Trigger\[\] => listedTriggers\(e\)\.filter\(/);
  assert.equal((detail.match(/<For each=\{triggersHere\(e\(\)\)\}/g) ?? []).length, 2);
  assert.equal((detail.match(/<Show when=\{triggersHere\(e\(\)\)\.length\}>/g) ?? []).length, 2);
  // An agent's routine on one keeps its name under "What they wake" and in the Connected table.
  const [w] = D.wakesOf([{ id: "r1", name: "Watch the PR", state: "on", when: { kind: "integration_trigger", integration_id: "github", profile_id: "work", trigger_id: "pr.changed" }, scope: { kind: "workspace" } }], byId("github"), LIVE_IN);
  assert.equal(w.trigger.name, "One pull request changed");
  assert.equal(C.triggersSay(byId("github"), ["pr.changed"]), "One pull request changed");
});

// ------------------------------------------------------------------ a profile's page

test("a profile's sign-in: its words, and never a secret", () => {
  const yb = byId("your-browser");
  const k = { id: "k", integration_id: "your-browser" };
  assert.deepEqual(P.signInState(yb, k, prof({ name: "Chrome", node_id: "m", auth_state: "expired" }), [mac("m", "Mac")]), { word: "Needs attention", why: "Not paired", fault: true, fix: "Pair Chrome again" });
  assert.equal(P.signInState(yb, k, prof({ name: "Edge", node_id: "m", fields: { browser_id: "e1" } }), [mac("m", "Mac")], false).why, "Closed, or its extension is off.");
  assert.equal(P.signInState(byId("github"), k, prof({ auth_state: "expired" }), []).fix, "Sign in again");
  // N4: nothing here reads "Unlock": a vault unlocks per lease, in Inbox. Signed out, it says so: `Locked` is how a vault
  // signed in stands (NI-W4).
  const bw = byId("bitwarden");
  assert.deepEqual(P.signInState(bw, k, prof({ auth_state: "expired" }), []), { word: "Needs attention", why: "Signed out", fault: true, fix: "Sign in again" });
  assert.equal(P.signInState(bw, k, prof({}), []).word, "Connected");
  assert.deepEqual(D.againWords(bw), ["Sign in again", "Signed out"]);
  // NI-W4: where the hub offers the unlock per lease, a vault signed in reads Connected as its integration does, and its
  // Vault row says Locked and how it unlocks. Where it does not, it reads as it did before there was one.
  assert.deepEqual(P.signInState(bw, k, prof({ auth_state: "locked" }), []), { word: "Disconnected", why: "Locked. Pill cannot unlock it from here yet.", fault: false });
  for (const id of ["bitwarden", "openbao"]) {
    for (const auth_state of ["locked", "ok"]) assert.deepEqual(P.signInState(byId(id), k, prof({ auth_state }), [], undefined, true), { word: "Connected", why: "", fault: false }, `${id} ${auth_state}`);
    for (const [auth_state, word] of [["expired", "Signed out"], ["unreachable", "Unreachable"], ["unchecked", "Unchecked"], ["missing_binary", "Not installed"]]) assert.equal(P.signInState(byId(id), k, prof({ auth_state }), [], undefined, true).why, word, `${id} ${auth_state}`);
  }
  assert.equal(P.signInState(byId("github"), k, prof({}), [], undefined, true).word, "Connected", "no other profile's word moves");
  for (const src of [detail, profile, source("settings/integrations/SetupSheet.tsx")]) assert.ok(!/["`]Unlock(ed)?\b/.test(src), "no Unlock label");
  assert.equal(P.signInState(byId("imessage"), k, prof({ auth_state: "permission_revoked" }), []).why, "Not allowed");
  assert.deepEqual(P.signInState(byId("github"), k, prof({}), []), { word: "Connected", why: "", fault: false });
  assert.equal(P.signInTitle(yb, {}), "Pairing");
  assert.equal(P.signInTitle(byId("imessage"), {}), "Permission");
  for (const id of ["notion", "github"]) assert.equal(P.signInTitle(byId(id), {}), "Sign-in", id);
  // One that signs in to nothing has no sign-in to head its rows: Health, as the integration's page calls them.
  for (const id of ["coingecko", "kiwi", "docker", "tailscale", "wp-cli"]) assert.equal(P.signInTitle(byId(id), {}), "Health", id);
  assert.deepEqual([SITE, FOLDER].map((p) => P.signInTitle(MIXED, p)), ["Sign-in", "Health"], "by the profile's own way");
  assert.equal(P.signInTitle(MIXED, {}, { way: "local" }), "Health", "else its connection's");
  assert.match(profile, /<LSection name=\{title\(\)\} id="int-sign-in" action=\{action\(\)\}>\s*<LRows label=\{title\(\)\}>/);
  const way = { fields: [{ name: "server", label: "Server", type: "host" }, { name: "user", label: "Username" }], secrets: [{ name: "user" }, { name: "password" }] };
  assert.deepEqual(P.fieldFacts(way, { server: "mail.example.com", user: "sam", password: "hunter2" }), [{ name: "Server", value: "mail.example.com", code: true }]);
});

test("the Git section: clone with HTTPS or SSH, its key, pull requests, and where it came from", () => {
  for (const words of ['name="Clone with"', '{ value: "https", name: "HTTPS" }', '{ value: "ssh", name: "SSH" }', 'name="Pull requests"', 'title="Clone with SSH?"', 'ok="Use SSH"', 'name="SSH key"', "prs_enabled: on", 'name="Git account" line="From Git settings"'])
    assert.ok(profile.includes(words), words);
  // Pill makes no SSH key (P2-7): it never says one was added, and never leaves one "Being made".
  assert.match(profile, /clones with its own SSH key for \$\{account\(\)\}\. Pill cannot make one for it/);
  assert.doesNotMatch(profile, /SSH key added|Being made|Make a key/);
  assert.match(profile, /profileUpdate\(\{ profile: props\.p\.id, git: \{ \.\.\.git\(\), \.\.\.next \} \}\)/);
  assert.match(profile, /import \{ gitLabel, gitRows \} from "\.\.\/Git";/, "Git.tsx is read, never edited");
  // Git accounts the hub has not moved yet open their old page from GitHub's and GitLab's own.
  assert.match(detail, /line="From Git settings" onOpen=\{\(\) => props\.go\("integrations", \["git", str\(g\(\)\.id\)\]\)\}/);
  assert.doesNotMatch(detail + profile, /integration_migrate_git/, "the hub moves them itself: no button");
  // Every built-in forge has its Git section and its legacy accounts: Forgejo beside GitHub and GitLab.
  assert.match(profile, /const git = \(\) => isGitForge\(e\(\)\.id\) \|\| !!p\(\)\.git_config;/);
  assert.equal((detail.match(/isGitForge\(/g) ?? []).length, 3, "LegacyGit, the legacy section and Profiles");
  assert.doesNotMatch(detail + profile, /id [!=]== "gitlab"/, "no forge list of two");
  assert.doesNotMatch(profile, /It came from the Git settings/, "a row, not a sentence");
  // A project's Integrations never shows a moved Git account beside its forge's row.
  assert.match(source("settings/ProjectParts.tsx"), /const mineGit = createMemo\(\(\) => gitLeft\(gits\(\), ints\.profiles\(\), catalog\(\)\)\.filter\(covered\)\);/);
});

test("removing a profile: the last one disconnects, a browser's pairing is revoked", () => {
  const gh = byId("github");
  const yb = byId("your-browser");
  assert.deepEqual(P.removeSays(gh, undefined, { name: "Work" }, true, "Mac Studio"), { title: "Disconnect GitHub?", lead: "Work is its only profile. Its sign-in is removed from Mac Studio.", ok: "Disconnect" });
  assert.deepEqual(P.removeSays(gh, undefined, { name: "Work" }, false, "Mac Studio"), { title: "Remove the Work profile?", lead: "Its sign-in is removed from Mac Studio. Other GitHub profiles stay.", ok: "Remove" });
  assert.equal(P.removeSays(yb, undefined, { name: "Chrome" }, false, "Sam's MacBook Pro").title, "Revoke Chrome's pairing?");
  assert.equal(P.removeSays(yb, undefined, { name: "Chrome" }, true, "Sam's MacBook Pro").lead.startsWith("Chrome is its only browser. "), true);
  // Dia still connected beside it: Chrome alone goes, by its own name, and is not said to be the only browser.
  const [alone, beside] = [false, true].map((others) => P.removeSays(yb, undefined, { name: "Chrome" }, true, "Sam's MacBook Pro", others));
  assert.deepEqual([alone.title, beside.title], ["Disconnect Your Browser?", "Disconnect Chrome?"]);
  assert.equal(beside.lead, alone.lead.replace("Chrome is its only browser. ", ""));
  assert.match(beside.lead, /^Agents can no longer use Chrome on Sam's MacBook Pro, /);
  assert.equal(beside.ok, "Disconnect");
  assert.deepEqual(P.removeSays(yb, undefined, { name: "Chrome" }, false, "Studio", true), P.removeSays(yb, undefined, { name: "Chrome" }, false, "Studio"), "one of two paired is revoked, whatever else is connected");
  // Named as its integration is titled (Dia), it is not said to be its own only one; signing in to nothing, that is all there is to say.
  assert.deepEqual(P.removeSays(shipped("dia"), undefined, { name: "Dia" }, true, "Mac Studio"), { title: "Disconnect Dia?", lead: "Its sign-in is removed from Mac Studio.", ok: "Disconnect" });
  assert.equal(P.removeSays(shipped("dia"), undefined, { name: "Work" }, true, "Mac Studio").lead, "Work is its only profile. Its sign-in is removed from Mac Studio.");
  assert.equal(P.removeSays(byId("docker"), undefined, { name: "Docker" }, true, "Studio").lead, "Docker is its only profile.");
  // One that signs in to nothing: no sign-in is said to go, hosted or on a machine.
  const lead = (id, p, last, here, k) => P.removeSays(id === "mixed" ? MIXED : byId(id), k, p, last, here).lead;
  assert.deepEqual(P.removeSays(byId("coingecko"), undefined, { name: "Personal" }, true, "this hub"), { title: "Disconnect CoinGecko?", lead: "Personal is its only profile.", ok: "Disconnect" });
  assert.deepEqual(P.removeSays(byId("coingecko"), undefined, { name: "Personal" }, false, "this hub"), { title: "Remove the Personal profile?", lead: "Other CoinGecko profiles stay.", ok: "Remove" });
  assert.equal(lead("docker", { name: "Studio" }, true, "Studio"), "Studio is its only profile.");
  assert.equal(lead("docker", { name: "Studio" }, false, "Studio"), "Other Docker profiles stay.");
  assert.equal(lead("notion", { name: "Personal" }, true, "this hub"), "Personal is its only profile. Its sign-in is removed from this hub.");
  assert.equal(lead("notion", { name: "Personal" }, false, "Home server"), "Its sign-in is removed from Home server. Other Notion profiles stay.");
  assert.equal(lead("mixed", FOLDER, false, "Studio"), "Other WordPress profiles stay.");
  assert.equal(lead("mixed", SITE, false, "Studio"), "Its sign-in is removed from Studio. Other WordPress profiles stay.");
  // Revoked by the browser_id the row's fields keep, then its secrets forgotten, then its row (P1-2, P1-4).
  assert.match(profile, /const paired = pair\(\);[^]*?await removeProfile\(entry\.id, p, \{ pair: paired, node \}\)/, "read before the call");
  assert.match(profile, /label=\{rows\.profilesLoaded\(\) && last\(\) \? `Disconnect \$\{goesAs\(props\.entry, props\.p, others\(\)\)\}` : pair\(\) \? "Revoke pairing" : "Remove profile"\}/, "the last one by what its confirm asks");
});

// ------------------------------------------------------------------ a place's access, a routine, a plugin

test("a level the integration does not offer is never sent again: a legacy standard on a read-only tool is read-only", () => {
  // The hub refuses any level outside runtime.capability_tiers (fix/enforce-capability-tiers, #14120). A place given
  // access before that rule may still hold `standard` on a read-only tool such as WHOOP, Slack or Tailscale.
  const ro = CAT.find((e) => e.levels.length === 1 && e.levels[0] === "read_only");
  assert.ok(ro, "a read-only-only integration ships");
  const offered = ro.levels;
  assert.equal(A.clampOffered(offered, "standard"), "read_only");
  assert.equal(A.clampOffered(offered, "admin"), "read_only");
  assert.equal(A.clampOffered(offered, "read_only"), "read_only");
  assert.equal(A.clampOffered(["read_only", "standard"], "admin"), "standard", "the highest offered at or under it");
  assert.equal(A.clampOffered(["standard", "admin"], "read_only"), undefined, "none under it: nothing, never raised (clamp_to_offered)");
  assert.equal(A.clampOffered([], "admin"), "admin", "nothing offered: as it is");
  const legacy = { place: { kind: "project", project: "atlas" }, integration_id: ro.id, all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: "x", max_capability_tier: "standard" }] };
  const p = prof({ id: "w", integration_id: ro.id, capability_tier: "standard" });
  // Editing one profile's access keeps the others, each held to the offered levels, and never sends `standard`.
  assert.deepEqual(A.grantsWith(legacy, p, "read_only", offered), [{ profile: "x", max_capability_tier: "read_only" }, { profile: "w", max_capability_tier: "read_only" }]);
  assert.deepEqual(A.grantsOf(legacy, offered), [{ profile: "x", max_capability_tier: "read_only" }]);
  assert.equal(A.namedLevel(legacy, prof({ id: "x", capability_tier: "standard" }), offered), "read_only");
  // What setProfileAccess and the sheet's own writes send: the top level held down too.
  assert.match(sheet, /return setAccess\(\{ place, integration_id: integration, \.\.\.wholeOf\(policy, offered\), profiles: grantsWith\(policy, p, level, offered, profiles\) \}\);/);
  assert.match(sheet, /const top = \(\) => wholeOf\(policy\(\), offered\(\)\)\.max_capability_tier;/);
  assert.match(sheet, /max_capability_tier: clampOffered\(offered\(\), max\) \?\? offered\(\)\[0\] \?\? "standard", profiles \}/);
  assert.deepEqual(A.wholeOf(legacy, offered), { all_profiles: false, max_capability_tier: "read_only" });
});

test("a level is only ever held down, never raised: a legacy read-only on a standard-only tool is dropped (N3)", () => {
  // The other direction of #14120: the nine standard-only entries (Zoho, FreeCAD, OpenSCAD). The hub's
  // `clamp_to_offered` gives a legacy read-only grant nothing there; a write that keeps the others must not raise it.
  const so = CAT.find((e) => e.levels.length === 1 && e.levels[0] === "standard");
  assert.ok(so, "a standard-only integration ships");
  const offered = so.levels;
  assert.equal(A.clampOffered(offered, "read_only"), undefined, "never raised to standard");
  assert.equal(A.clampOffered(offered, "admin"), "standard", "held down");
  const legacy = { place: { kind: "project", project: "atlas" }, integration_id: so.id, all_profiles: true, max_capability_tier: "read_only", profiles: [{ profile: "x", max_capability_tier: "read_only" }, { profile: "y", max_capability_tier: "standard" }] };
  // The read-only grant is left out of every write (never re-sent, never raised); the standard one is kept.
  assert.deepEqual(A.grantsOf(legacy, offered), [{ profile: "y", max_capability_tier: "standard" }]);
  const p = prof({ id: "w", integration_id: so.id, capability_tier: "standard" });
  assert.deepEqual(A.grantsWith(legacy, p, "standard", offered), [{ profile: "y", max_capability_tier: "standard" }, { profile: "w", max_capability_tier: "standard" }]);
  assert.deepEqual(A.grantsWith(legacy, p, "read_only", offered), [{ profile: "y", max_capability_tier: "standard" }], "a level under every offered one is not given");
  assert.equal(A.namedLevel(legacy, prof({ id: "x", capability_tier: "standard" }), offered), A.NONE, "it reads as no access, which is what it gives");
  assert.equal(A.namedLevel(legacy, prof({ id: "y", capability_tier: "standard" }), offered), "standard");
  // The whole-integration form at read-only gave nothing: written as the named form, never raised to standard.
  assert.deepEqual(A.wholeOf(legacy, offered), { all_profiles: false, max_capability_tier: "standard" });
  assert.deepEqual(A.wholeOf({ ...legacy, max_capability_tier: "admin" }, offered), { all_profiles: true, max_capability_tier: "standard" });
  // The sheet's first access for a new profile keeps the others the same way.
  const setup = source("settings/integrations/SetupSheet.tsx");
  assert.match(setup, /const kept = grantsOf\(had, offered, profiles\(\)\)\.filter\(\(g\) => g\.profile !== id\);/);
  assert.match(setup, /\.\.\.\(mine \? \[\{ profile: id, max_capability_tier: mine \}\] : \[\]\)/);
});

test("a kept grant is held to its profile's own level too: a legacy admin on a read-only profile is never re-sent (#15473)", () => {
  // computer-1v's Check 4b: GitHub (Read-only, Standard and Admin offered); a read-only profile a place still holds at
  // admin by name. Turning "Every profile" on sent that grant again at admin, and the hub refused the whole write
  // ("a place is never given it past its own tier").
  const offered = byId("github").levels;
  assert.deepEqual(offered, ["read_only", "standard", "admin"]);
  const ro = prof({ id: "ro", capability_tier: "read_only" });
  const std = prof({ id: "std", capability_tier: "standard" });
  const adm = prof({ id: "adm", capability_tier: "admin" });
  const profiles = [ro, std, adm];
  const legacy = { place: { kind: "project", project: "atlas" }, integration_id: "github", all_profiles: false, profiles: [{ profile: "ro", max_capability_tier: "admin" }, { profile: "std", max_capability_tier: "standard" }, { profile: "adm", max_capability_tier: "admin" }, { profile: "gone", max_capability_tier: "admin" }] };
  assert.deepEqual(A.grantsOf(legacy, offered, profiles), [
    { profile: "ro", max_capability_tier: "read_only" },
    { profile: "std", max_capability_tier: "standard" },
    { profile: "adm", max_capability_tier: "admin" },
    { profile: "gone", max_capability_tier: "admin" },
  ], "held down to each profile's own; one it does not know, to the offered levels alone");
  assert.deepEqual(A.grantsOf(legacy, offered)[0], { profile: "ro", max_capability_tier: "admin" }, "without the profiles it cannot know (the old write)");
  // Changing one profile's access keeps its siblings, each held to its own level.
  const sibs = { ...legacy, profiles: [{ profile: "ro", max_capability_tier: "admin" }, { profile: "std", max_capability_tier: "admin" }] };
  assert.deepEqual(A.grantsWith(sibs, adm, "standard", offered, profiles), [
    { profile: "ro", max_capability_tier: "read_only" },
    { profile: "std", max_capability_tier: "standard" },
    { profile: "adm", max_capability_tier: "standard" },
  ]);
  assert.deepEqual(A.grantsWith(sibs, ro, A.NONE, offered, profiles), [{ profile: "std", max_capability_tier: "standard" }]);
  // Never raised either: a profile's own level under every offered one leaves its grant out.
  const soOffered = ["standard"];
  assert.deepEqual(A.grantsOf({ ...legacy, profiles: [{ profile: "ro", max_capability_tier: "admin" }] }, soOffered, profiles), [], "read-only own, standard-only offered: nothing to give");
  // Every write that keeps the named grants hands over the integration's profiles.
  assert.match(sheet, /const write = \(all: boolean, max: Level, profiles = grantsOf\(policy\(\), offered\(\), props\.profiles\)\) =>/);
  assert.match(sheet, /setProfileAccess\(props\.integration, props\.place\.place, policy\(\), p\(\), v as Level \| typeof NONE, offered\(\), props\.profiles\)/);
  assert.match(sheet, /const rest = grantsOf\(policy, offered, profiles\)\.filter\(\(g\) => g\.profile !== p\.id\);/);
  assert.equal(profile.match(/setProfileAccess\([^;]*offered\(\), profilesOf\(rows\.profiles\(\), props\.entry\.id\)\)/g).length, 2, "both of the profile page's writes");
  assert.equal(profile.match(/setProfileAccess\(/g).length, 2);
});

test("a place's access: named profiles, or the whole integration", () => {
  const p = prof({ id: "w", capability_tier: "standard" });
  const pol = { place: { kind: "project", project: "atlas" }, integration_id: "github", profiles: [{ profile: "x", max_capability_tier: "read_only" }] };
  assert.deepEqual(A.grantsWith(pol, p, "read_only"), [{ profile: "x", max_capability_tier: "read_only" }, { profile: "w", max_capability_tier: "read_only" }]);
  assert.deepEqual(A.grantsWith(pol, p, "admin"), [{ profile: "x", max_capability_tier: "read_only" }, { profile: "w", max_capability_tier: "standard" }], "never past its own");
  assert.deepEqual(A.grantsWith({ ...pol, profiles: [{ profile: "w" }] }, p, A.NONE), []);
  assert.equal(A.namedLevel(pol, p), A.NONE);
  assert.equal(A.wholeStart(["read_only", "standard", "admin"]), "admin", "the whole integration starts at the highest offered");
  assert.equal(A.wholeStart(["read_only", "standard"]), "standard");
  assert.equal(A.wholeStart(["read_only"]), "read_only");
  assert.equal(A.wholeStart(byId("github").levels), "admin");
  assert.equal(A.wholeStart(byId("launchdarkly").levels), "standard");
  assert.equal(A.wholeStart([]), "standard", "none offered: standard");
  // Turning "Every profile" on starts there; a level under every offered one is held to the lowest, never raised.
  assert.ok(sheet.includes("onChange={(on) => write(on, on ? wholeStart(offered()) : top())}"));
  assert.equal(A.toolAccessSays(undefined, []), "No access");
  assert.equal(A.toolAccessSays({ all_profiles: true }, []), "Allowed");
  for (const words of ['name="Every profile" line="And the ones you add later"', 'name="Level" line="No profile goes past its own"', '{ value: NONE, name: "No access" }', ">Done</Btn>", 'class="um-int-sheet"', "`${props.name} in ${props.place.name}`"]) assert.ok(sheet.includes(words), words);
  assert.match(sheet, /setAccess\(\{ place: props\.place\.place, integration_id: props\.integration, all_profiles: all, max_capability_tier: clampOffered\(offered\(\), max\) \?\? offered\(\)\[0\] \?\? "standard", profiles \}\)/);
});

test("a new routine from a trigger: its errors in order, its toast, never an inbound address", () => {
  assert.deepEqual(R.routineMissing({ name: "", says: "", check: false, script: "" }), { field: "name", text: "Give the routine a name." });
  assert.deepEqual(R.routineMissing({ name: "A", says: " ", check: false, script: "" }), { field: "says", text: "Say what the agent should do." });
  assert.deepEqual(R.routineMissing({ name: "A", says: "B", check: true, script: "" }), { field: "script", text: "Write the check, or turn it off." });
  assert.equal(R.routineMissing({ name: "A", says: "B", check: false, script: "" }), null);
  assert.equal(R.routineMade(true), "Routine created. Its check waits for your approval.");
  assert.equal(R.routineMade(false), "Routine created");
  assert.equal(R.firstPlace([{ key: "home" }, { key: "atlas" }]), "atlas");
  for (const words of ['title="New routine"', 'name="Check before each run" line="A script decides whether the run goes ahead"', 'hint="Shown word for word when it is approved."', "Give a project or Personal & Home access first.", "howSays(props.trigger)", "routineFromTrigger({"]) assert.ok(routine.includes(words), words);
  // "Goes ahead when" (7.5): what each reading of the check means.
  assert.deepEqual(R.GOES_AHEAD.map((g) => [g.value, g.name]), [["output", "It prints something"], ["exit_code", "It exits with 0"]]);
  assert.equal(R.GOES_AHEAD[0].line, "Printing nothing skips the run. An exit other than 0 counts as a failure.");
  assert.equal(R.GOES_AHEAD[1].line, "Exit 1 skips the run. Any other exit counts as a failure.");
  assert.ok(routine.includes('<LRows label="Goes ahead when" ref={(el) => (goesEl = el)}>'));
  // It watches one profile, of those the place it runs in is given: any other the hub refuses.
  const [work, own] = [prof({ id: "ipr_1", name: "Work" }), prof({ id: "ipr_2", name: "Personal" })];
  const [atlas, home] = [{ place: { kind: "project", project: "atlas" }, key: "atlas" }, { place: { kind: "home" }, key: "home" }];
  const policies = [{ place: atlas.place, integration_id: "github", profiles: [{ profile: "ipr_2" }] }, { place: home.place, integration_id: "github", all_profiles: true }];
  const at = (place) => R.profilesAt(place, policies, "github", [work, own]).map((p) => p.name);
  assert.deepEqual([at(atlas), at(home), at({ place: { kind: "project", project: "other" }, key: "other" }), at(undefined)], [["Personal"], ["Work", "Personal"], [], []]);
  assert.ok(routine.includes("profile: profile()?.id ?? NO_PROFILE,"), "one with no profile is named as the hub names it");
  assert.ok(routine.includes("const waits = () => busy() || !known();"), "never before the profiles and the access are known");
  // The hub refuses a check on a trigger that hands its events on whole: none is offered there.
  assert.match(routine, /<Show when=\{!props\.trigger\.whole\}>\s*<LSwitch name="Check before each run"/);
  const t = { id: "a.b", name: "A", kind: "mcp_poll", poll_interval_secs: 60 };
  const whole = (over) => C.toEntry({ ...BUNDLED_MANIFESTS.find((m) => m.folder === "github"), triggers: [{ ...t, ...over }] }).triggers[0].whole;
  assert.deepEqual([whole({}), whole({ filter_script_supported: false }), whole({ filter_script_supported: true })], [undefined, true, undefined], "left out means yes, as the hub reads it");
  // As shipped: Linear's manifest leaves it out, GitHub's says yes, and none says no.
  const created = byId("linear").triggers.find((x) => x.id === "issues.created");
  assert.deepEqual([created.name, created.whole], ["New issue", undefined]);
  assert.deepEqual(CAT.flatMap((e) => e.triggers.filter((x) => x.whole).map((x) => `${e.id}/${x.id}`)), []);
  assert.equal(C.howSays({ how: "stream" }), "Live");
  // Seconds up to a minute, then the largest unit there are two of: never "Checked every 21600 seconds".
  const every = (s) => C.howSays({ how: "poll", every: s });
  assert.deepEqual([10, 60, 90, 120, 900, 3600, 7200, 21600].map(every), ["10 seconds", "60 seconds", "90 seconds", "2 minutes", "15 minutes", "60 minutes", "2 hours", "6 hours"].map((x) => `Checked every ${x}`));
  assert.deepEqual(CAT.flatMap((e) => e.triggers).map(C.howSays).filter((x) => /\d{3}/.test(x)), [], "none shipped is a count to work out");
  // The trigger is one row under its integration's mark, first, and its whole name is read: a row's value would be cut to a line.
  assert.match(routine, /<div class="um-int-setup">\s*<LRows label="Trigger">\s*<LRow lead=\{<IntegrationIcon id=\{props\.entry\.id\} \/>\} name=/);
});

test("a routine sheet open is never changed under the member: the place it starts in and what it says stay as last known", () => {
  const [home, atlas, bay] = ["home", "atlas", "bay"].map((key) => ({ key }));
  // Worked out again until both lists have come, so the project is not passed over; then it stays.
  const early = R.startIn(undefined, [home], false);
  assert.deepEqual(early, { key: "home", known: false });
  const bays = R.startIn(early, [bay, home], true);
  assert.deepEqual(bays, { key: "bay", known: true });
  assert.equal(R.startIn(bays, [atlas, bay, home], true), bays, "access given to a place before it");
  assert.equal(R.startIn(bays, [], false), bays, "the lists read again after the line dropped");
  assert.deepEqual(R.startIn(bays, [atlas, home], true), { key: "atlas", known: true }, "its own access taken");
  assert.deepEqual([R.noneCan(undefined, [], false), R.noneCan(false, [], true), R.noneCan(true, [], false), R.noneCan(false, [], false), R.noneCan(true, [home], true)], [false, true, true, false, false]);
  for (const words of ["startIn(props.open ? was : undefined, can(), known())", "noneCan(was, can(), known())", "when={!none()}"]) assert.ok(routine.includes(words), words);
  // What a check asks comes in below the fold on a phone: turned on, it is brought into sight.
  assert.ok(routine.includes("onChange={(on) => (setCheck(on), on && requestAnimationFrame(showCheck), true)}"));
});

test("the routine sheet says nothing can use the integration only once the profiles and the access are known; Create waits till then", async () => {
  const [home, atlas] = [{ place: { kind: "home" }, key: "home", name: "Personal & Home" }, { place: { kind: "project", project: "atlas" }, key: "atlas", name: "Atlas" }];
  const at = { profiles: false, policies: false, access: [] };
  const S = await loadTsx("settings/integrations/TriggerRoutineSheet", {
    "./catalog": C,
    "./AccessSheet": { ...A, usePlaces: () => () => [home, atlas] },
    "./api": { NO_PROFILE: "default", integrationRows: () => ({ profilesLoaded: () => at.profiles, policiesLoaded: () => at.policies, policies: () => at.access }) },
    "solid-js": { ...named("Show"), createSignal, createMemo: (f) => f, createEffect: (of, then) => then(of()) },
    "../../kit": named("Btn", "Field", "Sheet"),
    "../DetailParts": named("LRow", "LRows"),
    "../Form": named("LChoice", "LSwitch", "Why"),
  }, { h: H });
  const linear = byId("linear");
  const draw = (profiles) => {
    cells = [];
    cell = 0;
    const all = shown(S.TriggerRoutineSheet({ open: true, onClose: () => {}, entry: linear, trigger: linear.triggers.find((x) => x.id === "issues.created"), profiles }));
    const sheet = all.find((n) => n.tag === "Sheet");
    const create = shown(sheet.props.foot).find((n) => n.props.kind === "pri");
    return { none: wordsOf(all).includes("Nothing can use"), form: all.some((n) => n.tag === "Field"), waits: create?.props["aria-disabled"], runs: all.find((n) => n.props.name === "Runs in")?.props.value, check: all.some((n) => n.tag === "LSwitch") };
  };
  // The project is given one profile by name, which has not come yet.
  at.access = [{ place: atlas.place, integration_id: "linear", profiles: [{ profile: "ipr_1" }] }];
  at.policies = true;
  assert.deepEqual(draw([]), { none: false, form: true, waits: "true", runs: "", check: true }, "the profiles still to come");
  Object.assign(at, { profiles: true, policies: false });
  assert.deepEqual([draw([]).none, draw([]).waits], [false, "true"], "the access still to come");
  at.policies = true;
  const one = [prof({ id: "ipr_1", integration_id: "linear" })];
  assert.deepEqual(draw(one), { none: false, form: true, waits: undefined, runs: "Atlas", check: true });
  // Home can use it too: the project is still where it starts, whichever was known first.
  at.access = [...at.access, { place: home.place, integration_id: "linear", all_profiles: true }];
  assert.equal(draw(one).runs, "atlas");
  at.access = [];
  assert.deepEqual([draw(one).none, draw(one).form], [true, false], "both known, and no place is given it");
});

test("a plugin's page: Custom, Approve while in test, Remove", () => {
  assert.equal(G.pluginKind({ type: "mcp" }), "MCP server");
  assert.equal(G.pluginKind({ type: "cli" }), "Command-line tool");
  assert.equal(G.listedUnder({ cat: "software_cloud", group: "code" }), "Software & Cloud, Code");
  assert.deepEqual(G.approveSays("Parcelpost"), { title: "Approve Parcelpost?", lead: "Agents can use it wherever you give it access.", ok: "Approve" });
  assert.deepEqual(G.removePluginSays("Forgejo", "Mac mini"), { title: "Remove Forgejo?", lead: "Agents can no longer use it. Its files stay on Mac mini.", ok: "Remove" });
  assert.equal(C.pluginHealth({ id: "x", name: "X", line: "", type: "cli", state: "test" }, []).why, "", "its status says it all");
  // Custom stands beside the page's title, in its bar (Integrations.tsx titleEnd), never a line of its own.
  assert.doesNotMatch(plugin, /um-int-tierline|<TierChip/);
  assert.match(source("settings/Integrations.tsx"), /titleEnd: \(path\) => \(customPage\(path\) \? <TierChip tier="plugin" \/> : undefined\),/);
  assert.equal(C.tierChip("plugin"), "Custom", "the chip says Custom");
  assert.match(plugin, /<Show when=\{approvable\(\)\}>\s*<LActs>/);
  // Approve: in test, or approved with its connection gone (disconnected by hand); never on a plugin in error.
  assert.ok(plugin.includes('const approvable = () => p().state !== "error" && !h().fault && (p().state === "test" || (p().state === "ok" && rows.loaded() && !connected()));'));
  assert.ok(plugin.includes("const conn = () => connectionOf(rows.connections(), p().id);"));
  assert.ok(plugin.includes("const connected = () => !!conn();"));
  // m4: never usable, nor "approve it first", until the record's rows are read (no flash on a plugin given access).
  assert.ok(plugin.includes('const usable = () => p().state === "ok" && rows.loaded() && connected();'));
  const broken = C.pluginHealth({ id: "x", name: "X", line: "", type: "cli", state: "error", node: "n1" }, [mac("n1", "Mac mini")]);
  assert.deepEqual([broken.word, broken.status, broken.fault, broken.fix], ["Needs attention", "Not working", true, "Remove"], "a plugin in error is only removed");
  assert.equal(C.pluginHealth({ id: "x", name: "X", line: "", type: "cli", state: "error" }, []).status, "Not working", "before its machine is looked at");
  // Its page says the state, then the reason and what to do; nothing under Connected.
  assert.ok(plugin.includes('<LRow name="Status" line={pluginDetailLine(h())} value={h().word} fault={h().fault} />'));
  assert.equal(G.pluginDetailLine(broken), "Not working. Remove it, then add it again.");
  assert.equal(G.pluginDetailLine(C.pluginHealth({ id: "x", name: "X", line: "", type: "cli", state: "test" }, [])), "Waiting for approval");
  assert.equal(G.pluginDetailLine(C.pluginHealth({ id: "x", name: "X", line: "", type: "cli", state: "ok", node: "n1" }, [mac("n1", "Mac mini", false)])), "Mac mini is not connected.");
  assert.equal(G.pluginDetailLine(C.pluginHealth({ id: "x", name: "X", line: "", type: "cli", state: "ok" }, [])), undefined);
  assert.match(plugin, /label=\{`Remove \$\{p\(\)\.name\}`\}/);
  // Its program and its file are in the technical details, never rows of their own.
  for (const name of ["Kind", "From", "Listed under", "Level"]) assert.ok(plugin.includes(`name="${name}"`), name);
  assert.ok(plugin.includes('<LRow name={p().runs?.mode === "remote_mcp" ? "Runs on" : "Machine"} value={runsOn(p().runs, here())} />'));
  // 7.3: From and Can do; a page whose plugin is not found says whether the hub lists plugins at all.
  assert.equal(G.pluginFrom({ written_by: "Scout" }), "Written by Scout");
  assert.equal(G.pluginFrom({ file: "~/x/pill-plugin.json" }), "Added from a file");
  assert.equal(G.pluginFrom({}), "");
  assert.equal(G.pluginLevel({ level: "read_only" }), "Read-only");
  assert.equal(G.pluginLevel({}), "");
  assert.equal(G.pluginMissingSays(true), "This plugin is no longer here.");
  assert.equal(G.pluginMissingSays(false), "This hub does not list your own plugins yet.");
});

test("a plugin's Access: one line until it is approved, then each place's sheet with the levels its manifest offers", () => {
  assert.equal(G.APPROVE_FIRST_SAYS(), "Approve this plugin to give projects access.");
  // In test: no place is offered, and no sheet opens against a plugin connected nowhere.
  assert.match(plugin, /<Show when=\{usable\(\)\} fallback=\{<Show when=\{rows\.loaded\(\)\}><LEmpty text=\{APPROVE_FIRST_SAYS\(\)\} \/><\/Show>\}>\s*<AccessRows\s+of=\{p\(\)\.name\}\s+places=\{places\(\)\}/);
  assert.match(plugin, /<Show when=\{usable\(\) && place\(\)\}>/);
  // A plugin in error has no Access section at all: it is only removed.
  assert.match(plugin, /<Show when=\{p\(\)\.state !== "error"\}>\s*<LSection name="Access" id="plg-access">/);
  // Remove's confirm names every place that uses it, by a profile or whole.
  assert.ok(plugin.includes("placesUsing(places(), rows.policies(), p().id, profiles())"));
  assert.doesNotMatch(plugin, /placesUsing\([^)]*, \[\]\)/);
  // Approved: its levels and its profiles, as an integration's page gives them.
  assert.ok(plugin.includes("levels={p().levels ?? []} profiles={profiles()} place={pl()}"));
  assert.ok(plugin.includes("const profiles = () => profilesOf(rows.profiles(), p().id);"));
  assert.ok(plugin.includes("profiles().length ? accessSays(policyFor(rows.policies(), pl.place, p().id), profiles()) : toolAccessSays(policyFor(rows.policies(), pl.place, p().id), p().levels ?? [])"));
  assert.doesNotMatch(plugin, /levels=\{\[\]\} profiles=\{\[\]\}/, "never an empty sheet");
});

// ------------------------------------------------------------------ NI-W4: a vault unlocked per lease, locked here

test("NI-W4: a vault's page and its profiles' say Locked and Unlocks each time in Inbox, with Lock now", async () => {
  for (const src of [detail, profile]) {
    assert.doesNotMatch(src, /cannot unlock|from here yet/i, "no dead end");
    assert.doesNotMatch(src, /["`]Unlock(ed)?\b/, "no Unlock offered here: it is per lease, in Inbox");
  }
  // One row: `Locked` as a chip, how it unlocks under its name, and Lock now at its end, by the vault's profile.
  assert.match(detail, /export function VaultRow\(/);
  assert.match(detail, /secretLeaseLock\(\{ vault_profile_id: p\.id \}\)/);
  assert.match(detail, /line=\{left\(\) \? undefined : VAULT_LOCKED\.how\}/);
  assert.match(detail, /<span class="um-int-lock-w">Lock now<\/span>/);
  // `Locked` is said once: the Status over it says the sign-in, which holds, and so does the profile's row in the list.
  assert.equal(D.healthDetailLine({ word: "Connected", status: C.VAULT_LOCKED.word, why: C.VAULT_LOCKED.how }, 1), undefined);
  assert.deepEqual([["bitwarden", "locked"], ["openbao", "locked"], ["bitwarden", "ok"], ["bitwarden", "expired"], ["github", "locked"]].map(([id, auth_state]) => C.vaultAtRest(byId(id), { auth_state })), [true, true, false, false, false]);
  const row = (auth_state, perLease) => D.profileState(byId("bitwarden"), { id: "k", integration_id: "bitwarden" }, prof({ auth_state, capability_tier: "admin" }), [], undefined, perLease);
  assert.deepEqual(row("locked", true), { word: "Admin", fault: false });
  assert.deepEqual(row("locked", false), { word: "Disconnected", fault: false, detail: "Locked" }, "not offered");
  assert.equal(row("unreachable", true).detail, "Unreachable");
  assert.match(detail, /<Show when=\{vault\(\) && !open\(\)\}>\s*<VaultRow integration=\{props\.entry\.id\} profiles=\{props\.profiles\} \/>/, "the integration's page locks every profile");
  assert.match(profile, /<Show when=\{hasFeature\("vault_lease"\) && isLeaseVault\(props\.entry\)\}>\s*<VaultRow integration=\{props\.entry\.id\} profiles=\{\[props\.p\]\} \/>/, "a profile's page locks that one");
  // Lock now: each profile locked by its id, in one go; a refusal in words.
  const sent = [];
  const L = await loadTsx("settings/integrations/Detail", {
    "./catalog": C,
    "../../ui": { str },
    "./AccessSheet": A,
    "../../shell/refusals": { plainWords: (r, f) => r || f },
    "./api": { secretLeaseLock: async (a) => (sent.push(a), a.vault_profile_id === "ipr_b" && sent.length > 2 ? { ok: false, reason: "the vault's machine is offline" } : { ok: true, output: { vault_state: "locked" } }) },
  });
  assert.deepEqual(await L.lockVaults([{ id: "ipr_a" }, { id: "ipr_b" }]), { ok: true });
  assert.deepEqual(sent, [{ vault_profile_id: "ipr_a" }, { vault_profile_id: "ipr_b" }]);
  assert.deepEqual(await L.lockVaults([{ id: "ipr_a" }, { id: "ipr_b" }]), { ok: false, why: "the vault's machine is offline" });
});

test("NI-W4: the vault's row says it is open while a lease's unlock runs, and locked again after", () => {
  const now = 1_900_000_000_000;
  const part = (over) => ({ id: "p1", spec: { kind: "secret_lease", vault_integration: "Bitwarden", vault_profile_id: "ipr_a", vault_state: "unlocked", vault_unlocked_until: now + 90_000, ...over } });
  const until = (parts, profiles = [{ id: "ipr_a" }]) => C.vaultOpenUntil([{ id: "ask_1", parts }], "bitwarden", profiles, now);
  assert.equal(until([part({})]), now + 90_000);
  assert.equal(until([part({}), part({ vault_unlocked_until: now + 120_000 })]), now + 120_000, "the one that runs longest");
  assert.equal(until([part({ vault_unlocked_until: now })]), null, "run out");
  assert.equal(until([part({ vault_state: "locked" })]), null);
  assert.equal(until([part({ vault_integration: "openbao" })]), null, "another vault");
  assert.equal(until([part({ vault_profile_id: "ipr_b" })]), null, "another profile's page");
  assert.equal(until([part({ vault_profile_id: undefined })]), now + 90_000, "a lease that names none draws on the only one");
  assert.equal(C.vaultOpenUntil([{ id: "ask_1" }], "bitwarden", [], now), null);
  // The row says it alone.
  assert.match(detail, /when=\{left\(\)\}/);
  assert.equal(detail.match(/\{VAULT_OPEN\.word\}/g)?.length, 1);
});

test("NI-W4: no vault is said to unlock for a time the member sets, and none for longer than a lease's five minutes", () => {
  for (const m of BUNDLED_MANIFESTS.filter((m) => m.auth?.vault)) assert.ok(m.auth.vault.unlock_ttl_secs <= 300, m.folder);
  for (const id of ["bitwarden", "openbao"]) assert.doesNotMatch(JSON.stringify(BUNDLED_MANIFESTS.find((m) => m.folder === id)), /set time|time you set|paste a token/i, id);
});

// ------------------------------------------------------------------ the whole surface

test("the surface's own rules: one door to the hub, no mid-dot, no secret field, the glossary", () => {
  for (const [file, text] of ALL) {
    assert.doesNotMatch(text, /[·•]/, `${file}: no mid-dot`);
    assert.doesNotMatch(text, /type="password"/, `${file}: no password field`);
    assert.doesNotMatch(text, /\bsend\(|\bread\(|"integration\.[a-z_]+"/, `${file}: every hub call goes through api.ts`);
    assert.doesNotMatch(text, /useRows\("integration_/, `${file}: integration rows only through api.ts`);
    assert.doesNotMatch(text, /Needs you|webhook|"Node\b|>Node\b/i, `${file}: the glossary`);
    assert.doesNotMatch(text, /\.sec\.plc|class="nvls"|class="plc/, `${file}: no legacy card markup`);
    assert.doesNotMatch(text, /orange/i, `${file}: no orange`);
  }
  const css = source("design/integrations.css");
  // Comments cite issues (`#19439`), never colours: only the rules are held to tokens.
  assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ""), /#[0-9a-f]{3,8}\b|rgb\(|hsl\(/i, "tokens only");
  assert.doesNotMatch(css, /margin-inline-start:\s*-|margin-left:\s*-/, "no negative inline-start overhang");
});

const W2src = () => source("settings/integrations/PluginRuns.tsx");
/** Every fact of the technical details, its group's name before its own. */
const factsOf = (groups) => groups.flatMap((g) => g.facts.map((f) => ({ ...f, k: `${g.name}: ${f.k}` })));

test("N1: a plugin's technical details, the same on its page, in Approve's confirm and under Add's check, read from the hub's kept manifest", async () => {
  const W = await loadTsx("settings/integrations/PluginRuns", { "./catalog": C });
  const runs = {
    mode: "cli",
    command: "example",
    args: ["--no-color", "--api-url=https://api.example.com", "two words"],
    env_overrides: { DO_NOT_TRACK: "1", EXAMPLE_TELEMETRY: "off" },
    proxy_allowed: true,
    network_hosts: ["api.example.com"],
    install: { strategy: "github_release", version: "1.4.2", downloads: [{ platform: "darwin_arm64", url: "https://example.com/e.tar.gz", sha256: "0".repeat(64) }], constraints: [] },
    triggers: [{ id: "deploys.failed", name: "Deploy failed", kind: "poll", args: ["deploys", "list", "--after={cursor}"], every_secs: 60 }],
    setup: [
      { step: "login", args: ["auth", "login"] },
      { step: "test", provider: "gmail", args: ["auth", "status"] },
      { step: "test", mcp_tool: "forecast_today", args: ['{"city":"Oslo"}'] },
    ],
    seed_files: ["config/settings.json"],
    extra_envs: ["EXAMPLE_CACHE_DIR"],
    secret_envs: ["EXAMPLE_TOKEN"],
  };
  assert.equal(W.runLine(runs), "example --no-color --api-url=https://api.example.com 'two words'");
  assert.equal(W.shellWord("it's"), `'it'\\''s'`);
  // What Pill fills in stands without quotes, as the hub writes it in an ask; what a shell would open out keeps them.
  for (const filled of ["--after={cursor}", "{param:page}", "{config.settings.base_url}/v1"]) assert.equal(W.shellWord(filled), filled);
  for (const quoted of ["{a,b}", "{1..3}", "{}", "{a", "a}", "{a{b}}", "{two words}"]) assert.equal(W.shellWord(quoted), `'${quoted}'`);
  // m-c: a control, bidi or zero-width character is shown as an escape, never drawn (or reordering what follows).
  assert.equal(W.visible("a\u202eb\u200bc\u0007d\u0085e"), "a\\u{202e}b\\u{200b}c\\u{7}d\\u{85}e");
  assert.equal(W.shellWord("--name=\u202etxt.exe"), "'--name=\\u{202e}txt.exe'");
  assert.equal(W.visible("plain é ü 日本"), "plain é ü 日本", "printable text is left as it is");
  // n3: the line and paragraph separators, and the fillers that draw as blank, are escapes too; a combining mark is not.
  assert.equal(W.visible("a\u2028b\u2029c"), "a\\u{2028}b\\u{2029}c");
  assert.equal(W.visible("x\u115f\u1160\u3164\uffa0\u2800y"), "x\\u{115f}\\u{1160}\\u{3164}\\u{ffa0}\\u{2800}y");
  assert.equal(W.shellWord("--to=\u3164"), "'--to=\\u{3164}'");
  assert.equal(W.visible("e\u0301 \u2801"), "e\u0301 \u2801", "a combining mark, and Braille that draws, are left as they are");
  // m-a: a trigger's line is what the node runs: the program, its own arguments, then the trigger's.
  assert.equal(W.runLine({ mode: "cli", command: "example", args: [...runs.args, ...runs.triggers[0].args] }), "example --no-color --api-url=https://api.example.com 'two words' deploys list --after={cursor}");
  assert.equal(W.triggerCall(runs.triggers[0]), undefined, "it runs the program: no tool is called");
  // An MCP server's calls a tool, as the hub says it in `args`: the tool and what it passes, on which of several servers.
  assert.deepEqual(W.triggerCall({ kind: "mcp_poll", args: ["tools/call", "list_storms", '{"city":"\u202eOslo","limit":50}'] }), ["list_storms", '{"city":"\\u{202e}Oslo","limit":50}']);
  assert.deepEqual(W.triggerCall({ kind: "mcp_poll", args: ["tools/call", "eu", "list_tides", "{}"] }), ["list_tides", "on", "eu"], "a call that passes nothing says no {}");
  assert.deepEqual(W.triggerCall({ kind: "mcp_poll", args: ["tools/call", "list_tides", "{}"] }), ["list_tides"]);
  assert.deepEqual(W.triggerCall({ kind: "mcp_poll", args: ["something", "new"] }), ["something", "new"], "words in no order it knows, as they are");
  assert.deepEqual(W.triggerCall({ kind: "mcp_poll", args: ["a", "b", "c"] }), ["a", "b", "c"], "three of them too: no server is read out of them");
  assert.deepEqual(W.triggerCall({ kind: "mcp_poll", args: ["a", "b", "{}"] }), ["a", "b", "{}"]);
  // P2-1: setup steps, by their way in, and an MCP server's check tool.
  assert.deepEqual(runs.setup.map(W.setupSays), ["Sign in", "Check \u00b7 gmail", "Check"]);
  assert.deepEqual(W.setupWords(runs, runs.setup[0]), ["example", "--no-color", "--api-url=https://api.example.com", "'two words'", "auth", "login"], "an argument with a space in it is one word");
  assert.deepEqual(W.setupWords(runs, runs.setup[2]), ["forecast_today", '{"city":"Oslo"}']);
  assert.equal(W.installSays(undefined), "Nothing");
  assert.equal(W.installSays(runs.install), "Downloads version 1.4.2, checked by SHA-256");
  assert.equal(W.installSays({ strategy: "npm", package: "weatherdesk", version: "1.0.0", downloads: [], constraints: [] }), "npm package weatherdesk@1.0.0, scripts off");
  assert.equal(W.installSays({ strategy: "uv", package: "edgartools[ai]", version: "2.0", downloads: [], constraints: [] }), "Python package edgartools[ai]==2.0, with uv");
  assert.equal(W.installSays({ strategy: "uv", package: "edgartools[ai]", version: "2.0", downloads: [], constraints: [], python: "3.13" }), "Python package edgartools[ai]==2.0, with uv", "the Python it pins is a line of its own");
  assert.equal(W.installSays({ strategy: "system_binary", downloads: [], constraints: [] }, "ffmpeg"), "Nothing: uses ffmpeg already on the machine");
  assert.equal(W.installSays({ strategy: "remote_mcp", downloads: [], constraints: [] }), "Nothing: the server is hosted");
  assert.equal(W.everySays({ kind: "poll", every_secs: 60 }), "Polls every 1 min");
  assert.equal(W.everySays({ kind: "poll", every_secs: 7200 }), "Polls every 2 h");
  assert.equal(W.everySays({ kind: "poll", every_secs: 45 }), "Polls every 45 s");
  assert.equal(W.everySays({ kind: "stream" }), "Listens");
  assert.equal(W.PLATFORM_WORDS.darwin_arm64, "macOS, Apple silicon");
  const hash = `sha256:${"ab".repeat(32)}`;
  const at = { machine: "Mac mini", others: "on" };
  const details = (r, o = {}) => factsOf(W.detailGroups(r, { ...at, ...o }));
  const full = details(runs, { hash, file: "/Users/sam/example/pill-plugin.json" });
  const has = (k, facts = full) => facts.find((f) => f.k === k);
  assert.deepEqual(full.map((f) => f.k), ["What it runs: Command", "What it runs: Variables", "What it runs: Installs", "What it runs: Triggers", "What it runs: Profile files", "What it runs: More variables", "What it runs: Secret variables", "Sign-in: Steps", "Other machines: Access", "Other machines: Network", "Plugin file: File", "Plugin file: Checksum"]);
  assert.equal(has("Sign-in: Steps").help, W.SETUP_HELP());
  // A way in's own variables: with their values, under its id, beside the ones every run is given; not again by name
  // among the rest. The code is drawn by a stub here, so what is pushed is read from the lines each fact is given.
  const ways = { ...runs, provider_env_overrides: { work: { EXAMPLE_ORG: "true" } }, extra_envs: ["EXAMPLE_CACHE_DIR", "EXAMPLE_ORG"] };
  assert.deepEqual(details(ways).map((f) => f.k).filter((k) => /ariables$/.test(k)), ["What it runs: Variables", "What it runs: More variables", "What it runs: Secret variables"]);
  assert.equal(has("What it runs: Variables \u00b7 work", details(ways)).help, W.WAY_HELP());
  assert.deepEqual(W.wayVariables(ways), [{ k: "Variables \u00b7 work", lines: ["EXAMPLE_ORG=true"] }]);
  assert.equal(W.wayVariables({ provider_env_overrides: { "w\u202eork": { A: "1" } } })[0].k, "Variables \u00b7 w\\u{202e}ork");
  assert.deepEqual(W.moreVariables(ways), ["EXAMPLE_CACHE_DIR"]);
  assert.deepEqual([W.wayVariables(runs), W.moreVariables(runs)], [[], ["EXAMPLE_CACHE_DIR"]], "a hub that says none");
  const only = details({ ...ways, env_overrides: {}, extra_envs: ["EXAMPLE_ORG"] }).map((f) => f.k);
  assert.ok(only.includes("What it runs: Variables \u00b7 work") && !only.includes("What it runs: Variables") && !only.includes("What it runs: More variables"), "said though no run sets any, and once");
  // n2: the secrets' variables apart, by name, and said to be names alone.
  assert.equal(has("What it runs: Secret variables").help, W.SECRETS_HELP());
  // n5: the hosts' help says a profile's own site is reached too; no hosts named, that alone.
  assert.match(W.NETWORK_HELP(), /site or server a profile names/);
  assert.equal(has("Other machines: Network").help, W.NETWORK_HELP());
  const noHosts = has("Other machines: Network", details({ ...runs, network_hosts: [] }));
  assert.deepEqual([noHosts.v, noHosts.help], ["Only the site or server a profile names", undefined]);
  // R1-M1: one the hub says reaches no network has no profile's site either.
  assert.equal(has("Other machines: Network", details({ ...runs, network_hosts: [], offline: true })).v, "None");
  // The hash whole, with what it is for where Add is pinned to it; the file's own machine only where it runs on none.
  assert.equal(has("Plugin file: Checksum", details(runs, { hash, hashHelp: "Pinned." })).help, "Pinned.");
  assert.ok(!full.some((f) => f.k === "Plugin file: Machine"));
  // No variables, no triggers, no steps, no hash: those facts, and a group with none, are left out; a hosted server is
  // its Address.
  const bare = { mode: "remote_mcp", args: [], remote_mcp_url: "https://mcp.example.com", env_overrides: {}, proxy_allowed: false, network_hosts: [], triggers: [], setup: [], seed_files: [], extra_envs: [], secret_envs: [] };
  assert.deepEqual(details(bare).map((f) => f.k), ["What it runs: Address", "What it runs: Installs", "Other machines: Access", "Plugin file: Machine"]);
  // A hub that says nothing of what it runs: its program and file, where it says those; else no details at all.
  assert.deepEqual(details(undefined, { program: "example", file: "/x/pill-plugin.json" }).map((f) => f.k), ["What it runs: Command", "Plugin file: File"]);
  assert.deepEqual(W.detailGroups(undefined, at), []);
  // What its browser sign-ins set.
  const signIn = { hosted: false, setup_values: [], extra_params: {}, scopes: [], require_granted_scope: false, token_audiences: [] };
  const signs = (sign_ins) => W.detailGroups({ ...runs, setup: [], sign_ins }, at).find((g) => g.name === "Sign-in")?.facts ?? [];
  const drop = {
    ...signIn,
    hosted: true,
    extra_params: { prompt: "consent", token_access_type: "offline" },
    scopes: [{ level: "read_only", scopes: ["files.read"] }, { level: "standard", scopes: ["files.read", "files.write"] }],
    registration: "dcr",
    redirect_uri: "http://127.0.0.1:51136/callback",
    read_only_enforcement: "both",
    require_granted_scope: true,
    token_audiences: ["https://id.example.com/resources"],
  };
  const SIGN_KEYS = ["Addresses", "Parameters", "Scopes", "Client", "Redirect URI", "Read-only limits", "Accepts tokens for"];
  const keys = (facts) => facts.map((f) => f.k);
  assert.deepEqual(keys(signs([drop])), SIGN_KEYS.slice(1), "a hosted server's addresses are its own to say");
  const cli = { ...signIn, authorize_url: "https://{region.site}/authorize", token_url: "https://{region.site}/token", setup_values: [{ name: "region.site", chosen: true, values: ["eu.example.com", "us.example.com"] }], extra_params: { prompt: "consent" }, scopes: [{ scopes: ["deploys.read"] }], client_id: "{client_id}" };
  assert.deepEqual(keys(signs([cli])), ["Addresses", "Parameters", "Scopes", "Client"], "the addresses first");
  assert.equal(signs([drop]).find((f) => f.k === "Accepts tokens for").help, W.TOKENS_HELP());
  assert.equal(signs([drop]).find((f) => f.k === "Parameters").help, W.PARAMS_HELP());
  assert.deepEqual(keys(signs([{ ...signIn, client_id: "{client_id}" }])), ["Client"]);
  assert.deepEqual(keys(signs([signIn])), [], "nothing set, nothing said");
  // A device sign-in opens no address of the manifest's, and every one its machine calls is said.
  const device = { ...signIn, device_url: "https://x.example/d", token_url: "https://x.example/t", revoke_url: "https://x.example/r", scopes: [{ scopes: ["a.read"] }], client_id: "app" };
  assert.deepEqual(keys(signs([device])), ["Addresses", "Scopes", "Client"]);
  for (const k of ["device_url", "revoke_url"]) assert.deepEqual(keys(signs([{ ...signIn, [k]: device[k] }])), ["Addresses"], k);
  assert.deepEqual(keys(signs(undefined)), [], "a hub that does not say it");
  assert.deepEqual(keys(signs([{ ...signIn, scopes: [{ scopes: [] }] }])), ["Scopes"], "none specified is said, never passed over");
  const src = W2src();
  assert.ok(src.includes("visible(s).split(/(?<=\\/)(?!\\/)/)"), "an address is escaped before it is broken");
  assert.deepEqual(W.HOLDS_WORDS().both, [...W.HOLDS_WORDS().oauth_scopes, ...W.HOLDS_WORDS().tool_annotations]);
  assert.ok(src.includes("Object.entries(s.extra_params).map(([k, v]) => setting(`${k}=${v}`))"), "drawn through visible()");
  assert.ok(src.includes("(url ? [...named(k, way(s)), slashed(url)] : [])") && src.includes('["Client ID from setup", ...fills(s, s.client_id)]'), "addresses through visible(), a setup field never called the member's own");
  // Folded, and shut as it is drawn, on all three; the rest of each surface says none of it (its own rows are below).
  assert.match(src, /<Fold summary="Technical details" class="um-int-tech">/);
  assert.equal(plugin.match(/<TechnicalDetails /g).length, 2, "the page's and Approve's confirm's");
  assert.doesNotMatch(plugin, /<TechnicalDetails[^>]* open|<code>|name="(File|Program|Manifest)"/);
  assert.match(plugin, /<Show when=\{p\(\)\.id\} keyed>\s*<TechnicalDetails [^\n]*others=\{othersAt\(\)\} shut=\{shut\(\)\}[^\n]*\/>\s*<\/Show>\s*<LDanger/, "the page's last but Remove, each plugin's its own");
  assert.match(plugin, /<Confirm open=\{approving\(\)\}[^\n]*>\s*\{\/\*[^*]*\*\/\}\s*<div class="um-int-approve-cf">\s*<Facts label=\{p\(\)\.name\} facts=\{approveFacts\(p\(\), hereAt\(\), shut\(\)\)\} \/>\s*<Refused why=\{why\(\)\} \/>\s*<TechnicalDetails runs=\{p\(\)\.runs\} machine=\{hereAt\(\)\} others="on" shut=\{shut\(\)\}/);
  // R1-M2: why Approve was refused stands over the details and is brought into sight, once: never under a long open list.
  assert.doesNotMatch(plugin.match(/<Confirm open=\{approving\(\)\}[^\n]*/)[0], /why=/);
  assert.match(plugin, /if \(why\) requestAnimationFrame\(\(\) => el\?\.scrollIntoView\(\{ block: "nearest" \}\)\);/);
  assert.match(plugin, /const approve = async \(\) => \{\s*(\/\/[^\n]*\s*)*setWhy\(""\);/, "the same refusal twice is said twice");
  // The sign-in link in a profile's setup has `um-int-approve` to itself (SetupKinds.tsx): the confirm's is its own.
  const css = source("design/integrations.css");
  assert.doesNotMatch(plugin + src, /um-int-approve(?!-cf)/);
  assert.deepEqual(css.match(/^.*\.um-int-approve(?!-cf)\b.*$/gm), [".um-int-code > .um-int-approve {", ".um-int-approve > .um-int-link-t {"]);
  // The one mid-dot here is between a label's two parts (`DOT`), as an escape: never typed into a sentence.
  assert.doesNotMatch(src, /\u00b7/, "no mid-dot typed");
  assert.equal(src.match(/\\u00b7/g).length, 1);
});

test("itm_01MAS6EYAC467GECEYCXX9KKEQ: a hosted server's address says what a setup choice makes of it, and its sign-in where else it goes", async () => {
  // Drawn as text, a line each: what a member reads, whichever pieces it is made of.
  const h = `(tag, props, ...kids) => typeof tag === "function" && tag.name !== "__F" ? tag({ ...props, children: kids.length > 1 ? kids : kids[0] }) : kids.flat(9).filter((x) => x != null && x !== false).join("") + (props?.class === "um-int-runs-l" ? "\\n" : "")`;
  const W = await loadTsx("settings/integrations/PluginRuns", { "./catalog": C, "solid-js": { For: (p) => p.each.map((x) => p.children(x)) } }, { h });
  const hosted = { mode: "remote_mcp", args: [], env_overrides: {}, proxy_allowed: true, network_hosts: [], triggers: [], setup: [], seed_files: [], extra_envs: [], secret_envs: [] };
  const said = (r, group, k) => W.detailGroups({ ...hosted, ...r }, { machine: "Mac mini", others: "test" }).find((g) => g.name === group)?.facts.find((f) => f.k === k)?.v.split("\n").map((l) => l.trim()).filter(Boolean);
  const address = (remote_mcp_url, remote_mcp_values) => said({ remote_mcp_url, remote_mcp_values }, "What it runs", "Address");
  const books = "https://books.example.{region.tld}/mcp";
  assert.deepEqual(address(books, [{ name: "region.tld", chosen: true, values: ["com", "e\u202eu"] }]), [books, "{region.tld} is one of", "com e\\u{202e}u"], "every value, none of it hidden");
  assert.deepEqual(address(books, [{ name: "region\u200b.tld", chosen: true, values: ["com"] }, { name: "sub", chosen: false, values: ["acme"] }]), [books, "{region\\u{200b}.tld} is one of", "com", "{sub} starts as", "acme"]);
  assert.deepEqual(address(books, undefined), [books], "a hub that does not say it");
  const signIn = { hosted: true, setup_values: [], extra_params: {}, scopes: [], require_granted_scope: false, token_audiences: [] };
  const addresses = (...sign_ins) => said({ remote_mcp_url: "https://{subdomain}.example.com/mcp", sign_ins }, "Sign-in", "Addresses");
  assert.deepEqual(addresses({ ...signIn, sign_in_hosts: ["login.example.net", "id\u2060.example.org"] }), ["Besides the server's own", "login.example.net id\\u{2060}.example.org"]);
  assert.deepEqual(addresses({ ...signIn, provider: "work", sign_in_hosts: ["login.example.net"] }, { ...signIn, provider: "home" }), ["Besides the server's own \u00b7 work", "login.example.net"]);
  assert.deepEqual(addresses({ ...signIn, sign_in_hosts: ["accounts.example.org", "*.example.net"] }), ["Besides the server's own", "accounts.example.org *.example.net"], "a wildcard as it is written");
  assert.equal(addresses(signIn), undefined, "none said, no fact");
  // The fixed headers stay unsaid, whatever the hub's answer holds.
  // The machine that keeps its file, before the machines have come: begun as a value, as in Approve's confirm.
  const kept = (machine) => W.detailGroups(hosted, { machine, others: "test" }).flatMap((g) => g.facts).find((f) => f.k === "Machine")?.v;
  assert.deepEqual([kept("its machine"), kept("Mac mini")], ["Its machine", "Mac mini"]);
  assert.ok(!JSON.stringify(W.detailGroups({ ...hosted, remote_mcp_url: books, remote_mcp_headers: { "x-region": "eu-only" } }, { machine: "Mac mini", others: "test" })).includes("eu-only"));
});

test("itm_01MARMZEM03SZF823NJTR9SYJH: what Approve's confirm says unfolded, and other machines as the plugin's own machine stands", async () => {
  const W = await loadTsx("settings/integrations/PluginRuns", { "./catalog": C });
  const cli = { mode: "cli", args: [] };
  const mcp = { mode: "stdio_mcp", local_host_only: true };
  const hosted = { mode: "remote_mcp", remote_mcp_url: "https://mcp.example.com:8443/mcp?x=1" };
  const says = (...a) => W.otherMachinesSays(...a);
  // The owner's switch, or that approving lets them.
  assert.deepEqual([says("on", "Mac mini"), says("off", "Mac mini"), says("test", "Mac mini")], [{ v: "Can use it through Mac mini" }, { v: "Cannot use it" }, { v: "Cannot use it until approved" }]);
  assert.deepEqual([says("on", "Mac mini", mcp), says("on", "Mac mini", { ...cli, local_host_only: true })], [{ v: "Can use it through Mac mini", also: "Not sandboxed" }, { v: "Can use it through Mac mini" }]);
  // Its machine lets none in: said so, and why, in test as once it is approved; never "until approved".
  for (const at of ["on", "test"]) {
    assert.deepEqual(says(at, "Mac mini", cli, "cannot"), { v: "Cannot use it yet", help: "Not supported on Mac mini." });
    assert.deepEqual(says(at, "Mac mini", cli, "offline"), { v: "Not known yet", help: "Mac mini is offline." }, "away is not a no");
    assert.deepEqual(says(at, "Mac mini", cli, "unknown"), { v: "Not known yet", help: "Waiting to hear from Mac mini." });
    assert.deepEqual(says(at, "A machine that is gone", mcp, "gone"), { v: "Cannot use it", help: "Its machine is gone." });
  }
  // What of it is not sandboxed is said however its machine stands, but for one that is gone; never in test, nor switched off.
  const out = { ...cli, unconfined: true, triggers: [{ id: "a", name: "A", kind: "poll", args: [] }] };
  for (const [shut, v, help] of [["cannot", "Cannot use it yet", "Not supported on Mac mini."], ["offline", "Not known yet", "Mac mini is offline."], ["unknown", "Not known yet", "Waiting to hear from Mac mini."]]) {
    assert.deepEqual(says("on", "Mac mini", out, shut), { v, help, also: "Triggers not sandboxed" });
    assert.deepEqual(says("test", "Mac mini", out, shut), { v, help });
    assert.deepEqual(says("off", "Mac mini", out, shut), { v: "Cannot use it" });
  }
  assert.deepEqual(says("on", "A machine that is gone", out, "gone"), { v: "Cannot use it", help: "Its machine is gone." });
  // As drawn, in Approve's confirm and under Access: the word on it, why, then what is not sandboxed, all lines of the value.
  const drawn = (tag, props, ...kids) => (typeof tag === "function" ? { lines: props.lines } : { tag, class: props?.class, kids });
  const WL = await loadTsx("settings/integrations/PluginRuns", { "./catalog": C }, { h: `(${drawn})` });
  const GL = await loadTsx("settings/integrations/PluginDetail", { "./catalog": C, "./AccessSheet": A, "./Detail": D, "./PluginRuns": WL });
  const row = { id: "x", name: "X", line: "", type: "cli", state: "test", level: "standard", runs: out };
  for (const [shut, v, help] of [["cannot", "Cannot use it yet", "Not supported on Mac mini."], ["offline", "Not known yet", "Mac mini is offline."], ["unknown", "Not known yet", "Waiting to hear from Mac mini."]]) {
    const lines = [v, { tag: "span", class: "um-int-runs-why", kids: [help] }, "Triggers not sandboxed"];
    assert.deepEqual(GL.approveFacts(row, "Mac mini", shut).at(-1), { k: "Other machines", v: { lines } }, shut);
    assert.deepEqual(WL.otherMachinesFact("Access", says("on", "Mac mini", out, shut)), { k: "Access", v: { lines } }, shut);
  }
  assert.deepEqual(WL.otherMachinesFact("Access", says("on", "Mac mini", out)), { k: "Access", v: { lines: ["Can use it through Mac mini", "Triggers not sandboxed"] } }, "as it was where it can");
  // The owner's own off needs no reason; a hosted server is the hub's call for every machine, whatever else is so.
  assert.deepEqual(says("off", "Mac mini", cli, "cannot"), { v: "Cannot use it" });
  for (const at of ["on", "off"]) assert.deepEqual(says(at, "Mac mini", hosted, "cannot"), { v: W.HOSTED_EVERYWHERE() });
  assert.deepEqual(says("test", "Mac mini", hosted, "cannot"), { v: "Cannot use it until approved" }, "in test no agent may use it, whatever runs it");
  // Where it runs: its machine, or a hosted server's host; one with none is said as it is written, unseen characters shown.
  assert.deepEqual([W.runsOn(cli, "Mac mini"), W.runsOn(undefined, "Mac mini"), W.runsOn(hosted, "Mac mini")], ["Mac mini", "Mac mini", "mcp.example.com:8443"]);
  const at = (...urls) => W.runsOn({ mode: "remote_mcp", remote_mcp_url: urls[0], ...(urls.length > 1 ? { remote_mcp_servers: urls } : {}) }, "x");
  assert.deepEqual([at("m\u200bcp"), at()], ["m\\u{200b}cp", "Hosted server"]);
  // R1-P2-2: a host a profile fills in is never said, neither its braces nor an engine's encoding of them: an input's, one
  // with a port of its own, a choice's, part of a host. A field after the host leaves the host as it is.
  for (const url of ["https://{endpoint}", "https://{site}/m\u200bcp", "https://{host}:{port}/mcp", "https://{region.mcp}/mcp", "https://{subdomain}.example.com/mcp", "https://%7Bhost%7D/mcp", "{endpoint}"]) assert.equal(at(url), "Hosted server", url);
  assert.equal(at("https://mcp.example.com/{tenant}/mcp"), "mcp.example.com");
  assert.deepEqual([at("https://{a}/mcp", "https://{b}/mcp"), at("https://{a}/one", "https://{a}/two")], ["2 hosted servers", "Hosted server"]);
  // Several servers behind one sign-in: counted by host, never the first alone; each address in the details.
  const bundle = { ...hosted, remote_mcp_url: "https://a.example.com/one", remote_mcp_servers: ["https://a.example.com/one", "https://a.example.com/two", "https://b.example.com/mcp"] };
  assert.deepEqual([W.runsOn(bundle, "x"), W.runsOn({ ...bundle, remote_mcp_servers: bundle.remote_mcp_servers.slice(0, 2) }, "x")], ["2 hosted servers", "a.example.com"]);
  // The confirm: a plain fact each, none of them code; what the hub does not say is left out.
  const p = (o) => ({ id: "x", name: "X", line: "", type: "cli", state: "test", level: "standard", runs: cli, ...o });
  const facts = (o, shut) => G.approveFacts(p(o), "Mac mini", shut).map((f) => [f.k, f.v, ...(f.help ? [f.help] : [])]);
  assert.deepEqual(facts({}), [["Kind", "Command-line tool"], ["Runs on", "Mac mini"], ["Can do", "Reads and makes changes"], ["Other machines", "Can use it through Mac mini"]]);
  // Not named yet, before the machines have come: a value begins as those beside it do, a sentence says it as it was.
  const unheard = (o, shut) => G.approveFacts(p(o), "its machine", shut).slice(1).map((f) => [f.k, f.v, f.help]);
  assert.deepEqual(unheard({ level: undefined }), [["Runs on", "Its machine", undefined], ["Other machines", "Can use it through its machine", undefined]]);
  assert.deepEqual(unheard({ level: undefined, runs: hosted })[0], ["Runs on", "mcp.example.com:8443", undefined]);
  assert.equal(W.runsOn(cli, "mac mini"), "mac mini", "a machine's own name as it is written");
  assert.equal(W.runsOn(cli, ""), "", "nothing where the page says nothing");
  assert.deepEqual(facts({}, "cannot").at(-1), ["Other machines", "Cannot use it yet", "Not supported on Mac mini."]);
  assert.deepEqual(facts({ type: "mcp", level: "admin", runs: hosted }), [["Kind", "MCP server"], ["Runs on", "mcp.example.com:8443"], ["Can do", "Full access"], ["Other machines", W.HOSTED_OTHERS()]]);
  assert.deepEqual(facts({ runs: hosted }, "cannot").at(-1), ["Other machines", "Can use it"], "it asks nothing of a machine");
  assert.deepEqual(facts({ level: undefined, runs: undefined }), [["Kind", "Command-line tool"], ["Runs on", "Mac mini"]]);
});

test("why a plugin's Approve, Remove or Allow was refused ends as a built-in's does: one full stop", async () => {
  const L = await load("settings/integrations/lateAnswer", {
    "solid-js": "const createRoot = (f) => f(() => {}), onCleanup = () => {};",
    "../../kit": "const toast = () => {}, dismissToast = () => {}, onAddressChange = () => {};",
  });
  const G = await loadTsx("settings/integrations/PluginDetail", { "./catalog": C, "./AccessSheet": A, "./Detail": D, "./api": { PLUGINS_NOT_HERE: "not_here" }, "./lateAnswer": L });
  for (const [reason, says] of [["Mac mini is away", "Mac mini is away."], ["The hub refused it.", "The hub refused it."], ["Still in use. Stop it first.", "Still in use. Stop it first."], ["", "Not approved."]]) {
    assert.equal(G.refusedSays(reason, "Not approved"), says);
    assert.equal(G.refusedSays(reason, "Not approved"), L.whySays(reason, "Not approved"));
  }
  assert.equal(G.refusedSays("not_here", "Not approved"), "This hub cannot change your own plugins yet. Update Pill on it, then try again.");
  assert.ok(plugin.includes('setAskWhy(whySays(a.reason, "Not allowed"))'));
  assert.doesNotMatch(plugin, /plainWords/);
});

test("R1-P2-1: other machines, in test and approved, for each way the plugin's machine may stand", async () => {
  const W = await loadTsx("settings/integrations/PluginRuns", { "./catalog": C });
  const caps = { can: { sandboxes_integrations: true, online: true }, cannot: { sandboxes_integrations: false, online: true }, offline: { sandboxes_integrations: false, online: false } };
  const G = await loadTsx("settings/integrations/PluginDetail", {
    "./catalog": C,
    "./AccessSheet": A,
    "./Detail": D,
    "./PluginRuns": W,
  });
  const M = await machineGate(caps);
  const machines = [mac("can", "Mac mini"), mac("cannot", "Mac mini"), mac("offline", "Mac mini", false), mac("unknown", "Mac mini")];
  const conn = { id: "k" };
  /** What the page's details and Approve's confirm say of a plugin on `node`, and whether Approve is offered. */
  const said = (state, node, k) => {
    const p = { id: "x", name: "X", line: "", type: "cli", state, node, level: "standard", runs: { mode: "cli", args: [] } };
    const shut = M.pluginShut(p, node, machines, true);
    const { v, help } = W.otherMachinesSays(G.pluginOthersAt(p, true, k), "Mac mini", p.runs, shut);
    const f = G.approveFacts(p, "Mac mini", shut).find((x) => x.k === "Other machines");
    return { page: [v, help], confirm: [f.v, f.help], fault: C.pluginHealth(p, machines).fault };
  };
  const THROUGH = "Can use it through Mac mini";
  const why = {
    cannot: ["Cannot use it yet", "Not supported on Mac mini."],
    offline: ["Not known yet", "Mac mini is offline."],
    unknown: ["Not known yet", "Waiting to hear from Mac mini."],
    gone: ["Cannot use it", "Its machine is gone."],
  };
  assert.deepEqual(said("test", "can"), { page: ["Cannot use it until approved", undefined], confirm: [THROUGH, undefined], fault: false });
  assert.deepEqual(said("ok", "can", conn), { page: [THROUGH, undefined], confirm: [THROUGH, undefined], fault: false });
  // A machine that is offline or gone is a fault of the plugin's health, which offers no Approve: its reason is said all the same.
  for (const [node, says] of Object.entries(why))
    for (const [state, k] of [["test", undefined], ["ok", conn], ["ok", undefined]]) assert.deepEqual(said(state, node, k), { page: says, confirm: says, fault: node === "offline" || node === "gone" }, `${state} ${node}`);
  // Off is the owner's own word alone, wherever the machine stands; approved, but not read yet, is as the hub has it by default.
  for (const node of ["can", ...Object.keys(why)]) assert.deepEqual(said("ok", node, { ...conn, proxy_allowed: false }).page, ["Cannot use it", undefined], node);
  const at = (state, loaded, k) => G.pluginOthersAt({ state }, loaded, k);
  assert.deepEqual([at("test", false), at("test", true), at("ok", false), at("ok", true), at("ok", true, conn), at("ok", true, { proxy_allowed: false })], ["test", "test", "on", "test", "on", "off"]);
  // DP-P2-5: the page's Level says what it can do in Approve's words.
  assert.deepEqual(["read_only", "standard", "admin", undefined].map((level) => G.pluginCan({ level })), ["Reads only", "Reads and makes changes", "Full access", undefined]);
  assert.ok(plugin.includes('<LRow name="Level" line={pluginCan(p())} value={x()} />'));
});

test("a plugin's ask goes on below a long line past where any of its lines starts", async () => {
  const { firstWord, hangOf, wordsKept } = await loadTsx("md/Code");
  assert.equal(hangOf("New station\n  Calls list_stations"), 4, "at least 4");
  assert.equal(hangOf("Scopes\n  team:\n    Read-only: files.read\n    Standard: files.write"), 6, "past the levels under a way in, the deepest the hub sets in");
  assert.equal(hangOf("if x:\n\t\t\treturn y"), 8, "a tab is 2");
  assert.equal(hangOf(`a\n${" ".repeat(40)}b`), 16, "and at most 16, on a phone too");
  assert.equal(hangOf(`a\n${" ".repeat(40)}\n`), 4, "a line of spaces alone starts nothing");
  // Its first word goes on below as the line does (a long host, alone on its line), unless the line starts past that.
  const flows = ["k3j9x7q2ab.execute-api.eu-central-1.amazonaws.com", "https://www.googleapis.com/auth/drive.readonly", "    Read-only: files.read", "--output x"];
  assert.deepEqual(flows.map((line) => firstWord(line, 6)), flows.map(() => "flows"), "broken after a hyphen or a slash");
  const anywhere = ["New storm-warning", `  ${"0".repeat(64)}`, `  ${"LONG_NAME_".repeat(4)}=a-b`, "\t\t\treturn y"];
  assert.deepEqual(anywhere.map((line) => firstWord(line, 8)), anywhere.map(() => "anywhere"), "none near the word's own start");
  assert.equal(firstWord(`${" ".repeat(40)}--output`, 16), "", "less room on its first row than below: kept whole, or `--` stands alone");
  assert.ok(["a", `${" ".repeat(14)}b`].every((line) => firstWord(line, hangOf(`a\n${" ".repeat(14)}b`))), "every line up to the most does");
  // So does any word that starts no further in than that, or a short word before it is drawn under its first row.
  const kept = (line, hang = 4) => wordsKept(line, hang).filter(([, k]) => k !== undefined).map(([, k]) => k);
  const path = "/Users/sam/projects/harbor/reports/archive/old.csv";
  assert.deepEqual(kept(`rm ${path} --verbose`), ["anywhere", "flows", ""], "a short command's long path, not what follows it");
  assert.deepEqual([kept(`ssh ${path}`), kept(`curl ${path}`), kept(`echo --flag ${path}`)], [["anywhere", "flows"], ["anywhere", ""], ["anywhere", "", ""]], "at the hang, and one past it");
  assert.deepEqual([kept(`rm\t${path}`), kept(`cat\t${path}`), kept(`\trm ${path}`, 5)], [["anywhere", "flows"], ["anywhere", ""], ["anywhere", "flows"]], "a tab is 2");
  assert.deepEqual(kept(`  rm ${path}`, 4), ["anywhere", ""], "counted from the line's edge, not its first word");
  assert.deepEqual(kept(`${" ".repeat(40)}rm ${path}`, 16), ["", ""], "none, of a line that starts past it");
  assert.equal(wordsKept(`rm  ${path}\t-v`, 4).map(([part]) => part).join(""), `rm  ${path}\t-v`, "its words as they were");
  // A `NAME=value` parts after its `=` (Settings' `setting`), its value kept by the same rule: in the flow at the hang, boxed past it.
  const values = (line, hang = 4) => wordsKept(line, hang).filter(([part]) => part.trim()).map(([part, , value]) => (value ? [part.slice(0, value[0]), value[1]] : null));
  assert.deepEqual(values("TIDE_REPORTS=off"), [["TIDE_REPORTS=", ""]]);
  assert.deepEqual(values("A=off"), [["A=", "flows"]], "at the hang, with as much room as any row below");
  assert.deepEqual(values("env A=off HOST=api.example.com/a=b ls"), [null, ["A=", ""], ["HOST=", ""], null], "each of several, at its first `=` alone");
  assert.deepEqual(values(`EMPTY= --output=x https://a.example/?q=1 {"a":"b=c"} 2=3`), [null, null, null, null, null], "nothing to part, or no name");
});

test("itm_01MAQ6RNZBWMRJPTDRY3C134K0: a plugin's helper programs and extra ports, in its technical details", async () => {
  // Its JSX drawn as a tree here, so what a fact shows is read, not only that it is there.
  const W = await loadTsx(
    "settings/integrations/PluginRuns",
    { "./catalog": C, "solid-js": { For: (p) => p.each.map(p.children) } },
    { h: "(t, p, ...c) => (t === __F ? c : typeof t === 'function' ? t({ ...p, children: c.length > 1 ? c : c[0] }) : { t, cls: p?.class, c })" },
  );
  const text = (n) => (Array.isArray(n) ? n.map(text).join("") : n && typeof n === "object" ? text(n.c) : n === null || n === undefined ? "" : String(n));
  const all = (n, cls) => (Array.isArray(n) ? n.flatMap((x) => all(x, cls)) : n && typeof n === "object" ? [...(n.cls === cls || n.t === cls ? [n] : []), ...all(n.c, cls)] : []);
  const says = (n) => text(n).replace(/\s+/g, " ").trim();
  const base = { mode: "cli", command: "mailroom", args: [], env_overrides: { A: "1" }, proxy_allowed: true, network_hosts: ["imap.example.com"], triggers: [], setup: [{ step: "test", args: [] }], seed_files: [], extra_envs: [], secret_envs: ["T"] };
  const own = (port, security) => ({ port, default_ports: [], security });
  const field = (port_field, default_ports, security) => ({ port_field, default_ports, security });
  const mail = { ...base, exec_helpers: ["printenv", "trivy"], egress_ports: [own(993, "tls"), own(587, "smtp_starttls"), field("imap_port", [993], "tls"), field("smtp_port", [587, 2587], "smtp_starttls"), field("alt_port", [], "tls")] };
  const hash = `sha256:${"ab".repeat(32)}`;
  const facts = (r, o = {}) => factsOf(W.detailGroups(r, { machine: "Mac mini", others: "on", hash, ...o })).map((f) => ({ ...f, k: f.k.replace(/^Other machines: /, "") }));
  const keys = (r, o) => facts(r, o).map((f) => f.k);
  const fact = (r, k, o) => facts(r, o).find((f) => f.k === k);
  // DP-P1-2: each word of a command, and each part of an address or a path, whole on its line (`.arg`).
  const args = (v) => all(v, "arg").map(text);
  const cmds = { ...base, args: ["two words"], triggers: [{ id: "t", name: "Deploy failed", kind: "poll", every_secs: 60, args: ["list", "--status", "failed"] }], setup: [{ step: "test", provider: "work", args: ["auth", "--json"] }] };
  assert.deepEqual(args(fact(cmds, "What it runs: Command").v), ["mailroom", "'two words'"]);
  assert.deepEqual(args(fact(cmds, "What it runs: Triggers").v), ["mailroom", "'two words'", "list", "--status", "failed"]);
  assert.deepEqual(args(fact(cmds, "Sign-in: Steps").v), ["mailroom", "'two words'", "auth", "--json"]);
  assert.equal(says(all(fact(cmds, "What it runs: Triggers").v, "code")), "mailroom 'two words' list --status failed", "copied, it is the command");
  assert.deepEqual([says(all(fact(cmds, "What it runs: Triggers").v, "um-int-runs-k")), says(all(fact(cmds, "Sign-in: Steps").v, "um-int-runs-k"))], ["Deploy failed \u00b7 Polls every 1 min", "Check \u00b7 work"]);
  // An MCP server's trigger and check: the tool each calls, its server's program in front of neither.
  const polls = { ...cmds, mode: "stdio_mcp", triggers: [{ id: "t", name: "Storm near", kind: "mcp_poll", every_secs: 300, args: ["tools/call", "list_storms", '{"city":"Oslo", "near":["a", "b"]}'] }], setup: [{ step: "test", mcp_tool: "whoami", args: ["{}"] }] };
  assert.equal(says(fact(polls, "What it runs: Triggers").v), 'Storm near \u00b7 Polls every 5 minCalls list_storms {"city":"Oslo", "near":["a", "b"]}');
  assert.equal(says(fact(polls, "Sign-in: Steps").v), "CheckCalls whoami {}");
  assert.deepEqual([args(fact(polls, "What it runs: Triggers").v), args(fact(polls, "Sign-in: Steps").v)], [["list_storms", '{"city":"Oslo",', '"near":["a",', '"b"]}'], ["whoami", "{}"]], "the call's own words are code, broken between its fields; \"Calls\" is not");
  // On a phone it stacks as the facts around it do, whatever it installs.
  assert.equal(fact(polls, "What it runs: Installs").long, true);
  // What a package is held to is named, as an ask names it: never more of what is above it.
  const held = fact({ ...base, install: { strategy: "uv", package: "mailroom", version: "2.0", downloads: [], constraints: ["numpy<3", "lxml>=5"] } }, "What it runs: Installs").v;
  assert.equal(says(held), "Python package mailroom==2.0, with uvHeld tonumpy<3lxml>=5");
  assert.equal(says(all(held, "um-int-runs-k")), "Held to");
  assert.match(readFileSync(new URL("../../../crates/record/src/reduce/plain.rs", import.meta.url), "utf8"), /Head\("Held to"\.to_owned\(\)\)/);
  // So is the Python it pins, before it: the manifest's own word, escaped once, and nothing of it where none is pinned.
  const pinned = (install) => fact({ ...base, install: { strategy: "uv", package: "mailroom", version: "2.0", downloads: [], constraints: ["numpy<3"], ...install } }, "What it runs: Installs").v;
  assert.equal(says(pinned({ python: "3.13" })), "Python package mailroom==2.0, with uvPython3.13Held tonumpy<3");
  assert.deepEqual([all(pinned({ python: "3.13" }), "um-int-runs-k").map(says), all(pinned({ python: "3.13" }), "code").map(says)], [["Python", "Held to"], ["3.13", "numpy<3"]]);
  assert.deepEqual(all(pinned({ python: "3.1\u202e3" }), "code").map(says), ["3.1\\u{202e}3", "numpy<3"]);
  assert.equal(says(pinned({ python: "3.13", constraints: [] })), "Python package mailroom==2.0, with uvPython3.13");
  assert.equal(says(pinned({ python: "" })), says(pinned({})));
  assert.match(readFileSync(new URL("../../../crates/record/src/reduce/plain.rs", import.meta.url), "utf8"), /Head\("Python"\.to_owned\(\)\)/);
  const hostedPolls = { ...polls, mode: "remote_mcp", command: undefined, args: [], remote_mcp_url: "https://mcp.example.com" };
  assert.equal(says(fact(hostedPolls, "What it runs: Triggers").v), says(fact(polls, "What it runs: Triggers").v), "hosted, the same");
  assert.deepEqual(args(fact(base, "Plugin file: File", { file: "/Users/sam/x-y/pill-plugin.json" }).v), ["/", "Users/", "sam/", "x-y/", "pill-plugin.json"]);
  // A variable too wide for its line breaks after its `=`, never a letter from its end; read or copied, it is as it is written.
  const env = fact({ ...base, env_overrides: { API_HOST: "api.example.com/a=b c", EMPTY: "", ODD: "x\u202ey" } }, "What it runs: Variables").v;
  assert.deepEqual(all(env, "code").map((c) => args(c)), [["API_HOST=", "api.example.com/a=b c"], ["EMPTY=", ""], ["ODD=", "x\\u{202e}y"]]);
  assert.deepEqual(all(env, "code").map(text), ["API_HOST=api.example.com/a=b c", "EMPTY=", "ODD=x\\u{202e}y"]);
  // A templated server's whole address, said in the details as it is written.
  const templated = { ...base, mode: "remote_mcp", remote_mcp_url: "https://{host}:{port}/mcp" };
  assert.equal(says(fact(templated, "What it runs: Address").v), "https://{host}:{port}/mcp");
  const LINES = ["993 TLS", "587 SMTP STARTTLS", "imap_port default 993 TLS", "smtp_port defaults 587, 2587 SMTP STARTTLS", "alt_port from setup TLS"];

  // With whether other machines may use it, and the hosts they reach, in one group before the file.
  const FULL = ["What it runs: Command", "What it runs: Variables", "What it runs: Installs", "What it runs: Secret variables", "Sign-in: Steps", "Access", "Helper programs", "Network", "Extra ports", "Plugin file: Checksum"];
  assert.deepEqual([fact(mail, "Helper programs").long, "help" in fact(mail, "Helper programs")], [true, false], "its group says whose calls");
  assert.deepEqual([fact(mail, "Extra ports").long, fact(mail, "Extra ports").help], [true, "Besides 443."]);
  // All of it whatever Access is: in test, what approving opens; off, what turning it on again would.
  const inTest = { others: "test" };
  const off = { others: "off" };
  const shut = { others: "test", shut: "cannot" };
  for (const o of [{}, inTest, off, shut]) assert.deepEqual([keys(mail, o), says(fact(mail, "Network", o).v)], [FULL, "imap.example.com"]);
  assert.deepEqual([inTest, off, shut].map((o) => fact(mail, "Access", o).v), ["Cannot use it until approved", "Cannot use it", "Cannot use it yet"]);
  assert.equal(fact({ ...mail, network_hosts: [] }, "Network", inTest).v, W.NETWORK_NONE());
  // A hosted server is the hub's own call: none of the three is its to have.
  const hosted = { ...mail, mode: "remote_mcp", remote_mcp_url: "https://mcp.example.com" };
  assert.deepEqual([keys(hosted, inTest).filter((k) => FULL.slice(5, 9).includes(k)), fact(hosted, "Access", inTest).v, fact(hosted, "Access").v], [["Access"], "Cannot use it until approved", W.HOSTED_EVERYWHERE()]);
  // What each says, the same everywhere it is said.
  for (const o of [{}, inTest, off, shut]) {
    const helpers = fact(mail, "Helper programs", o).v;
    assert.equal(helpers.cls, "um-int-runs-w");
    assert.deepEqual(all(helpers, "code").map(text), ["printenv", "trivy"]);
    const ports = all(fact(mail, "Extra ports", o).v, "um-int-runs-port");
    assert.deepEqual(ports.map(says), LINES);
    assert.deepEqual(ports.map((p) => all(p, "code").map(text)), [["993"], ["587"], ["imap_port"], ["smtp_port"], ["alt_port"]]);
    assert.deepEqual(ports.map((p) => all(p, "um-int-runs-tag").map(text)), [["TLS"], ["SMTP STARTTLS"], ["TLS"], ["SMTP STARTTLS"], ["TLS"]]);
    assert.deepEqual(ports.map((p) => all(p, "um-int-runs-meta").map(text)), [[], [], ["default 993"], ["defaults 587, 2587"], ["from setup"]]);
  }

  // Either alone; none declared, or a hub that says neither: nothing said.
  assert.ok(keys({ ...base, exec_helpers: ["node"] }).includes("Helper programs") && !keys({ ...base, exec_helpers: ["node"] }).includes("Extra ports"));
  assert.ok(keys({ ...base, egress_ports: [own(993, "tls")] }).includes("Extra ports") && !keys({ ...base, egress_ports: [own(993, "tls")] }).includes("Helper programs"));
  assert.deepEqual(keys({ ...base, exec_helpers: [], egress_ports: [] }), keys(base));
  assert.ok(!keys(base).some((k) => k === "Helper programs" || k === "Extra ports"));

  // The manifest's own text is escaped wherever it is drawn, a word with none here as it is written.
  const odd = { ...base, exec_helpers: ["a\u202eb"], egress_ports: [field("p\u200bq", [993], "t\u202els"), field("x", [], "constructor")] };
  assert.equal(says(fact(odd, "Helper programs").v), "a\\u{202e}b");
  assert.deepEqual(all(fact(odd, "Extra ports").v, "um-int-runs-port").map(says), ["p\\u{200b}q default 993 t\\u{202e}ls", "x from setup constructor"]);
  assert.deepEqual(W.portSays(own(465, "tls")), { port: "465", held: "TLS" });
  assert.deepEqual([[], [993], [993, 995]].map((d) => W.portSays(field("p", d, "tls")).from), ["from setup", "default 993", "defaults 993, 995"]);

  // The tag: a pill on the tone its surface takes, no line round it and no shadow.
  const css = source("design/integrations.css");
  const tag = css.match(/\n\.um-int-runs-tag \{([^}]*)\}/)[1];
  assert.ok(tag.includes("border-radius: var(--u-r-pill);") && tag.includes("background: var(--u-step);"));
  assert.doesNotMatch(tag, /\bborder:|shadow|outline/);
});

test("a plugin's helper programs and extra ports as the hub says them: left out when it does not, malformed ones dropped", async () => {
  const API = await load("settings/integrations/api", {
    "solid-js": "const createSignal = (v) => { let x = v; return [() => x, (n) => (x = n)]; }; const createEffect = () => {};",
    "@pill/sync": "const keptOffDevice = () => true;",
    ...FEATURES_STUB,
    "../../sync": "const read = async () => ({}); const send = () => ({ answer: Promise.resolve({ ok: true }) }); const link = () => 0; const hubTakesSignInCodes = () => true; const useHealth = () => () => null; const useRow = () => () => null; const useRows = () => () => []; const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });",
    "../areaPage": "const shared = (f) => f;",
  });
  const older = API.readRuns({ mode: "cli" });
  assert.ok(!("egress_ports" in older) && !("exec_helpers" in older), "a hub from before says neither");
  assert.deepEqual(API.readRuns({ exec_helpers: ["printenv", "", "trivy"] }).exec_helpers, ["printenv", "trivy"]);
  for (const odd of ["x", { 0: "x" }, null]) assert.ok(!("exec_helpers" in API.readRuns({ exec_helpers: odd })) && !("egress_ports" in API.readRuns({ egress_ports: odd })));
  const ports = (egress_ports) => API.readRuns({ egress_ports }).egress_ports;
  assert.deepEqual(ports([{ port: 993, security: "tls" }, { port_field: "smtp_port", default_ports: [587, 2587], security: "smtp_starttls" }, { port_field: "alt_port", security: "later" }]), [
    { port: 993, default_ports: [], security: "tls" },
    { port_field: "smtp_port", default_ports: [587, 2587], security: "smtp_starttls" },
    { port_field: "alt_port", default_ports: [], security: "later" },
  ]);
  // A port from 1 to 65535, whole, and a number.
  assert.deepEqual(ports([1, 65535].map((port) => ({ port, security: "tls" }))).map((p) => p.port), [1, 65535]);
  assert.deepEqual(ports([0, -1, 65536, 993.5, "993", null, NaN].map((port) => ({ port, security: "tls" }))), []);
  assert.deepEqual(ports([{ port_field: "p", default_ports: [0, 993, 65536, "587", 1.5], security: "tls" }])[0].default_ports, [993]);
  // Neither a port nor a field, or not how it is held: not said.
  assert.deepEqual(ports([{ security: "tls" }, { port_field: "", security: "tls" }, { port: 993 }, { port_field: "p", security: "" }, "x", null]), []);
  // Nor is a number, a flag, a list or an object in a word's place read as one.
  for (const odd of [1, true, ["tls"], { a: 1 }]) {
    assert.deepEqual(ports([{ port: 993, security: odd }, { port_field: "p", security: odd }, { port_field: odd, security: "tls" }]), []);
    assert.deepEqual(ports([{ port: 993, port_field: odd, security: "tls" }]), [{ port: 993, default_ports: [], security: "tls" }]);
  }
});

test("#25724: a plugin's own switch for other machines and sandboxes, as an integration's Runs on draws it", async () => {
  const runs = (mode, proxy_allowed) => ({ mode, command: "dia", args: [], env_overrides: {}, proxy_allowed, network_hosts: ["api.example.com"], triggers: [], setup: [], seed_files: [], extra_envs: [], secret_envs: [] });
  // Its technical details say the switch's word once it is usable; until then that approving lets them, where it can.
  assert.ok(plugin.includes("const othersAt = () => pluginOthersAt(p(), rows.loaded(), conn());"));
  // As the hub reads it: on by default, whatever the manifest; the owner's false on its connection is the only off.
  assert.equal(G.pluginProxyOn({ runs: runs("stdio_mcp", false) }, { proxy_allowed: true }), true);
  assert.equal(G.pluginProxyOn({ runs: runs("stdio_mcp", true) }, { proxy_allowed: false }), false);
  assert.equal(G.pluginProxyOn({ runs: runs("stdio_mcp", true) }, {}), true);
  assert.equal(G.pluginProxyOn({ runs: runs("cli", false) }, {}), true, "a manifest's no is not an off");
  assert.equal(G.pluginProxyOn({}, undefined), true);
  // Never on a hosted server; m2: never where the row says nothing of what it runs (another member's list carries no
  // `runs`, and a switch read without it would say off where the manifest opens it).
  assert.equal(G.pluginHosted({ runs: runs("remote_mcp", false) }), false);
  assert.equal(G.pluginHosted({ runs: runs("stdio_mcp", false) }), true);
  assert.equal(G.pluginHosted({ runs: runs("cli", false) }), true);
  assert.equal(G.pluginHosted({ type: "mcp" }), false);
  assert.equal(G.pluginHosted({ type: "cli" }), false);
  // The hub's rule (`integration.update` takes the owner's word; a tool's run from elsewhere is always held in its
  // machine's sandbox, an MCP server kept to its own machine runs unconfined): only a tool waits on the sandbox.
  assert.equal(M.pluginNeedsSandbox({ runs: runs("cli", false) }), true);
  assert.equal(M.pluginNeedsSandbox({}), true);
  assert.equal(M.pluginNeedsSandbox({ runs: runs("stdio_mcp", false) }), false);
  assert.match(plugin, /const gate = \(\) => othersGate\(hosts\(\), \(n\) => pluginLetsIn\(p\(\), n, machines\(\), machines\.loaded\(\), sandboxesIntegrations\)\);/);
  // Drawn once approved and connected, on a machine of the owner's; shut, it is off and cannot be turned on, and one
  // already on can still be turned off.
  assert.match(plugin, /<Show when=\{usable\(\) && pluginHosted\(p\(\)\)\}>\s*<LSection name="Runs on" id="plg-host">\s*<LRows label="Runs on">\s*<LSwitch name="Other machines and sandboxes" checked=\{proxyOn\(\)\} disabled=\{!gate\(\)\.open && !proxyOn\(\)\} onChange=\{flip\} \/>/);
  assert.equal(plugin.match(/name="Other machines and sandboxes"/g).length, 1);
  assert.match(plugin, /<p class=\{gate\(\)\.open \? "um-int-say" : "um-int-say um-int-cannot"\}>\{othersLine\(\)\}<\/p>/);
  assert.match(plugin, /why: gone \? \("gone" as const\) : hostBlocked\(nodeCapabilities\(id\), hostConnected\(m\)\)/);
  // On asks first; off holds at once, whatever the gate says.
  assert.match(plugin, /if \(on\) \{\s*setAskWhy\(""\);\s*setAsking\(true\);\s*return true;\s*\}/);
  // n1: the confirm keeps its own busy and refusal, never Approve's or Remove's.
  assert.ok(plugin.includes("const [askBusy, setAskBusy] = createSignal(false);"));
  assert.ok(plugin.includes("const [askWhy, setAskWhy] = createSignal(\"\");"));
  assert.ok(plugin.includes('if (!a.ok) return void setAskWhy(whySays(a.reason, "Not allowed"));'));
  // n2: its connection gone while it was open, Allow closes it rather than doing nothing.
  assert.ok(plugin.includes("if (!k) return void setAsking(false);"));
  // m3: the details say what holds now, never "Can use it" under a shut gate's caption.
  assert.ok(plugin.includes('const shut = () => (p().node ? pluginShut(p(), p().node!, machines(), machines.loaded()) : "unknown");'));
  assert.ok(plugin.includes("const a = await updateConnection({ connection: k.id, proxy_allowed: true });"));
  assert.ok(plugin.includes("wroteOf(await updateConnection({ connection: k.id, proxy_allowed: false }))"));
  assert.ok(plugin.includes('toast("Other machines can use it");'));
  assert.match(plugin, /<Confirm open=\{asking\(\)\} title=\{pluginOthersAsk\(p\(\)\.name, hereIn\(\), p\(\)\.runs\)\.title\}[^\n]*ok="Allow" busy=\{askBusy\(\)\} why=\{askWhy\(\)\} onOk=\{\(\) => void allow\(\)\}/);
  assert.deepEqual(G.pluginOthersAsk("Dia", "Mac mini"), {
    title: "Let other machines use it?",
    lead: "Agents on another machine or in a cloud sandbox can then use Dia through Pill, on Mac mini. They still need access to it.",
    ok: "Allow",
  });
});

// ------------------------------------------------------------------ what a routine and a plugin send (api.ts)

test("routine.create's shape: the trigger of one profile, RoutineGate { script, mode }, settings that end", async () => {
  const API = await load("settings/integrations/api", {
    "solid-js": "const createSignal = (v) => { let x = v; return [() => x, (n) => (x = n)]; }; const createEffect = () => {};",
    "@pill/sync": "const keptOffDevice = () => true;",
    ...FEATURES_STUB,
    "../../sync": "const read = async () => ({}); const send = (n, a) => ({ answer: Promise.resolve({ ok: false, reason: `unknown variant \\`${n}\\`, expected one of …` }) }); const link = () => 0; const hubTakesSignInCodes = () => true; const useHealth = () => () => null; const useRow = () => () => null; const useRows = () => () => []; const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });",
    "../shared": "const shared = (f) => f;",
  });
  const a = API.routineArgs({ integration: "github", profile: "ipr_1", trigger: "prs.opened", name: "PRs", project: "prj_a", text: "Look", script: "#!/usr/bin/env python3\nprint(1)", goesAhead: "exit_code" });
  assert.deepEqual(a, {
    scope: { kind: "project", project: "prj_a" },
    name: "PRs",
    when: { kind: "integration_trigger", integration_id: "github", profile_id: "ipr_1", trigger_id: "prs.opened" },
    does: { kind: "turn", text: "Look" },
    settings: { ends: { kind: "never" } },
    gate: { script: { kind: "inline", interpreter: "python3", content: "#!/usr/bin/env python3\nprint(1)" }, mode: "exit_code" },
  });
  const plain = API.routineArgs({ integration: "github", profile: API.NO_PROFILE, trigger: "prs.opened", name: "PRs", text: "Look", script: "echo hi" });
  assert.deepEqual(plain.scope, { kind: "workspace" });
  assert.equal(plain.when.profile_id, "default", "an integration with no profile");
  assert.deepEqual(plain.gate, { script: { kind: "inline", interpreter: "bash", content: "echo hi" } }, "output mode is the default and left out");
  assert.equal(API.routineArgs({ integration: "g", profile: "p", trigger: "t", name: "n", text: "x", script: "  " }).gate, undefined);
  assert.equal(API.interpreterOf("#!/bin/zsh\n"), "zsh");
  assert.match(source("settings/integrations/api.ts"), /export const triggerRuntime = \(\): boolean => hasFeature\("integration_trigger_routines"\);/, "offered on the hub's word");
  // A hub without the plugin commands refuses their names: that is PLUGINS_NOT_HERE, never the file's fault.
  const check = "integration.plugin_check";
  assert.equal(API.unknownCommand("unknown variant `integration.plugin_check`, expected one of `x`", check), true);
  assert.equal(API.unknownCommand("`integration.plugin_check`: unknown variant `integration.plugin_check`, expected one of `x`", check), true);
  assert.equal(API.unknownCommand("`integration.plugin_check`: unknown command", check), true);
  assert.equal(API.unknownCommand("No such file or directory", check), false);
  // serde's "unknown variant" of a value in the file is the file's fault (itm_01MB1CZJPS6NNGC792QQAQ36F2), whatever the
  // value says, and however the hub leads in to it.
  for (const why of [
    "the plugin's file does not read: integration manifest: unknown variant `It is a local tool`, expected one of `stateless_local_tool`, `reference_lookup`",
    "the plugin's file does not read: integration manifest: triggers_none_reason: unknown variant `integration.plugin_check`, expected one of `stateless_local_tool`",
    "the plugin's file does not read: integration manifest: triggers_none_reason: unknown variant `unknown command`, expected one of `stateless_local_tool`",
    "unknown variant `later`, expected one of `enabled`, `none`",
  ]) assert.equal(API.unknownCommand(why, check), false, why);
  assert.deepEqual(await API.pluginCheck("~/x/pill-plugin.json", "nod_a"), { ok: false, reason: API.PLUGINS_NOT_HERE });
});

test("a plugin file's bad value reaches the screen as the hub said it, from Check and from Add; never as a hub to update", async () => {
  const why = "the plugin's file does not read: integration manifest: triggers_none_reason: unknown variant `It is a local tool`, expected one of `stateless_local_tool`, `reference_lookup`";
  const API = await load("settings/integrations/api", {
    "solid-js": "const createSignal = (v) => { let x = v; return [() => x, (n) => (x = n)]; }; const createEffect = () => {};",
    "@pill/sync": "const keptOffDevice = () => true;",
    ...FEATURES_STUB,
    "../../sync": `const read = async () => ({}); const send = () => ({ answer: Promise.resolve({ ok: false, reason: ${JSON.stringify(why)} }) }); const link = () => 0; const hubTakesSignInCodes = () => true; const useHealth = () => () => null; const useRow = () => () => null; const useRows = () => () => []; const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });`,
    "../shared": "const shared = (f) => f;",
  });
  assert.deepEqual(await API.pluginCheck("~/x/pill-plugin.json", "nod_a"), { ok: false, reason: why });
  assert.deepEqual(await API.pluginAdd("~/x/pill-plugin.json", "nod_a"), { ok: false, reason: why });
});

test("a hub's own plugins: listed even when there are none, each with its kind and levels; a check says its kind as plugin_kind", async () => {
  const checked = { kind: "integration_plugin_checked", id: "com.example.askdesk", name: "Askdesk", plugin_kind: "mcp", category: "software_cloud", file: "/home/sam/a/pill-plugin.json" };
  const API = await load("settings/integrations/api", {
    "solid-js": "const createSignal = (v) => { let x = v; return [() => x, (n) => (x = n)]; }; const createEffect = () => {};",
    "@pill/sync": "const keptOffDevice = () => true;",
    ...FEATURES_STUB,
    "../../sync": `const read = async () => ({}); const send = (n, a) => ({ answer: Promise.resolve({ ok: true, output: ${JSON.stringify(checked)} }) }); const link = () => 0; const hubTakesSignInCodes = () => true; const useHealth = () => () => null; const useRow = () => () => null; const useRows = () => () => []; const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });`,
    "../shared": "const shared = (f) => f;",
  });
  // A machine's offline word, and a tool's; a hub from before says neither: its one word holds for both.
  const w0 = API.readCatalogAnswer({
    entries: [{ id: "pandoc", manifest_id: "dev.pill.pandoc", name: "Pandoc", runtime: { mode: "cli", offline: true } }, { id: "github", manifest_id: "dev.pill.github", name: "GitHub", runtime: { mode: "cli", offline: false } }],
    plugins: [{ id: "x.y", name: "Y", state: "ok", execution: { mode: "cli", offline: true } }],
    node_capabilities: { win: { sandboxes_integrations: false, sandboxes_offline_integrations: true }, old: { sandboxes_integrations: true }, none: {} },
  });
  assert.deepEqual(w0.manifests.map((m) => m.runtime.offline), [true, undefined]);
  assert.equal(w0.plugins[0].runs.offline, true);
  assert.deepEqual(["win", "old", "none"].map((n) => [w0.capabilities[n].sandboxes_integrations, w0.capabilities[n].sandboxes_offline_integrations]), [[false, true], [true, true], [false, false]]);
  // A hub with plugin commands always says `plugins`, so `[]` lists none rather than "not on this hub".
  const none = API.readCatalogAnswer({ entries: [], plugins: [], node_capabilities: {} });
  assert.deepEqual([none.plugins, none.listsPlugins], [[], true]);
  assert.equal(API.readCatalogAnswer({ entries: [], node_capabilities: {} }).listsPlugins, false);
  const listed = API.readCatalogAnswer({
    entries: [],
    plugins: [{ id: "com.example.askdesk", name: "Askdesk", line: "Answers", cat: "software_cloud", group: "code", type: "mcp", program: "askdesk-mcp", file: "/home/sam/a/pill-plugin.json", node: "nod_a", state: "ok", from: "file", written_by: "Scout", level: "admin", levels: ["admin", "bogus", "read_only"] }],
  }).plugins[0];
  assert.deepEqual(
    [listed.type, listed.state, listed.level, listed.levels, listed.written_by, listed.from],
    ["mcp", "ok", "admin", ["read_only", "admin"], "Scout", "file"],
    "levels kept in their order, only real ones",
  );
  assert.equal(API.readCatalogAnswer({ plugins: [{ id: "x.y", name: "Y", state: "test" }] }).plugins[0].levels, undefined);
  const broken = API.readCatalogAnswer({ plugins: [{ id: "x.y", name: "Y", state: "error", error: "its kept manifest does not match its hash" }] }).plugins[0];
  assert.deepEqual([broken.state, broken.error], ["error", "its kept manifest does not match its hash"]);
  assert.equal(API.readCatalogAnswer({ plugins: [{ id: "x.y", name: "Y", state: "sideways" }] }).plugins[0].state, "test", "anything else is in test");
  const caps = API.readCatalogAnswer({ entries: [], plugins: [], node_capabilities: { n1: { custom_plugins: true }, n2: {} } }).capabilities;
  assert.deepEqual([caps.n1.custom_plugins, caps.n2.custom_plugins], [true, false]);
  const a = await API.pluginCheck("~/a/pill-plugin.json", "nod_a");
  assert.equal(a.ok, true);
  assert.equal(a.output.plugin_kind, "mcp", "the answer's own kind is its tag");
  // N1: what it runs, read from the owner's row; nothing said, nothing read.
  const execution = { mode: "stdio_mcp", command: "askdesk-mcp", args: ["serve"], env_overrides: { DO_NOT_TRACK: 1 }, proxy_allowed: true, install: { strategy: "npm", version: "1.0.0", package: "askdesk-mcp", downloads: [{ platform: "x" }] }, triggers: [{ id: "a.b", kind: "poll", args: ["x"], every_secs: 60 }, { name: "no id" }], setup: [{ step: "test", mcp_tool: "ask" }, { args: ["no step"] }], seed_files: ["c/s.json"], extra_envs: ["A_DIR", ""], secret_envs: ["A_TOKEN", ""], sign_ins: [{ provider: "work", hosted: "yes", authorize_url: "https://{r.s}/a", token_url: "https://{r.s}/t", setup_values: [{ name: "r.s", chosen: true, values: ["x.example", ""] }, { name: "", values: ["y"] }, { name: "z", values: [] }], extra_params: { prompt: "consent" }, scopes: [{ level: "read_only", scopes: ["a.read", ""] }, { level: "standard", scopes: [] }], registration: "dcr", require_granted_scope: true }, { device_url: "https://x.example/d", token_url: "https://x.example/t", revoke_url: "https://x.example/r", client_id: "app" }, {}] };
  const own = API.readCatalogAnswer({ plugins: [{ id: "x.y", name: "Y", state: "test", manifest_sha256: "sha256:ab", execution }] }).plugins[0];
  assert.equal(own.manifest_sha256, "sha256:ab");
  assert.deepEqual(own.runs, {
    mode: "stdio_mcp",
    command: "askdesk-mcp",
    args: ["serve"],
    env_overrides: { DO_NOT_TRACK: "1" },
    proxy_allowed: true,
    local_host_only: false,
    network_hosts: [],
    install: { strategy: "npm", version: "1.0.0", package: "askdesk-mcp", downloads: [], constraints: [] },
    triggers: [{ id: "a.b", name: "a.b", kind: "poll", args: ["x"], every_secs: 60 }],
    setup: [{ step: "test", args: [], mcp_tool: "ask" }],
    seed_files: ["c/s.json"],
    extra_envs: ["A_DIR"],
    secret_envs: ["A_TOKEN"],
    sign_ins: [
      { provider: "work", hosted: false, authorize_url: "https://{r.s}/a", token_url: "https://{r.s}/t", setup_values: [{ name: "r.s", chosen: true, values: ["x.example"] }], extra_params: { prompt: "consent" }, scopes: [{ level: "read_only", scopes: ["a.read"] }, { level: "standard", scopes: [] }], registration: "dcr", require_granted_scope: true, token_audiences: [] },
      { hosted: false, device_url: "https://x.example/d", token_url: "https://x.example/t", revoke_url: "https://x.example/r", setup_values: [], extra_params: {}, scopes: [], client_id: "app", require_granted_scope: false, token_audiences: [] },
      { hosted: false, setup_values: [], extra_params: {}, scopes: [], require_granted_scope: false, token_audiences: [] },
    ],
  });
  assert.equal(API.readRuns({}).sign_ins, undefined, "a hub from before it says none");
  // What fills a hosted server's address in, and where else its sign-in may go: malformed ones dropped, none where none is said.
  const books = API.readRuns({ mode: "remote_mcp", remote_mcp_values: [{ name: "region.tld", chosen: true, values: ["com", "", "eu"] }, { name: "", values: ["x"] }, { name: "z", values: [] }, "odd"], remote_mcp_headers: { "x-region": "eu" }, sign_ins: [{ hosted: true, sign_in_hosts: ["login.example.net", ""] }, { hosted: true, sign_in_hosts: [] }] });
  assert.deepEqual(books.remote_mcp_values, [{ name: "region.tld", chosen: true, values: ["com", "eu"] }]);
  assert.deepEqual(books.sign_ins.map((s) => s.sign_in_hosts), [["login.example.net"], undefined]);
  assert.ok(!("remote_mcp_headers" in books) && !("remote_mcp_values" in API.readRuns({ mode: "remote_mcp", remote_mcp_values: [{ name: "z" }] })));
  // A way in's own variables, with their values; an empty one, or anything else said there, is none.
  assert.deepEqual(API.readRuns({ provider_env_overrides: { work: { ORG: "true", "": "x" }, home: {}, odd: "x" } }).provider_env_overrides, { work: { ORG: "true" } });
  assert.ok(!("provider_env_overrides" in API.readRuns({})));
  // The Python a uv install pins, and none said for one that pins none or from a hub before it.
  const uv = { strategy: "uv", package: "weatherdesk", version: "1.4.2" };
  assert.deepEqual(API.readRuns({ install: { ...uv, python: "3.13" } }).install, { ...uv, downloads: [], constraints: [], python: "3.13" });
  for (const odd of [{}, { python: "" }, { python: null }]) assert.deepEqual(API.readRuns({ install: { ...uv, ...odd } }).install, { ...uv, downloads: [], constraints: [] });
  const bare = API.readCatalogAnswer({ plugins: [{ id: "x.y", name: "Y", state: "ok" }] }).plugins[0];
  assert.deepEqual([bare.runs, bare.manifest_sha256], [undefined, undefined]);
  assert.equal(API.readRuns(null), undefined);
  assert.equal(API.readRuns([]), undefined);
  // On unless the hub says no outright (#26009), and kept to its machine only where it says so.
  assert.equal(API.readRuns({ proxy_allowed: "yes" }).proxy_allowed, true);
  assert.equal(API.readRuns({}).proxy_allowed, true);
  assert.equal(API.readRuns({ proxy_allowed: false }).proxy_allowed, false);
  // What of its machine's own it uses, and whether its sandbox holds it: each only where the hub says it outright.
  const uses = { macos_node_only: true, files: ["~/Notes"], os_permissions: ["calendars"], unconfined: true };
  const usesOf = ({ macos_node_only, files, os_permissions, unconfined }) => ({ macos_node_only, files, os_permissions, unconfined });
  assert.deepEqual(usesOf(API.readRuns({ ...uses, files: ["~/Notes", "", null] })), uses);
  for (const none of [{}, { macos_node_only: "yes", files: [""], os_permissions: "calendars", unconfined: 1 }]) for (const k of Object.keys(uses)) assert.ok(!(k in API.readRuns(none)), k);
  assert.deepEqual([API.readRuns({}).local_host_only, API.readRuns({ local_host_only: "yes" }).local_host_only, API.readRuns({ mode: "stdio_mcp", local_host_only: true }).local_host_only], [false, false, true]);
});

test("M1: Add is pinned to the hash its check answered", async () => {
  const sent = [];
  globalThis.__pinSent = sent;
  const API = await load("settings/integrations/api", {
    "solid-js": "const createSignal = (v) => { let x = v; return [() => x, (n) => (x = n)]; }; const createEffect = () => {};",
    "@pill/sync": "const keptOffDevice = () => true;",
    ...FEATURES_STUB,
    "../../sync": "const read = async () => ({}); const send = (n, a) => (globalThis.__pinSent.push([n, a]), { answer: Promise.resolve({ ok: true, output: { id: 'x.y' } }) }); const link = () => 0; const hubTakesSignInCodes = () => true; const useHealth = () => () => null; const useRow = () => () => null; const useRows = () => () => []; const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });",
    "../shared": "const shared = (f) => f;",
  });
  await API.pluginAdd("~/a/pill-plugin.json", "nod_a", "sha256:ab");
  await API.pluginAdd("~/a/pill-plugin.json", "nod_a");
  assert.deepEqual(sent.map(([, a]) => a), [
    { file: "~/a/pill-plugin.json", node: "nod_a", manifest_sha256: "sha256:ab" },
    { file: "~/a/pill-plugin.json", node: "nod_a" },
  ]);
});

test("r5 (Review 2 #22465): two machines not listed before the machines have come are 'its machine' once, the gone each counted", () => {
  const docker = byId("docker");
  const as = (why, ...names) => names.map((name) => ({ name, why }));
  assert.equal(D.othersCannot(docker, as("unknown", "its machine", "its machine"), []), "Pill has not heard yet whether its machine can hold calls from other machines.");
  assert.equal(D.othersCannot(docker, as("offline", "its machine", "its machine"), []), "Its machine is offline, so Pill cannot confirm whether it can hold calls from other machines yet.");
  const mixed = D.othersCannot(docker, [...as("unknown", "its machine", "its machine"), ...as("unknown", "Mac mini")], ["Mac mini"]);
  assert.equal(mixed, "Pill has not heard yet whether its machine and Mac mini can hold calls from other machines. Only threads on Mac mini can use it.");
  assert.doesNotMatch(mixed, /its machine and its machine/);
  // M5 (Review 1 #24427): two listed machines that share a name are two, never folded into one.
  assert.equal(D.othersCannot(docker, as("cannot", "MacBook Pro", "MacBook Pro"), ["MacBook Pro", "MacBook Pro"]), "MacBook Pro and MacBook Pro cannot hold calls from other machines in their own sandbox yet. Only threads on a profile's own machine can use it.");
  assert.equal(D.othersCannot(docker, as("gone", "a machine that is gone", "a machine that is gone", "a machine that is gone"), []), "3 machines that keep it are gone, so other machines cannot be let in.");
});

test("P2-2 (Review 1 #24427): Move is drawn off a machine that is gone whenever one machine still here can take it", () => {
  // The gone default is shown first as itself and cannot be chosen; any machine still listed can (the hub moves a
  // connection off a revoked machine: `integration.update` checks only the machine moved to).
  assert.match(detail, /const goneDefault = \(\) => !!props\.k\.default_node_id && machines\.loaded\(\) && !machines\(\)\.some\(\(m\) => m\.id === props\.k\.default_node_id\);/);
  assert.match(detail, /return goneDefault\(\) \? \[\{ value: props\.k\.default_node_id!, name: here\(\), disabled: true \}, \.\.\.live\] : live;/);
  // So one live machine and the gone one make two options: the choice is drawn, and "A machine that is gone" is its value.
  assert.match(detail, /when=\{!e\(\)\.local && !tied\(\) && options\(\)\.length > 1\}/);
  assert.match(detail, /<LChoice\s+name="Machine"\s+value=\{props\.k\.default_node_id \?\? ""\}\s+options=\{options\(\)\}/);
});

test("AWS: a profile from before its ways in reads as its access key; an IAM Identity Center one as itself", () => {
  const aws = byId("aws");
  assert.equal(aws.auth, "providers");
  assert.deepEqual(aws.setup.providers.map((w) => [w.id, w.flow]), [["sso", "device_code"], ["access_key", "api_key_guided"]]);
  assert.equal(aws.setup.legacy_provider, "access_key");
  assert.equal(P.wayOf(aws, { provider: undefined }).id, "access_key", "no provider kept: the legacy way");
  assert.equal(P.wayOf(aws, { provider: "sso" }).id, "sso");
  assert.deepEqual(P.wayOf(aws, { provider: "sso" }).fields.map((f) => f.name), ["sso_start_url", "sso_region", "sso_account_id", "sso_role_name", "region"]);
  // An integration with no legacy way still reads its own top-level way.
  const gitlab = byId("gitlab");
  assert.equal(P.wayOf(gitlab, { provider: undefined }), gitlab.setup);
  // A device-code way that asks for something (the portal, its region, the account and role) draws its fields, checks
  // them and saves them before its sign-in starts; they give way to the code once it is shown.
  const kinds = source("settings/integrations/SetupKinds.tsx");
  const at = kinds.indexOf("function DeviceKind");
  const device = kinds.slice(at, kinds.indexOf("\nfunction ", at + 10));
  assert.match(device, /const f = useInputs\(x, \{ onEnter: /);
  assert.match(device, /const open = \(\) => \{\n[^]*?if \(!f\.check\(\)\) return;\n[^]*?void x\.run\(\{\s*step: "login",\s*stream: true,\s*secrets: f\.secrets,\s*clear: f\.clear,\s*account: f\.account,/);
  assert.match(device, /<Show when=\{!ready\(\)\}>\{f\.el\(\)\}<\/Show>/);
});

test("Shopify's device-code sheet asks for what it needs before its sign-in (Review 2 P2-1)", () => {
  // A device-code way with an input: before the sheet drew it, a new profile reached its sign-in without its store.
  const e = byId("shopify");
  assert.equal(e.setup.flow, "device_code");
  assert.deepEqual((e.setup.fields ?? []).map((f) => f.name), ["store"]);
  assert.deepEqual((e.setup.secrets ?? []).map((d) => d.name), []);
  // The sheet draws a way's inputs, secrets included (one a device-code way asks for is handed over sealed, as any key's).
  const kinds = source("settings/integrations/SetupKinds.tsx");
  const at = kinds.indexOf("function DeviceKind");
  const device = kinds.slice(at, kinds.indexOf("\nfunction ", at + 10));
  assert.doesNotMatch(device, /useInputs\(x, \{[^}]*secrets: false/);
  assert.match(device, /secrets: f\.secrets,\s*clear: f\.clear/);
});

test("a vendor's hosted server: no Official Remote MCP chip in the head or What runs; where it runs is the fact, never who runs it", () => {
  assert.doesNotMatch(detail, /<TierChip|um-int-tierline/, "no tier chip, no line kept for one");
  const runs = detail.slice(detail.indexOf("function WhatRuns"), detail.indexOf("\nfunction ", detail.indexOf("function WhatRuns") + 10));
  assert.match(runs, /<LRow name="Server" end=\{<code title=\{server\(\)\.says\}>\{server\(\)\.says\}<\/code>\} \/>/, "an address in code");
  assert.doesNotMatch(detail, /Run by|vendorOf/, "never who runs it: Adobe runs Frame.io's");
  assert.match(runs, /<LRow name="Source" value="Pill cannot inspect it" \/>/);
  assert.equal(C.tierChip("remote"), "", "the catalog's word for it is none");
});
