// Every connected integration is reached from other machines and cloud sandboxes by default (#26009): a built-in tool,
// a machine's own (Docker, Dia), a vendor's hosted server, and a plugin of the member's own of every mode. The one off
// is the owner's switch (`connection.proxy_allowed = false`). No page: the pure parts are read from their sources (a
// `.tsx` module compiled with its JSX and its imports stood in for, the catalog given for real), and what the screens
// send and say is read from the source text.
//
// Pinned here: default on for each kind; the owner's off; Runs on's sentence for a machine's own entry; the confirm's
// words for a machine's own tool and MCP server; a gone machine shuts a plugin's MCP server too (m4); a hosted plugin's
// "Other machines" fact (r1) and a local one's (m1); an access request's switch that turns other machines on with the
// grant (`enable_proxy`); the setup sheet's switch on by default; the legacy connection page's Remote access row.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { FEATURES_STUB, load, loadMany } from "./ts.mjs";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), {}, AS_MARKUP);
/** Code alone: no comment says what the screen says. */
const code = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`])\/\/.*$/gm, "$1").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import is `stub` but those named in `real`. `read`: its text, in English unless said. */
async function loadTsx(rel, real = {}, read = source) {
  const js = ts.transpileModule(read(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__ipd_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-ipd-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const C = await load("settings/integrations/catalog");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const byId = (id) => CAT.find((e) => e.id === id);

const A = await loadTsx("settings/integrations/AccessSheet", { "./catalog": C, "../../ui": { str }, "../../shell/refusals": { plainWords: (r, f) => r || f } });
const D = await loadTsx("settings/integrations/Detail", { "./catalog": C, "../../ui": { str }, "./AccessSheet": A, "../../i18n/join": await load("i18n/join") });
const W = await loadTsx("settings/integrations/PluginRuns");
const G = await loadTsx("settings/integrations/PluginDetail", { "./catalog": C, "./AccessSheet": A, "./Detail": D, "./PluginRuns": W });
const M = await load("settings/integrations/pluginMachine", { "./api": "const hostBlocked = () => 'unknown', hostConnected = () => undefined, nodeCapabilities = () => undefined, sandboxesIntegrations = () => false;" });
const R = await loadTsx("settings/integrations/AccessRequestCard", { "./catalog": C, "./Detail": D, "../../shell/refusals": { plainWords: (r, f) => r || f } });

const detail = source("settings/integrations/Detail.tsx");
const plugin = source("settings/integrations/PluginDetail.tsx");
const studio = [{ id: "m", name: "Mac Studio", os: "macOS", connected: true, hub: false, sandboxes: true, screen: true }];
const runs = (mode, o = {}) => ({ mode, command: "dia-mcp", args: [], env_overrides: {}, proxy_allowed: true, local_host_only: false, network_hosts: ["api.example.com"], triggers: [], setup: [], seed_files: [], extra_envs: [], secret_envs: [], ...o });
const others = (r, at = "on") => W.detailGroups(r, { machine: "Mac mini", others: at }).find((g) => g.name === "Other machines").facts;

// ------------------------------------------------------------------ default on, for each kind

test("default on: a built-in tool, a machine's own tool and MCP server, and a plugin of each mode, until the owner says no", () => {
  for (const id of ["github", "ffmpeg", "openscad", "docker", "tailscale", "your-browser", "dia", "freecad"]) {
    const e = byId(id);
    assert.equal(e.proxyAllowed, true, `${id}: a manifest can no longer shut it`);
    assert.equal(e.proxyOptIn, true, `${id}: the owner's switch`);
    assert.equal(D.othersOn({ default_node_id: "m" }), true, `${id}: nothing said is on`);
    assert.match(D.othersSays(e, true, ["Mac Studio"]), /^Agents on other machines and in cloud sandboxes use it through Pill\./, id);
  }
  // A vendor's hosted server: the hub calls it for every machine, with no switch.
  const notion = byId("notion");
  assert.equal(notion.proxyOptIn, false);
  assert.match(detail, /<Show when=\{e\(\)\.tier !== "remote"\}>\s*<RunsOn /, "nor a Runs on");
  // A plugin of each mode, on its connection with nothing said.
  for (const mode of ["cli", "stdio_mcp", "remote_mcp"]) assert.equal(G.pluginProxyOn({ runs: runs(mode) }, {}), true, mode);
  // The switch reads the same word on both pages, and its label is one.
  assert.match(detail, /const on = \(\) => othersOn\(props\.k\);/);
  assert.match(detail, /<LSwitch name="Other machines and sandboxes" checked=\{on\(\)\}/);
  assert.match(plugin, /<LSwitch name="Other machines and sandboxes" checked=\{proxyOn\(\)\}/);
});

test("the owner's off: only `proxy_allowed: false` on the connection keeps it to its machine", () => {
  for (const id of ["github", "docker", "dia"]) assert.equal(D.othersSays(byId(id), D.othersOn({ default_node_id: "m", proxy_allowed: false }), ["Mac Studio"]), "Only threads on Mac Studio can use it.", id);
  assert.equal(D.othersOn({ proxy_allowed: false }), false);
  assert.equal(G.pluginProxyOn({ runs: runs("stdio_mcp", { local_host_only: true }) }, { proxy_allowed: false }), false);
  // Off holds at once, on both pages; on again asks first.
  assert.match(detail, /return wroteOf\(await updateConnection\(\{ connection: props\.k\.id, proxy_allowed: false \}\)\);/);
  assert.ok(plugin.includes("wroteOf(await updateConnection({ connection: k.id, proxy_allowed: false }))"));
});

test("Runs on says a machine's own entry (local_host_only) is reached from elsewhere when on", () => {
  for (const id of ["docker", "dia", "freecad", "tailscale"]) {
    assert.equal(byId(id).local, true, id);
    assert.equal(D.othersSays(byId(id), true, ["Mac Studio"]), "Agents on other machines and in cloud sandboxes use it through Pill. It always runs on Mac Studio.", id);
  }
  assert.doesNotMatch(detail, /if \(e\.local \|\| /, "no local_host_only short cut");
});

test("the confirm before other machines: a machine's own tool is held in its sandbox, its MCP server runs on it through Pill", () => {
  const cli = D.othersAsk(byId("docker"), 0).lead;
  assert.equal(cli, "Docker acts with this machine's own access. Agents that run on another machine or in a cloud sandbox can then use it here through Pill, held in its sandbox. They still need access to it.");
  const dia = byId("dia");
  const mcp = D.othersAsk(dia, 1).lead;
  assert.equal(mcp, `${dia.name} acts with this machine's own access. Agents that run on another machine or in a cloud sandbox can then use it on this machine through Pill. They still need access to a profile.`);
  assert.doesNotMatch(mcp, /held in its sandbox/);
  // A tool that is not a machine's own says only who can then reach it.
  assert.equal(D.othersAsk(byId("github"), 1).lead, "Agents that run on another machine or in a cloud sandbox can then use it through Pill. They still need access to a profile.");
  // One the hub runs outside the sandbox says what of it: a tool's triggers, never its calls (itm_01MB00TYSCGKXF821RDPYJYA4J).
  for (const id of ["imessage", "tailscale", "apple-calendar", "apple-reminders", "uber", "comfyui"]) {
    const e = byId(id);
    assert.equal(e.raw.runtime.unconfined, true, id);
    assert.match(D.othersAsk(e, 1).lead, / acts with this machine's own access\. .* can then use it here, sandboxed except for its triggers\. They still need access to a profile\.$/, id);
  }
  // Every other built-in tool with a trigger is held whole, and says nothing of triggers.
  for (const e of ["github", "docker"].map(byId)) assert.doesNotMatch(D.othersAsk(e, 1).lead, /trigger/, e.id);
  // Uber's one trigger is an agent's to subscribe to, listed nowhere: said all the same.
  assert.equal(byId("uber").triggers.length, 0);
  // The hub's word wins over the bundled one, for a tool with triggers alone.
  const uber = byId("uber");
  const as = (unconfined, triggers = uber.raw.triggers) => D.othersAsk({ ...uber, raw: { ...uber.raw, triggers, runtime: { ...uber.raw.runtime, unconfined } } }, 1).lead;
  for (const plain of [as(false), as(undefined), as(true, [])]) assert.equal(plain, D.othersAsk(byId("github"), 1).lead);
  // A plugin kept to its machine says the same, by its mode.
  assert.match(G.pluginOthersAsk("Dia Tools", "Mac mini", runs("stdio_mcp", { local_host_only: true })).lead, /^Dia Tools acts with the access Mac mini has\. .* can then use it on Mac mini through Pill\./);
  assert.match(G.pluginOthersAsk("Shipyard", "Mac mini", runs("cli", { local_host_only: true })).lead, /through Pill, held in its sandbox on Mac mini\./);
  const polls = [{ id: "a", name: "A", kind: "poll", args: [] }];
  for (const more of [{ local_host_only: true }, { macos_node_only: true }, { files: ["~/Notes"] }])
    assert.equal(G.pluginOthersAsk("Shipyard", "Mac mini", runs("cli", { ...more, unconfined: true, triggers: polls })).lead, "Shipyard acts with the access Mac mini has. Agents on another machine or in a cloud sandbox can then use it on Mac mini, sandboxed except for its triggers. They still need access to it.");
  assert.match(G.pluginOthersAsk("Dia Tools", "Mac mini", runs("stdio_mcp", { files: ["~/Notes"], unconfined: true })).lead, /can then use it on Mac mini through Pill\./);
  assert.equal(G.pluginOthersAsk("Shipyard", "Mac mini", runs("cli", { unconfined: true })).lead, G.pluginOthersAsk("Shipyard", "Mac mini", runs("cli")).lead, "no trigger, so every run from elsewhere is held");
  assert.equal(G.pluginOthersAsk("Shipyard", "Mac mini", runs("cli")).lead, "Agents on another machine or in a cloud sandbox can then use Shipyard through Pill, on Mac mini. They still need access to it.");
});

// ------------------------------------------------------------------ m4: a gone machine shuts it, MCP server or not

test("m4: a plugin whose machine is gone is shut, whatever its mode; an MCP server waits on no sandbox otherwise", () => {
  const listed = [{ id: "m" }];
  const yes = () => true;
  const no = () => false;
  for (const mode of ["stdio_mcp", "cli"]) {
    assert.equal(M.pluginLetsIn({ runs: runs(mode) }, "gone", listed, true, yes), false, `${mode}: gone once the machines have come`);
    assert.deepEqual(D.othersGate(["gone"], (n) => M.pluginLetsIn({ runs: runs(mode) }, n, listed, true, yes)), { open: false, cannot: ["gone"] }, mode);
  }
  assert.equal(M.pluginLetsIn({ runs: runs("stdio_mcp") }, "m", listed, true, no), true, "an MCP server on a machine still here needs no sandbox");
  assert.equal(M.pluginLetsIn({ runs: runs("cli") }, "m", listed, true, no), false, "a tool waits on its machine's sandbox");
  assert.equal(M.pluginLetsIn({ runs: runs("cli") }, "m", listed, true, yes), true);
  // Before the machines have come, an unlisted machine is not yet gone.
  assert.equal(M.pluginLetsIn({ runs: runs("stdio_mcp") }, "x", [], false, no), true);
  // The page reads the gate through it, and a shut gate's machine that is gone is said as gone.
  assert.match(plugin, /othersGate\(hosts\(\), \(n\) => pluginLetsIn\(p\(\), n, machines\(\), machines\.loaded\(\), sandboxesIntegrations\)\)/);
  assert.match(plugin, /const gone = !m && machines\.loaded\(\);/);
  assert.match(plugin, /why: gone \? \("gone" as const\) :/);
  assert.equal(D.othersCannot({ auth: "none" }, [{ name: "a machine that is gone", why: "gone" }], []), "A machine that keeps it is gone, so other machines cannot be let in.");
});

// ------------------------------------------------------------------ r1 and m1: what a plugin's Other machines fact says

test("r1: a hosted plugin's Other machines fact is the hub's call for every machine, never 'through' a machine", () => {
  const hosted = runs("remote_mcp", { remote_mcp_url: "https://mcp.example.com", network_hosts: ["api.example.com"] });
  for (const [at, v] of [["on", W.HOSTED_EVERYWHERE()], ["off", W.HOSTED_EVERYWHERE()], ["test", "Cannot use it until approved"]]) assert.deepEqual(others(hosted, at), [{ k: "Access", v }], "no hosts a call from another machine reaches");
  assert.equal(W.HOSTED_EVERYWHERE(), "Hosted server, all machines");
  assert.doesNotMatch(W.HOSTED_EVERYWHERE(), /through|\u00b7/);
});

test("m1: a plugin kept to its machine says so; a tool's and an MCP server's facts as the hub runs them", () => {
  const THROUGH = "Can use it through Mac mini";
  const access = (r, at = "on") => W.otherMachinesSays(at, "Mac mini", r);
  const says = (v, also) => ({ v, ...(also ? { also } : {}) });
  assert.deepEqual(access(runs("stdio_mcp", { local_host_only: true })), says(THROUGH, "Not sandboxed"));
  assert.deepEqual(access(runs("cli", { local_host_only: true })), says(THROUGH));
  assert.deepEqual(access(runs("stdio_mcp")), says(THROUGH));
  assert.deepEqual(access(runs("stdio_mcp", { local_host_only: true }), "off"), says("Cannot use it"));
  // By the hub's word, whatever takes it out of the sandbox.
  const polls = [{ id: "a", name: "A", kind: "poll", args: [] }];
  assert.deepEqual(access(runs("stdio_mcp", { unconfined: true })), says(THROUGH, "Not sandboxed"));
  assert.deepEqual(access(runs("cli", { unconfined: true, triggers: polls })), says(THROUGH, "Triggers not sandboxed"));
  assert.deepEqual(access(runs("cli", { unconfined: true })), says(THROUGH));
  assert.deepEqual(access(runs("cli", { unconfined: true, triggers: polls }), "test"), says("Cannot use it until approved"));
  // As a fact, each on a line of its own, in the details and in Approve's confirm alike; one line is words alone.
  assert.equal(others(runs("cli"))[0].v, THROUGH);
  const drawn = source("settings/integrations/PluginRuns.tsx");
  assert.ok(drawn.includes('v: <Lines lines={[v, ...(help ? [<span class="um-int-runs-why">{help}</span>] : []), also]} />'), "why between them, never after what is not sandboxed");
  assert.ok(drawn.includes('others.push(otherMachinesFact("Access", otherMachinesSays('));
  assert.ok(plugin.includes('[otherMachinesFact("Other machines", pluginHosted(p) ? otherMachinesSays("on", machine, p.runs, shut)'));
});

test("itm_01MB00TYSCGKXF821RDPYJYA4J: what a plugin uses of its machine's own is a group of its own, before Other machines", () => {
  const groups = (r) => W.detailGroups(r, { machine: "Mac mini", others: "test" });
  const uses = { macos_node_only: true, files: ["~/Library/Messages"], os_permissions: ["full_disk_access", "calendars"], unconfined: true };
  const names = groups(runs("cli", uses)).map((g) => g.name);
  assert.deepEqual(names, ["What it runs", "Machine access", "Other machines"]);
  const facts = groups(runs("cli", uses))[1].facts;
  assert.deepEqual(facts.map((f) => [f.k, f.help]), [["Needs", undefined], ["Files", "Outside its own folders."], ["Mac permissions", undefined]]);
  assert.equal(facts[0].v, "A Mac");
  assert.deepEqual(groups(runs("cli")).map((g) => g.name), ["What it runs", "Other machines"], "nothing used, no group");
  assert.ok(!groups(runs("remote_mcp", { ...uses, remote_mcp_url: "https://mcp.example.com" })).some((g) => g.name === "Machine access"), "a hosted server is on no machine");
  // Each named as macOS names it; one not known here as it is written.
  assert.deepEqual(["full_disk_access", "automation", "accessibility", "contacts", "calendars", "reminders"].map((id) => W.MAC_PERMISSION_WORDS[id]), ["Full Disk Access", "Automation", "Accessibility", "Contacts", "Calendars", "Reminders"]);
});

// ------------------------------------------------------------------ an access request turns other machines on with it

test("an access request from elsewhere, where its owner turned other machines off: a fact, a switch, and enable_proxy with the grant", async () => {
  assert.equal(R.onlyOnSays("Mac Studio"), "Off, Mac Studio only");
  assert.equal(R.onlyOnSays(""), "Off");
  assert.deepEqual(R.DECISIONS.map((d) => R.enablesProxy(d, true)), [true, true, false], "never with a Deny");
  assert.deepEqual(R.DECISIONS.map((d) => R.enablesProxy(d, false)), [false, false, false], "only when turned on");
  const card = code("settings/integrations/AccessRequestCard.tsx");
  // Off only by the owner's word, as the hub reads it.
  assert.ok(card.includes('if (!remote() || !k || k.proxy_allowed !== false) return "";'));
  // A fact, never a sentence; the switch, off until the owner turns it; the way to the integration's page kept.
  assert.ok(card.includes("<dt>Other machines</dt>"));
  assert.equal(card.match(/others=\{open\(\) \? q\.onlyOn\(\) : ""\}/g).length, 2, "the card and the page");
  assert.ok(card.includes('<Toggle class="um-int-only-on" label="Other machines and sandboxes" hint={enableHint(props.entry?.name ?? "it")} checked={props.on}'));
  assert.equal(card.match(/const \[proxy, setProxy\] = createSignal\(false, \{ ownedWrite: true \}\);/g).length, 2, "off until turned, on the card and the page");
  assert.equal(card.match(/!!q\.onlyOn\(\) && !q\.cannot\(\) && proxy\(\)/g).length, 2, "sent only where it is off, the thread runs elsewhere, and its machine can let it in");
  assert.ok(card.includes("await answerInTurn(r, d, enablesProxy(d, proxy()))") && card.includes("await resolveAccessRequest(r.id, d, { enable_proxy: enable })"), "the card");
  assert.ok(card.includes("const enable = enablesProxy(d, !!q.onlyOn() && !q.cannot() && proxy());") && card.includes("answerInTurn(r, d, enable, (had) => (was = had))"), "the page");
  assert.match(card, /Open \{e\(\)\.name\}/);
  assert.doesNotMatch(card, /runs only on|until “Other machines/, "no sentence for a status");
  // The one call: enable_proxy sent only when asked, and never with a Deny.
  const sent = [];
  globalThis.__ipdSent = sent;
  const API = await load("settings/integrations/api", {
    "solid-js": "const createSignal = (v) => { let x = v; return [() => x, (n) => (x = n)]; }; const createEffect = () => {};",
    "@pill/sync": "const keptOffDevice = () => true;",
    ...FEATURES_STUB,
    "../../sync": "const read = async () => ({}); const send = (n, a) => (globalThis.__ipdSent.push([n, a]), { answer: Promise.resolve({ ok: true, output: {} }) }); const link = () => 0; const hubTakesSignInCodes = () => true; const useHealth = () => () => null; const useRow = () => () => null; const useRows = () => () => []; const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });",
    "../shared": "const shared = (f) => f;",
  });
  await API.resolveAccessRequest("irq_1", "grant_to_project", { enable_proxy: true });
  await API.resolveAccessRequest("irq_2", "allow_once", { enable_proxy: true });
  await API.resolveAccessRequest("irq_3", "deny", { enable_proxy: true });
  await API.resolveAccessRequest("irq_4", "grant_to_project");
  await API.resolveAccessRequest("irq_5", "grant_to_project", { enable_proxy: false });
  assert.deepEqual(sent, [
    ["integration.resolve_access_request", { request: "irq_1", decision: "grant_to_project", enable_proxy: true }],
    ["integration.resolve_access_request", { request: "irq_2", decision: "allow_once", enable_proxy: true }],
    ["integration.resolve_access_request", { request: "irq_3", decision: "deny" }],
    ["integration.resolve_access_request", { request: "irq_4", decision: "grant_to_project" }],
    ["integration.resolve_access_request", { request: "irq_5", decision: "grant_to_project" }],
  ]);
});

test("P2-4: a request from elsewhere, independent of the owner's switch; the switch gated as the integration's page gates it", () => {
  // From elsewhere: a sandbox, or another machine than the one that keeps it; never where either is unknown.
  assert.equal(R.fromElsewhere({ node: "", sandbox: true }, "m"), true);
  assert.equal(R.fromElsewhere({ node: "laptop", sandbox: false }, "m"), true);
  assert.equal(R.fromElsewhere({ node: "m", sandbox: false }, "m"), false);
  assert.equal(R.fromElsewhere({ node: "", sandbox: false }, "m"), false);
  assert.equal(R.fromElsewhere({ node: "laptop", sandbox: false }, ""), false);
  const card = code("settings/integrations/AccessRequestCard.tsx");
  assert.ok(card.includes("return fromElsewhere(runsWhere(thread(), node()), profileMachine(k, profile()) ?? \"\");"));
  assert.ok(card.includes('const remoteCap = () => (remote() ? remoteCapSays(entry()) : "");'), "the cap for every request from elsewhere, on or off");
  assert.ok(card.includes("<Show when={props.cap}>"));
  assert.equal(card.match(/cap=\{q\.remoteCap\(\)\}/g).length, 2, "the card and the page");
  // The switch: gated by `entryLetsIn` through `othersGate`; where shut, `othersCannot`'s reason in its place.
  const studio = { id: "m", name: "Mac Studio", os: "macOS", connected: true, hub: false };
  const why = () => "cannot";
  assert.equal(R.enableCannot(byId("gitlab"), ["m"], [studio], true, () => true, why), "", "a tool on a machine that sandboxes: the switch");
  assert.equal(R.enableCannot(byId("gitlab"), ["m"], [studio], true, () => false, why), "Mac Studio cannot hold calls from other machines in its own sandbox yet. Only threads on Mac Studio can use it.");
  assert.equal(R.enableCannot(byId("gitlab"), ["m"], [studio], true, () => false, () => "offline"), "Mac Studio is offline, so Pill cannot confirm whether it can hold calls from other machines yet. Only threads on Mac Studio can use it.");
  assert.equal(R.enableCannot(byId("dia"), ["m"], [studio], true, () => false, why), "", "an MCP server waits on no sandbox");
  assert.equal(R.enableCannot(byId("dia"), ["gone"], [studio], true, () => true, why), "A machine that keeps it is gone, so other machines cannot be let in.", "gone, whatever its mode");
  assert.ok(card.includes("<Show when={!props.cannot} fallback={<p class=\"um-int-say um-int-cannot\">{props.cannot}</p>}>"));
  assert.equal(card.match(/cannot=\{q\.cannot\(\)\}/g).length, 2);
  // m5: the switch's hint says how far it reaches.
  assert.equal(R.enableHint("GitLab"), "Turns GitLab on for every thread with access, not only this one");
  assert.doesNotMatch(R.enableHint("GitLab"), /\u00b7/);
  // m4: a refusal in the hub's words, made plain; the fixed words only where it gave none.
  assert.ok(card.includes("if (!a.ok) return void setWhy(plainWords(a.reason, SEND_FAILED()) || SEND_FAILED());"));
  assert.ok(card.includes('const SEND_FAILED = () => "Pill couldn\'t send your answer. Try again.";'));
  assert.match(source("settings/integrations/AccessRequestCard.tsx"), /import \{ plainWords \} from "\.\.\/\.\.\/shell\/refusals";/);
});

test("a machine that cannot sandbox: triggers that run outside it still run for other machines, so it is never 'only threads on' it while the switch is on", () => {
  // As the hub runs them (hub/tests/integration_subscriptions.rs,
  // `a_machine_that_cannot_sandbox_refuses_a_call_from_elsewhere_and_still_runs_an_unconfined_trigger_for_it`).
  const no = "Mac Studio cannot hold calls from other machines in its own sandbox yet.";
  const only = "Only threads on Mac Studio can use it.";
  // Named: after "Mac Studio cannot…", "its triggers" would be the machine's.
  const still = (name) => `Threads elsewhere can use only ${name}'s triggers, which are not sandboxed.`;
  const at = (why, name = "Mac Studio") => ({ name, why });
  const said = (id, on, blocked = [at("cannot")], names = ["Mac Studio"]) => D.othersCannot(byId(id), blocked, names, on && D.triggersOutside(byId(id)) ? byId(id).name : "");

  // A built-in's page (Detail.tsx): the switch on, then off, which is what keeps it to its machine.
  for (const id of ["tailscale", "comfyui", "uber"]) {
    assert.equal(said(id, true), `${no} ${still(byId(id).name)}`, id);
    assert.equal(said(id, false), `${no} ${only}`, `${id}: turned off`);
  }
  // No trigger, or triggers held in the sandbox: as before, on or off.
  assert.ok(byId("github").raw.triggers.length && !byId("docker").raw.triggers?.length);
  for (const id of ["docker", "github"]) for (const on of [true, false]) assert.equal(said(id, on), `${no} ${only}`, `${id} ${on}`);
  assert.equal(D.triggersOutside(byId("dia")), false, "an MCP server waits on no sandbox");
  assert.equal(D.triggersOutside({}), false, "a hub that says nothing of it");
  // Said only of a machine that cannot: one that is offline, not heard from or gone keeps its own words.
  for (const why of ["offline", "unknown", "gone"]) assert.equal(said("tailscale", true, [at(why)]), said("tailscale", false, [at(why)]), why);
  // Several: next to the machine it is true of, and "only threads on" is said of none.
  assert.equal(said("tailscale", true, [at("offline", "Build box"), at("cannot")], ["Build box", "Mac Studio"]), `${no} ${still("Tailscale")} Build box is offline, so Pill cannot confirm whether it can hold calls from other machines yet.`);
  assert.match(detail, /othersCannot\(e\(\), blocked\(\), listed\(\), on\(\) && triggersOutside\(e\(\)\) \? e\(\)\.name : ""\)/);

  // A plugin's page (PluginDetail.tsx): the same words, by what its details say is not sandboxed.
  const polls = [{ id: "a", name: "A", kind: "poll", args: [] }];
  assert.equal(W.outsideSandbox(runs("cli", { unconfined: true, triggers: polls })), "triggers");
  for (const r of [runs("cli", { triggers: polls }), runs("cli", { unconfined: true }), runs("cli")]) assert.notEqual(W.outsideSandbox(r), "triggers");
  assert.match(plugin, /othersCannot\(PLUGIN_AUTH, blocked\(\), listed\(\), proxyOn\(\) && outsideSandbox\(p\(\)\.runs\) === "triggers" \? p\(\)\.name : ""\)/);

  // The sheet that connects it (SetupSheet.tsx) says the same of it before it is connected: a new connection is open to
  // other machines (`saveOthers` writes nothing unless flipped), so the hub runs its triggers for them from then on.
  const sheet = code("settings/integrations/SetupSheet.tsx");
  assert.ok(sheet.includes('const triggersOnly = () => proxyOn() && !letsIn() && hostShut() === "cannot" && triggersOutside(e);'));
  assert.ok(sheet.includes("{triggersOnly()\n                ? `${cap(shutName())} cannot hold calls from other machines in a sandbox of its own, so threads elsewhere can use only ${e.name}'s triggers, which are not sandboxed.`"), "in the switch's place");
  assert.ok(sheet.includes(`return triggersOnly() ? \`${still("${e.name}")}\` : "Only threads on that machine can use it.";`), "under Runs on, where the sheet offers no switch");
  assert.ok(sheet.includes("const shutSaid = () => offerProxy() && !gone() && !letsIn();") && sheet.includes("if (e.local && !proxyMeant() && !shutSaid())"), "who may use it is said once");

  // An access request (AccessRequestCard.tsx) says it only where the owner's switch is off, and then it is true.
  const host = [{ id: "m", name: "Mac Studio", os: "macOS", connected: true, hub: false }];
  assert.equal(R.enableCannot(byId("tailscale"), ["m"], host, true, () => false, () => "cannot"), `${no} ${only}`);
  const card = code("settings/integrations/AccessRequestCard.tsx");
  assert.ok(card.includes('if (!remote() || !k || k.proxy_allowed !== false) return "";'), "`onlyOn`: the switch is off");
  assert.ok(card.includes('if (!onlyOn() || !e || !k) return "";'), "`cannot`: said only then");
});

test("in Chinese, why a machine shuts others out and who may use it stand one straight after the other, with no space", async () => {
  const [Current, T, Join, Words, , Simplified, Traditional] = await loadMany(
    ["i18n/current", "i18n/t", "i18n/join", "settings/integrations/catalog", "i18n/catalogs/en/settingsInline", "i18n/catalogs/zh-CN/index", "i18n/catalogs/zh-TW/index"],
    { "./catalogs": "const wordsOf = (locale, namespace) => globalThis.__othersWords[locale]?.[namespace];" },
  );
  globalThis.__othersWords = { "zh-CN": Simplified.words, "zh-TW": Traditional.words };
  const Z = await loadTsx("settings/integrations/Detail", { "./catalog": Words, "../../ui": { str }, "../../i18n/t": T, "../../i18n/join": Join }, (rel) => readFileSync(resolve(SRC, rel), "utf8"));
  const cannot = [{ name: "Mac Studio", why: "cannot" }];
  const said = (locale) => {
    Current.localeReadBy(() => locale);
    const both = ["Tailscale", ""].map((triggersOf) => Z.othersCannot({ auth: "none" }, cannot, ["Mac Studio"], triggersOf));
    Current.localeReadBy(() => "en");
    return both;
  };
  assert.deepEqual(said("zh-CN"), ["Mac Studio 目前无法在自己的沙箱中处理来自其他机器的调用。别处的会话只能使用 Tailscale 的触发器，而触发器不在沙箱中运行。", "Mac Studio 目前无法在自己的沙箱中处理来自其他机器的调用。只有 Mac Studio 上的会话可以使用它。"]);
  assert.deepEqual(said("zh-TW"), ["Mac Studio 目前無法在自己的沙箱中處理來自其他機器的呼叫。別處的對話串只能使用 Tailscale 的觸發器，而觸發器不在沙箱中執行。", "Mac Studio 目前無法在自己的沙箱中處理來自其他機器的呼叫。只有 Mac Studio 上的對話串可以使用它。"]);
  assert.deepEqual(said("en"), ["Mac Studio cannot hold calls from other machines in its own sandbox yet. Threads elsewhere can use only Tailscale's triggers, which are not sandboxed.", "Mac Studio cannot hold calls from other machines in its own sandbox yet. Only threads on Mac Studio can use it."]);
});

test("Remote cap: the most a call from elsewhere gets, read from the manifest (GitLab: Read-only)", () => {
  assert.equal(byId("gitlab").raw.runtime.proxy_max_tier, "read_only", "the roster carries it");
  assert.equal(R.remoteCapSays(byId("gitlab")), "Read-only");
  for (const id of ["github", "docker", "dia"]) assert.equal(R.remoteCapSays(byId(id)), "", `${id}: no cap, no row`);
  assert.equal(R.remoteCapSays(undefined), "");
  // The hub's catalog entry says no cap: the roster's is kept.
  assert.match(readFileSync(resolve(SRC, "../tools/gen-integrations-roster.mjs"), "utf8"), /"proxy_opt_in", "proxy_max_tier"\]/);
  const card = code("settings/integrations/AccessRequestCard.tsx");
  assert.ok(card.includes("<dt>Remote cap</dt>"));
  assert.doesNotMatch(card, /props\.others && props\.cap/, "never only beside the owner's off (P2-4)");
});

// ------------------------------------------------------------------ the setup sheet, and a connection from before

test("the setup sheet's switch is on by default; turned off, the owner's word is written; left on, nothing", () => {
  const sheet = source("settings/integrations/SetupSheet.tsx");
  assert.match(sheet, /const proxyOn = \(\) => proxyPick\(\) \?\? conn\(\)\?\.proxy_allowed !== false;/);
  assert.match(sheet, /const offerProxy = \(\) => !!req\.remote && e\.tier !== "remote" && !again;/);
  // Turned off: proxy_allowed false; left on: nothing written (setupEnd.ts `saveOthers`, driven in integrations-proxy-default.test.mjs).
  assert.match(sheet, /const w = await saveOthers\(\{ connection: k, offered: offerProxy\(\), pick: proxyPick\(\), now: conn\(\)\?\.proxy_allowed !== false, update: updateConnection \}\);/);
  assert.match(sheet, /label="Other machines and sandboxes"/);
});

test("P2-5: an off that did not save keeps the sheet open, says why, and tries again; the gate is the integration page's", () => {
  const sheet = source("settings/integrations/SetupSheet.tsx");
  // Checked, never assumed: why in plain words, the stage failed, and the rest of the finish not run.
  assert.match(sheet, /if \(!w\.ok\) \{\s*setProxyRetry\(m\);\s*to\("failed", words\(w\.reason, "Other machines and sandboxes was not saved\. Try again\."\)\);\s*return;\s*\}/);
  // Wave 2C: the hub's sentence is said through `failureCopy` (its first plain line, `plainWords`'), else the fallback.
  assert.match(sheet, /const words = \(reason: string, fallback: string\) => keepRaw\(failureCopy\(reason, fallback, "hub"\)\);/);
  // The foot: Try again picks up from the write, the connection already made; the other half of a double press on it
  // is told by when it was made, and never presses the Cancel that takes its place.
  assert.match(sheet, /const retry = proxyRetry\(\);\s*if \(retry && stage\(\) === "failed"\) \{/);
  assert.match(sheet, /onClick=\{\(e\?: MouseEvent\) => \{\s*primaryAt = pressTime\(e\);\s*to\("working"\);\s*void finish\(retry\);\s*\}\}\s*>\s*Try again/);
  // `entryLetsIn` for every read of the gate: an MCP server is never held to a tool's sandbox, a gone machine never lets in.
  assert.match(sheet, /const letsIn = \(\) => entryLetsIn\(e, host\(\), props\.machines\(\), !!props\.machines\.loaded\?\.\(\), sandboxesIntegrations\);/);
  assert.match(sheet, /const proxyMeant = \(\) => proxyOn\(\) && letsIn\(\);/);
  assert.match(sheet, /\(\) => offerProxy\(\) && letsIn\(\),/);
  assert.match(sheet, /<Show\s+when=\{letsIn\(\)\}\s+fallback=/);
  assert.doesNotMatch(sheet, /sandboxesIntegrations\(host\(\)\)/, "never the raw sandbox word alone");
  // The rule itself.
  assert.equal(D.entryLetsIn(byId("dia"), "m", studio, true, () => false), true);
  assert.equal(D.entryLetsIn(byId("docker"), "m", studio, true, () => false), false);
  assert.equal(D.entryLetsIn(byId("dia"), "gone", studio, true, () => true), false);
});

test("a connection from before integrations: Remote access, host machine only, a row of facts for a tool alone (m7)", () => {
  const page = source("settings/Integrations.tsx");
  const at = page.indexOf("function ConnectionPage(");
  const body = page.slice(at, page.indexOf("\n}\n", at));
  assert.match(body, /<Show when=\{b\(\)\.type === "cli"\}>\s*<LRow name="Remote access" line="Reconnect under Integrations" value="Host machine only" class="us-row-lvl" \/>\s*<\/Show>/);
  assert.doesNotMatch(body, /Migrate to Integration/);
  // Its value on its name's line, the note under the name (integrations-ui's facts on the ledger's edges).
  assert.match(source("design/settings2.css"), /\.us-row-lvl > \.us-row \{\s*align-items: first baseline;\s*\}/);
  // Under the Integration facts, after Runs on.
  assert.ok(body.indexOf('name="Remote access"') > body.indexOf('<LRow name="Runs on"'));
  assert.ok(body.indexOf('name="Remote access"') < body.indexOf("<UseWhenSection"));
  assert.doesNotMatch(body, /\u00b7/, "no mid-dot (the copy floor)");
});

// ------------------------------------------------------------------ P2-B: an off that did not save is not finished

/**
 * A setup sheet's end as SetupSheet.tsx wires it (setupEnd.ts): `onDone` hands on what it made; `callOff` takes back
 * the profile and the connection it made (`rollBack`, its connection's only profile). The hub's calls are fakes that
 * record what was sent; `update` answers as the hub would, refused or done.
 */
async function sheetWith(E, answers) {
  const sent = [];
  const made = { profile: "ipr_new", connection: "icn_new" };
  let gen = 0;
  const ends = E.sheetEnd({
    onDone: (m) => sent.push(["onDone", m.connection, m.profile]),
    callOff: () =>
      void E.rollBack({
        profile: made.profile,
        connection: made.connection,
        others: () => false,
        removeProfile: async (p) => sent.push(["removeProfile", p]),
        disconnect: async (k) => sent.push(["disconnect", k]),
      }),
  });
  const finish = async () => {
    const my = gen;
    const w = await E.saveOthers({
      connection: made.connection,
      offered: true,
      pick: false,
      now: true,
      update: async (a) => (sent.push(["update", a.connection, a.proxy_allowed]), answers.shift() ?? { ok: true }),
    });
    if (w.ok && !ends.closed && my === gen) ends.finishing();
    return w;
  };
  /** "Stop waiting": the sheet stays open on an earlier stage (`to("idle")`). */
  const stop = () => (gen++, ends.reopen());
  return { ends, sent, finish, stop, made };
}
const settle = () => new Promise((r) => setTimeout(r, 0));

test("P2-B: an Off that did not save, then Cancel: the rows it made are taken back, nothing handed on", async () => {
  const E = await load("settings/integrations/setupEnd");
  const { ends, sent, finish, made } = await sheetWith(E, [{ ok: false, reason: "the hub is restarting" }]);
  assert.deepEqual(await finish(), { ok: false, reason: "the hub is restarting" });
  assert.equal(ends.finished, false, "not finished while the owner's off is not saved");
  assert.equal(ends.close({ ...made }), true, "Cancel closes it");
  await settle();
  assert.deepEqual(sent, [["update", "icn_new", false], ["removeProfile", "ipr_new"], ["disconnect", "icn_new"]]);
  assert.ok(!sent.some(([k]) => k === "onDone"), "never handed on as if saved");
  assert.equal(ends.closed, true);
  assert.equal(ends.close({ ...made }), false, "closed once");
});

test("P2-B: an Off that did not save, then the screen goes away: the same rollback as Cancel", async () => {
  const E = await load("settings/integrations/setupEnd");
  const { ends, sent, finish, made } = await sheetWith(E, [{ ok: false, reason: "" }]);
  await finish();
  assert.equal(ends.cleanup({ ...made }), true, "taken down while open");
  await settle();
  assert.deepEqual(sent.slice(1), [["removeProfile", "ipr_new"], ["disconnect", "icn_new"]]);
  assert.ok(!sent.some(([k]) => k === "onDone"));
  assert.equal(ends.cleanup({ ...made }), false, "nothing more on a second cleanup");
});

for (const [way, end] of [["Cancel", "close"], ["the screen going away", "cleanup"]]) {
  for (const [answer, said] of [["refused", { ok: false, reason: "the hub is restarting" }], ["saved", { ok: true }]]) {
    test(`Review 2b: ${way} while the Off is on its way, then ${answer}: taken back, nothing handed on`, async () => {
      const E = await load("settings/integrations/setupEnd");
      let reply;
      const { ends, sent, finish, made } = await sheetWith(E, [new Promise((r) => (reply = r))]);
      const finishing = finish();
      await settle();
      assert.deepEqual(sent, [["update", "icn_new", false]], "the write is on its way");
      assert.equal(ends.finished, false, "not finished before the hub answers");
      assert.equal(ends[end]({ ...made }), true);
      await settle();
      const back = [["update", "icn_new", false], ["removeProfile", "ipr_new"], ["disconnect", "icn_new"]];
      assert.deepEqual(sent, back, "taken back at once, not when the write answers");
      reply(said);
      assert.deepEqual(await finishing, said);
      await settle();
      assert.equal(ends.closed, true, "the sheet's `finish` stops here");
      assert.equal(ends.finished, false, "a late answer never finishes what was called off");
      assert.equal(ends[end]({ ...made }), false);
      assert.deepEqual(sent, back, "nothing more, and never handed on");
    });
  }
}

test("Review 2b: closed while the Off is on its way, the sheet writes and shows nothing more", () => {
  const sheet = source("settings/integrations/SetupSheet.tsx");
  const from = sheet.indexOf("const w = await saveOthers(");
  assert.ok(from > 0);
  const rest = sheet.slice(from).split("\n").slice(1).map((l) => l.trim()).filter((l) => l && !l.startsWith("//"));
  assert.equal(rest[0], "if (!live(my)) return;", "before Try again, the account's name and the project's access");
});

for (const [answer, said] of [["refused", { ok: false, reason: "the hub is restarting" }], ["saved", { ok: true }]]) {
  test(`#54904: Stop waiting while the Off is on its way, then ${answer}: that try finishes nothing, and Cancel still takes back`, async () => {
    const E = await load("settings/integrations/setupEnd");
    let reply;
    const { ends, sent, finish, stop, made } = await sheetWith(E, [new Promise((r) => (reply = r))]);
    const finishing = finish();
    await settle();
    stop();
    reply(said);
    assert.deepEqual(await finishing, said);
    assert.equal(ends.closed, false, "the sheet is still open");
    assert.equal(ends.finished, false, "a late answer never finishes a stopped try");
    ends.close({ ...made });
    await settle();
    assert.deepEqual(sent, [["update", "icn_new", false], ["removeProfile", "ipr_new"], ["disconnect", "icn_new"]], "called off, never handed on");
  });
}

test("#54904: a sheet that went back a stage after it finished is not finished: what it makes next is taken back; closed, it stays as it ended", async () => {
  const E = await load("settings/integrations/setupEnd");
  const { ends, sent, finish, stop } = await sheetWith(E, []);
  await finish();
  assert.equal(ends.finished, true);
  stop();
  assert.equal(ends.finished, false);
  ends.close(null);
  await settle();
  assert.deepEqual(sent.slice(1), [["removeProfile", "ipr_new"], ["disconnect", "icn_new"]]);
  const b = await sheetWith(E, []);
  await b.finish();
  b.ends.done();
  b.ends.reopen();
  assert.equal(b.ends.finished, true);
});

/**
 * SetupSheet.tsx's own `finish` and `live`, cut from its source and run with stand-ins for what they reach: `to` moves
 * the stage as the sheet's does, `update`, `label` and `access` are the hub's answers to the Off, to the account's name and to the access of
 * the thread's `project`, where it has one. `again`: the profile signed in again, of the entry `e`. `pick` is the sheet's
 * own `choosePick`, over Your Browser's choice (`picked`), Chrome to start with.
 */
async function realFinish({ update, label = async () => ({ ok: true }), access = async () => ({ ok: true }), project, again, e = { id: "gitlab", name: "GitLab" } }) {
  const E = await load("settings/integrations/setupEnd");
  const sheet = source("settings/integrations/SetupSheet.tsx");
  const from = sheet.indexOf("const finish = async (m: Made)");
  const end = "const live = (g: number) => !ends.closed && g === gen;";
  const until = sheet.indexOf(end);
  assert.ok(from > 0 && until > from, "finish, then live");
  const choose = sheet.slice(sheet.indexOf("const choosePick = ("));
  assert.ok(choose.startsWith("const choosePick = (id: string, tell = true) => {"), "choosePick");
  const picks = choose.slice(0, choose.indexOf("\n  };") + 5);
  const js = ts.transpileModule(`${sheet.slice(from, until + end.length)}\n${picks}`, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  const log = [];
  const ends = E.sheetEnd({ onDone: () => log.push("onDone"), callOff: () => log.push("callOff") });
  const deps = {
    ends,
    saveOthers: E.saveOthers,
    log,
    updateConnection: async (a) => (log.push(`update ${a.connection} ${a.proxy_allowed}`), update()),
    profileUpdate: async (a) => (log.push(`label ${a.account_label}`), label()),
    conn: () => undefined,
    ours: { connection: "icn_new", profile: "ipr_new" },
    offerProxy: () => true,
    proxyPick: () => false,
    words: (r, w) => r || w,
    again,
    raiseTarget: undefined,
    askedRaise: undefined,
    signsInToNone: () => false,
    labelStands: C.labelStands,
    req: { project },
    rows: { policies: () => [] },
    policyFor: () => undefined,
    profiles: () => [],
    level: () => "standard",
    defaultLevel: () => "standard",
    offeredLevels: () => ["read_only", "standard"],
    grantsOf: () => [],
    clampOffered: (_, l) => l,
    wholeStart: () => "standard",
    setAccess: async (a) => (log.push(`access ${a.place.project} ${a.profiles.map((p) => p.profile)}`), access()),
    e,
    hostName: () => "Studio",
    toast: () => log.push("toast"),
    done: () => log.push("done"),
    madeSays: (m) => ({ lead: "Connected as ", who: m.account }),
  };
  const body = `
    let gen = 0, at = "working", why = "", retry = null, made = null;
    const stage = () => at;
    const to = (s, w = "") => { gen++; if (s !== "done") ends.reopen(); if (s === "working" || s === "idle") retry = null; at = s; why = w; };
    const setProxyRetry = (m) => { retry = m; };
    const setMade = (m) => { made = m; };
    const say = (t) => log.push(t);
    let picked = "chrome";
    const uni = { choose: (id) => { picked = id; } };
    const [pickNow, host, browserChoicesHere] = [() => picked, () => "nod_a", () => [{ id: "chrome", name: "Chrome" }, { id: "edge", name: "Edge" }]];
    ${js}
    return { finish, to, pick: choosePick, picked: pickNow, at: () => ({ stage: at, retry, made }), why: () => why };`;
  return { ends, log, ...new Function(...Object.keys(deps), body)(...Object.values(deps)) };
}
const SIGNED_IN = { connection: "icn_new", profile: "ipr_new", account: "sam@northfield.example" };

test("#54904: the sheet's finish, let run: Connected as; refused: Try again, which then holds", async () => {
  const answers = [{ ok: false, reason: "busy" }, { ok: true }];
  const s = await realFinish({ update: async () => answers.shift() });
  await s.finish(SIGNED_IN);
  assert.deepEqual(s.at(), { stage: "failed", retry: SIGNED_IN, made: null });
  const { retry } = s.at();
  s.to("working");
  await s.finish(retry);
  assert.equal(s.at().stage, "done");
  assert.equal(s.at().retry, null);
  assert.equal(s.ends.finished, true);
  assert.equal(s.log.at(-1), "Connected as sam@northfield.example");
});

for (const [answer, said] of [["refused", { ok: false, reason: "busy" }], ["saved", { ok: true }]]) {
  test(`#54904: the sheet's finish, Stop waiting during the Off, then ${answer}: idle, with no Connected as and no Try again`, async () => {
    let reply;
    const s = await realFinish({ update: () => new Promise((r) => (reply = r)) });
    const finishing = s.finish(SIGNED_IN);
    await settle();
    s.to("idle");
    reply(said);
    await finishing;
    assert.deepEqual(s.at(), { stage: "idle", retry: null, made: null });
    assert.equal(s.ends.finished, false);
    assert.deepEqual(s.log, ["update icn_new false"], "nothing more written or said");
  });
}

test("#81406: an Off refused for Chrome, then Edge chosen: Chrome's Try again goes, so Continue is offered; Chrome pressed again keeps it", async () => {
  const s = await realFinish({ update: async () => ({ ok: false, reason: "busy" }) });
  await s.finish(SIGNED_IN);
  s.pick("chrome");
  assert.deepEqual(s.at(), { stage: "failed", retry: SIGNED_IN, made: null }, "the browser it is for, pressed again");
  s.pick("edge");
  assert.equal(s.picked(), "edge");
  assert.deepEqual(s.at(), { stage: "idle", retry: null, made: null });
  // Back on Chrome: Continue pairs it from where it stands (integrations-wave-b-setup.test.mjs), never an old Try again.
  s.pick("chrome");
  assert.equal(s.at().retry, null);
  // Edge's own Off refused: its own Try again.
  s.pick("edge");
  s.to("working");
  const edge = { ...SIGNED_IN, account: "Edge on Studio" };
  await s.finish(edge);
  assert.deepEqual(s.at(), { stage: "failed", retry: edge, made: null });
});

test("#88635: an Off refused for Chrome, then Edge chosen: the note that says Try again goes with it; a pairing under way is left alone", async () => {
  const s = await realFinish({ update: async () => ({ ok: false, reason: "busy" }) });
  await s.finish(SIGNED_IN);
  const note = s.why();
  assert.equal(note, "busy", "why it did not save");
  s.pick("chrome");
  assert.deepEqual([s.at().stage, s.why()], ["failed", note], "the browser it is for, pressed again");
  s.pick("edge");
  assert.deepEqual([s.at().stage, s.why()], ["idle", ""]);
  // A code that ran out is let go the same way.
  s.to("expired", "It ran out.");
  s.pick("chrome");
  assert.deepEqual([s.at().stage, s.why()], ["idle", ""]);
  // While pairing, the poll names the browser that answered: the try goes on.
  s.to("working");
  s.pick("edge");
  assert.deepEqual([s.at().stage, s.picked()], ["working", "edge"]);
});

test("Dia allowed again after its Mac was renamed: still titled Dia, never by the Mac's old name", async () => {
  // As Your Browser's sheet draws it: Dia by its browser's name.
  const e = { ...byId("dia"), name: "Dia" };
  const k = { default_node_id: "nod_mac" };
  const now = [{ id: "nod_mac", name: "Editing Mac" }];
  const again = async (row, account) => {
    const [as] = C.profilesNow(e, k, [row], now);
    const s = await realFinish({ update: async () => ({ ok: true }), again: as, e });
    await s.finish({ connection: "icn_dia", profile: row.id, account });
    const label = s.log.find((l) => l.startsWith("label "))?.slice(6);
    const kept = { ...row, ...(label ? { account_label: label } : {}) };
    return [label, C.shownProfileName("dia", C.profilesNow(byId("dia"), k, [kept], now)[0])];
  };
  const old = { id: "ipr_dia", name: "Studio server", node_id: "nod_mac" };
  assert.deepEqual(await again({ ...old, account_label: "Dia Browser on Studio server" }, "Dia on Editing Mac"), [undefined, "Dia"], "its older sheet's");
  assert.deepEqual(await again({ ...old, account_label: "Dia on Studio server" }, "Dia on Editing Mac"), [undefined, "Dia"]);
  assert.deepEqual(await again({ ...old, name: "Work", account_label: "Dia Browser on Studio server" }, "Dia on Editing Mac"), [undefined, "Work"], "a name the member gave");
  assert.deepEqual(await again({ ...old, name: "Work", account_label: "" }, "Dia on Editing Mac"), ["Dia on Editing Mac", "Work"], "one with no label is given it");
  // An account's own words are written whenever they differ.
  const gh = byId("github");
  assert.deepEqual([C.labelStands(gh, { name: "Work", account_label: "sam" }, "sam"), C.labelStands(gh, { name: "Work", account_label: "sam" }, "alex"), C.labelStands(gh, { name: "Work", account_label: "GitHub on Northfield" }, "GitHub on Southfield")], [true, false, false]);
});

test("#54904: Stop waiting while the account's name is written, after the Off held: no Connected as, and not finished", async () => {
  let named;
  const s = await realFinish({ update: async () => ({ ok: true }), label: () => new Promise((r) => (named = r)) });
  const finishing = s.finish(SIGNED_IN);
  await settle();
  assert.equal(s.ends.finished, false, "the Off held, but the name is still on its way");
  s.to("idle");
  named({ ok: true });
  await finishing;
  assert.deepEqual(s.at(), { stage: "idle", retry: null, made: null });
  assert.equal(s.ends.finished, false, "a next try's rows are taken back by Cancel");
  assert.deepEqual(s.log, ["update icn_new false", "label sam@northfield.example"]);
});

test("#61423: a thread's project is given the new profile last, and only then is the sheet finished", async () => {
  let given;
  const s = await realFinish({ update: async () => ({ ok: true }), project: "prj_1", access: () => new Promise((r) => (given = r)) });
  const finishing = s.finish(SIGNED_IN);
  await settle();
  const wrote = ["update icn_new false", "label sam@northfield.example", "access prj_1 ipr_new"];
  assert.deepEqual(s.log, wrote);
  assert.equal(s.ends.finished, false, "its last write is on its way");
  given({ ok: true });
  await finishing;
  assert.deepEqual([s.ends.finished, s.at().stage], [true, "done"]);
  s.ends.close(s.at().made);
  assert.deepEqual(s.log, [...wrote, "Connected as sam@northfield.example", "onDone"]);
});

for (const [way, end, says] of [["Cancel", (s) => s.ends.close(s.at().made), ["callOff"]], ["the screen going away", (s) => s.ends.cleanup(s.at().made), ["callOff"]], ["Stop waiting", (s) => s.to("idle"), []]]) {
  test(`#61423: ${way} while the account's name is saved: the project is not given the profile, and nothing is kept unsaid`, async () => {
    let named;
    const s = await realFinish({ update: async () => ({ ok: true }), project: "prj_1", label: () => new Promise((r) => (named = r)) });
    const finishing = s.finish(SIGNED_IN);
    await settle();
    end(s);
    named({ ok: true });
    await finishing;
    assert.deepEqual(s.log, ["update icn_new false", "label sam@northfield.example", ...says]);
    assert.deepEqual([s.ends.finished, s.at().made], [false, null]);
  });
  test(`#61423: ${way} while the project's access is saved: called off, never handed on or said as connected`, async () => {
    let given;
    const s = await realFinish({ update: async () => ({ ok: true }), project: "prj_1", access: () => new Promise((r) => (given = r)) });
    const finishing = s.finish(SIGNED_IN);
    await settle();
    end(s);
    given({ ok: true });
    await finishing;
    assert.deepEqual(s.log, ["update icn_new false", "label sam@northfield.example", "access prj_1 ipr_new", ...says]);
    assert.deepEqual([s.ends.finished, s.at().made], [false, null]);
  });
}

test("#54904: every stage but the last reopens the sheet's end", () => {
  assert.match(source("settings/integrations/SetupSheet.tsx"), /const to = \(s: Stage, w = ""\) => \{\s*gen\+\+;\s*stop\(\);\s*if \(s !== "done"\) ends\.reopen\(\);/);
});

test("P2-B: Try again that holds finishes it: Cancel then hands on what it made and takes nothing back", async () => {
  const E = await load("settings/integrations/setupEnd");
  const { ends, sent, finish, made } = await sheetWith(E, [{ ok: false, reason: "busy" }, { ok: true }]);
  assert.equal((await finish()).ok, false);
  assert.equal((await finish()).ok, true, "Try again");
  assert.equal(ends.finished, true);
  ends.close({ ...made });
  await settle();
  assert.deepEqual(sent, [["update", "icn_new", false], ["update", "icn_new", false], ["onDone", "icn_new", "ipr_new"]]);
  // And an unmount of a finished sheet hands on, never takes back.
  const b = await sheetWith(E, []);
  await b.finish();
  b.ends.cleanup({ ...b.made });
  await settle();
  assert.deepEqual(b.sent, [["update", "icn_new", false], ["onDone", "icn_new", "ipr_new"]]);
});

test("P2-B: left on (or never offered), nothing is written", async () => {
  const E = await load("settings/integrations/setupEnd");
  const calls = [];
  const update = async (a) => (calls.push(a), { ok: true });
  for (const o of [{ pick: null }, { pick: true }, { pick: false, offered: false }, { pick: false, connection: undefined }]) {
    assert.deepEqual(await E.saveOthers({ connection: "icn_1", offered: true, now: true, update, ...o }), { ok: true }, JSON.stringify(o));
  }
  assert.deepEqual(calls, [], "no write");
  // An off kept from before, turned on here: written as on.
  assert.deepEqual(await E.saveOthers({ connection: "icn_1", offered: true, pick: true, now: false, update }), { ok: true });
  assert.deepEqual(calls, [{ connection: "icn_1", proxy_allowed: true }]);
  // A profile left on the connection keeps it: only the profile goes.
  const gone = [];
  await E.rollBack({ profile: "p1", connection: "k1", others: () => true, removeProfile: async (p) => gone.push(p), disconnect: async (k) => gone.push(k) });
  assert.deepEqual(gone, ["p1"]);
  // SetupSheet runs its end through these: finish, close, the cleanup and the take-back (`madeRows.ts`).
  const sheet = source("settings/integrations/SetupSheet.tsx");
  assert.match(sheet, /import \{ saveOthers, sheetEnd(?:, [A-Za-z]+)* \} from "\.\/setupEnd";/);
  assert.match(sheet, /const close = \(\) => \{\s*if \(!ends\.close\(made\(\)\)\) return;/);
  assert.match(sheet, /if \(ends\.cleanup\(made\(\)\)\) queueMicrotask/);
  assert.match(sheet, /const undo = \(\) => ours\.undo\(\);/);
  assert.doesNotMatch(sheet, /\bfinished = true\b|let finished\b|let closed\b/, "no second copy of the end's state");
});
