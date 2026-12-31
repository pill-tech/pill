// Wave AMN-3 (itm_01MA0AZD8MY2HKFNEXYYJHGFQP): Agent-Managed servers in the app, no page. D1: never a machine (the
// target count, a picker's stuck check, an integration's host machines, Places' machine pages). D2: a thread on one
// says so in a pill that is never a control, always drawn, its parts apart (no mid-dot). D3: Cloud sandboxes lists one
// row per integration with servers attached now and none while there are none, its page at `managed/<integration>`
// with every fact and Open thread, Pause or Resume and Disconnect (asked first). D4: a Cloud/VPS integration's profile
// offers "Agent-managed sandboxes" (Ask first, Auto-allow) and no other does. D5: the plugin brief tells a builder to
// fill `agent_hints.agent_managed_node`. Pure parts read from their sources; what screens say read from the source text.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { FEATURES_STUB, load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));

// The real `@pill/sync` targets (isMachine, allTargets, vmOf), in place of the package import the bundler resolves.
const targetsJs = ts
  .transpileModule(asEnglish(readFileSync(resolve(here, "../../sync/src/targets.ts"), "utf8")), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } })
  .outputText.replace(/^export /gm, "")
  .replace(/^import .*$/gm, "");
const X = await load("thread/execLocation", { "@pill/sync": targetsJs });
const A = await load("settings/agentManaged");

const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import stood in for but those named in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__amn_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-amn3-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const N1 = "nod_01JD0000000000000000000001";
const N2 = "nod_01JD0000000000000000000002";
const AM = "nod_01JD00000000000000000000AM";
const T1 = "thr_01JD0000000000000000000001";
const P1 = "prj_01JD0000000000000000000001";
const node = (id, name, more = {}) => ({ id, name, state: "running", revoked: false, ...more });
const managed = { integration_id: "dev.pill.hetzner-cloud", integration_name: "Hetzner Cloud", label: "web-prod-1", external_id: "4712", owner_project: P1, owner_thread: T1, transport: "ssh_tunnel", persistent: true, host_display: "203.0.113.7", created_at: 1 };
const amNode = node(AM, "web-prod-1", { agent_managed: managed });
const IDS = /\b(?:nod|thr|prj|sbx)_[0-9A-Z]{6,}|\bnode:/;
const RETIRED = /\bNodes?\b/;

// ------------------------------------------------------------------ D1

test("D1: an Agent-Managed server is never counted as a machine or a target", () => {
  const ws = { hub_state: "running", sandbox_providers: [] };
  assert.equal(X.countTargetsFromRows([node(N1, "Mac")], ws), 1);
  assert.equal(X.countTargetsFromRows([node(N1, "Mac"), amNode], ws), 1, "the server adds no choice");
  assert.equal(X.hasMultipleTargetsFromRows([node(N1, "Mac"), amNode], ws), false);
  assert.equal(X.hasMultipleTargetsFromRows([node(N1, "Mac"), node(N2, "Studio")], ws), true);
  // A picker's check before targets answer: a home that names the server is no machine the work misses.
  const picker = X.placeChoiceBeforeTargets({ nodes: [node(N1, "Mac"), amNode], workspace: ws, places: [], where: { project: P1 }, reached: () => false, home: `node:${AM}` });
  assert.equal(picker, false);
});

test("D1: the Assistant's targets, a routine's machines and Git's machines never offer one", async () => {
  const L = await load("assistant/logic");
  const groups = L.targetGroups([], [node(N1, "Mac"), amNode, node(N2, "Studio", { sandbox: "sbx_x" })]);
  const offered = groups.flatMap((g) => g.items.map((i) => i.value));
  assert.deepEqual(offered.sort(), [`node:${N1}`].sort(), "only the machine: no Agent-Managed server, no provider's sandbox");
  assert.match(source("runs/Runs.tsx"), /\.\.\.nodes\(\)\s*\.filter\(isMachine\)\s*\.map\(\(n\) => \(\{ value: `node:\$\{str\(n\.id\)\}`/);
  assert.equal((source("settings/Git.tsx").match(/const live = createMemo\(\(\) => nodes\(\)\.filter\(isMachine\)\);/g) ?? []).length, 2);
});

test("D1: integrations' host machines, Places' machine pages and the target picker's key leave it out", () => {
  const api = source("settings/integrations/api.ts");
  assert.match(api, /\.filter\(\(n\) => !n\.revoked && !n\.agent_managed\)\s*\.map\(\(n\) => machineOf/);
  const places = source("settings/Places.tsx");
  // Every node list a machine page is found in is filtered by `isMachine` (which leaves the server out).
  assert.match(places, /const nodes = createMemo\(\(\) => nodeRows\(\)\.filter\(isMachine\)\)/);
  assert.match(places, /nodes: \(\) => n\.rows\(\)\.filter\(isMachine\)/);
  const picker = source("settings/useTargets.ts");
  assert.match(picker, /!!n\.agent_managed/, "an attach or detach reads the targets again");
});

// ------------------------------------------------------------------ D2

test("D2: a thread on an Agent-Managed server says its integration, server and chip; always drawn", () => {
  const thread = { id: T1, project: P1, node: AM, state: "running" };
  const loc = X.resolveExecLocation({ thread, nodes: [node(N1, "Mac"), amNode], places: [], workspace: { hub_state: "running" } });
  assert.deepEqual(loc.agentManaged, { integrationName: "Hetzner Cloud", integrationId: "dev.pill.hetzner-cloud", label: "web-prod-1" });
  assert.equal(loc.icon, "i-cloud");
  assert.equal(loc.live, true);
  assert.equal(loc.label, "web-prod-1");
  assert.equal(X.showExecIndicator(loc, false), true, "drawn with one machine too");
  for (const w of [loc.label, loc.detail]) {
    assert.doesNotMatch(w, /·/);
    assert.doesNotMatch(w, IDS);
    assert.doesNotMatch(w, RETIRED);
  }
  // Named only by its own target (not placed yet): the same pill, not running.
  const waiting = X.resolveExecLocation({ thread: { id: T1, target: `node:${AM}`, state: "idle" }, nodes: [amNode], places: [] });
  assert.equal(waiting.agentManaged?.label, "web-prod-1");
  assert.equal(waiting.live, false);
  assert.match(waiting.detail, /^Runs on web-prod-1/);
  // A machine's thread is as before.
  const mac = X.resolveExecLocation({ thread: { id: T1, node: N1, state: "running" }, nodes: [node(N1, "Mac"), amNode], places: [] });
  assert.equal(mac.agentManaged, undefined);
  assert.equal(X.showExecIndicator(mac, false), false);
  assert.equal(X.sameLocation(loc, { ...loc }), true);
  assert.equal(X.sameLocation(loc, { ...loc, agentManaged: { ...loc.agentManaged, integrationName: "Vultr" } }), false);
  assert.equal(X.agentManagedNodeOf({ node: N1 }, [node(N1, "Mac"), amNode]), null);
  assert.equal(X.agentManagedNodeOf({ target: `node:${AM}` }, [amNode])?.id, AM);
});

test("D2: a server disconnected since (revoked) binds the thread no more: no pill, the place picker comes back", () => {
  const gone = { ...amNode, revoked: true };
  assert.equal(X.agentManagedNodeOf({ node: AM }, [gone]), null);
  assert.equal(X.agentManagedNodeOf({ target: `node:${AM}` }, [gone]), null);
  const loc = X.resolveExecLocation({ thread: { id: T1, target: `node:${AM}`, state: "idle" }, nodes: [gone], places: [] });
  assert.equal(loc.agentManaged, undefined, "said as the machine it named, no Agent Managed pill");
  assert.equal(X.showExecIndicator(loc, false), false);
});

test("D2: the pill is never a control, and the picker gives way to it", () => {
  const badge = source("thread/ExecBadge.tsx");
  /**
   * A component's own declaration, found by name in the file parsed as TSX and printed back without its comments (a
   * JSDoc or a note in it that names a control or a mid-dot is not one). Parsed, never cut by text: a `//` or `/*` in
   * a string or in JSX text is that text, kept whole. Other badges in the file (TargetBadge's `<Machine> · Isolated
   * VM`) are not these.
   */
  const bodyOf = (name, code = badge) => {
    const sf = ts.createSourceFile(`${name}.tsx`, code, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    const fn = sf.statements.find((s) => ts.isFunctionDeclaration(s) && s.name?.text === name);
    assert.ok(fn?.body, `${name} found`);
    const body = ts.createPrinter({ removeComments: true }).printNode(ts.EmitHint.Unspecified, fn, sf);
    assert.ok(body.includes(`function ${name}(`), `${name} body found`);
    return body;
  };
  // The stripping itself: comments gone, strings and JSX text kept whole however they read.
  const probe = bodyOf("Probe", 'export function Probe() {\n  // a line note <button\n  /* a block note onClick */\n  return <span title="a // b" data-u="http://x/*y*/">text // still {/* a jsx note tabIndex */} more</span>;\n}\n');
  assert.doesNotMatch(probe, /line note|block note|jsx note/, `comments left out: ${probe}`);
  assert.match(probe, /title="a \/\/ b"/, `a string kept whole: ${probe}`);
  assert.match(probe, /data-u="http:\/\/x\/\*y\*\/"/, `a string kept whole: ${probe}`);
  assert.match(probe, /text \/\/ still/, `JSX text kept whole: ${probe}`);
  assert.match(probe, /more<\/span>/, `the rest of the line kept: ${probe}`);
  const pillBody = bodyOf("AgentManagedPill");
  const execBadgeBody = bodyOf("ExecBadge");
  // ExecBadge draws an Agent-Managed place as the pill itself, never its own markup for it.
  assert.match(execBadgeBody, /when=\{props\.loc\.agentManaged\}/);
  assert.match(execBadgeBody, /<AgentManagedPill\b[^>]*\bat=\{am\(\)\}/, "ExecBadge's agentManaged branch renders <AgentManagedPill");
  assert.match(pillBody, /role="img"/);
  assert.match(pillBody, />\s*Agent Managed\s*</);
  // Never a control, however spelled: a button or link, a press or key handler, a tab stop, a button role, a chevron.
  const control = /<button|<a[\s>]|onClick|on:click|onPointerDown|onKeyDown|tabIndex|role\s*=\s*["']button["']|i-down/i;
  // Separate spans, never a mid-dot joined line: the character, its entities, or its escapes.
  const midDot = /·|&middot;|&#183;|&#x0*b7;|\\u00b7|\\u\{0*b7\}|\\xb7/i;
  for (const [name, body] of [["AgentManagedPill", pillBody], ["ExecBadge", execBadgeBody]]) {
    assert.doesNotMatch(body, control, `${name} is never a control`);
    assert.doesNotMatch(body, midDot, `${name}: separate spans, never a mid-dot joined line`);
  }
  // The checks themselves catch each spelling.
  for (const c of ["<button", "<A href", "<a>", "onclick={f}", "on:click={f}", "onPointerDown={f}", "onkeydown={f}", "tabindex={0}", 'role = "button"', "role='BUTTON'", '<Ic i="i-down" />']) assert.match(c, control, c);
  for (const d of ["a · b", "a &middot; b", "a &#183; b", "a &#xB7; b", "a &#x00b7; b", "\"\\u00B7\"", "\"\\u{b7}\"", "\"\\u{00B7}\"", "\"\\xB7\""]) assert.match(d, midDot, d);
  assert.doesNotMatch('<span role="img">', control);
  // A mid-dot or a control after a `//` in JSX text is still seen (it is text, never a comment).
  assert.match(bodyOf("Late", 'export function Late() {\n  return <i title="x // y">a // b · c <button /></i>;\n}\n'), midDot);
  assert.match(bodyOf("Late", 'export function Late() {\n  return <i title="x // y">a // b · c <button /></i>;\n}\n'), control);
  const picker = source("thread/Picker.tsx");
  assert.match(picker, /agentManagedNodeOf\(t, env!\.nodes\(\)\)/);
  assert.match(picker, /!managed\(\) && showPlaceChoice\(\)/, "no place chip or popover for it");
  assert.match(picker, /<AgentManagedPill at=\{l\(\)\.agentManaged!\} detail=\{l\(\)\.detail\} chip \/>/);
});

// ------------------------------------------------------------------ D3

const listAnswer = {
  machines: [],
  agent_managed_sandboxes: [
    {
      integration_id: "hetzner-cloud",
      integration_name: "Hetzner Cloud",
      active_count: 2,
      nodes: [
        { id: AM, label: "web-prod-1", name: "web-prod-1", external_id: "4712", host_display: "203.0.113.7", os: "Ubuntu 24.04", capacity: { total_cpus: 4, total_ram_mb: 8192 }, owner_project: P1, owner_thread: T1, transport: "ssh_tunnel", persistent: true, state: "running", up: true, last_seen: 5, running_threads: 2, created_at: 1 },
        { id: N2, label: "ci-runner", external_id: "4713", transport: "outbound_join", persistent: false, state: "paused", up: true, running_threads: 0, created_at: 2 },
      ],
    },
    { integration_id: "vultr", integration_name: "Vultr", active_count: 0, nodes: [] },
    { integration_name: "No id", nodes: [{ id: "x" }] },
  ],
};

test("D3: groups read from places.list, one per integration with a server, none while there are none", () => {
  const g = A.managedGroupsOf(listAnswer);
  assert.deepEqual(g.map((x) => [x.integrationId, x.active]), [["hetzner-cloud", 2]]);
  const [a, b] = g[0].servers;
  assert.equal(a.cpus, 4);
  assert.equal(a.sessions, 2);
  assert.equal(b.transport, "outbound_join");
  assert.deepEqual(A.managedGroupsOf({}), [], "a hub from before says none");
  assert.deepEqual(A.managedGroupsOf(null), []);
  assert.deepEqual(A.managedGroupsOf({ agent_managed_sandboxes: [] }), []);
  // The hub groups by id and name: a renamed integration's servers come in two groups, drawn as one (no server twice).
  const twice = A.managedGroupsOf({ agent_managed_sandboxes: [listAnswer.agent_managed_sandboxes[0], { integration_id: "hetzner-cloud", integration_name: "Hetzner", nodes: [{ id: "nod_01JD000000000000000000000Z", label: "db-1" }, listAnswer.agent_managed_sandboxes[0].nodes[0]] }] });
  assert.deepEqual(twice.map((x) => [x.integrationId, x.integrationName, x.active]), [["hetzner-cloud", "Hetzner Cloud", 3]]);
  assert.equal(A.catalogSlug("dev.pill.hetzner-cloud"), "hetzner-cloud");
  assert.deepEqual([1, 2].map(A.serversWords), ["1 server", "2 servers"]);
});

test("D3: a server's facts are words and tokens, never an id, a mid-dot or prose", () => {
  const [a, b] = A.managedGroupsOf(listAnswer)[0].servers;
  assert.equal(A.serverStateWord(a), "Running");
  assert.equal(A.serverStateWord(b), "Paused");
  assert.equal(A.serverStateWord({ ...a, up: false }), "Offline");
  // Its row in Health says why it is away, and that it is back before the list is read again.
  const away = { kind: "node", id: a.id, up: false };
  assert.equal(A.serverStateWord({ ...a, up: false }, { ...away, updating: true }), "Updating");
  assert.equal(A.serverStateWord({ ...a, up: false }, { ...away, reconnecting: true }), "Reconnecting");
  assert.equal(A.serverStateWord({ ...a, up: false }, away), "Offline");
  assert.equal(A.serverStateWord({ ...a, up: false }, { ...away, up: true }), "Running");
  assert.equal(A.serverStateWord(b, { ...away, up: true }), "Paused");
  // The one "up" its word, Last seen and Terminal all go by: Health's over the list's, which is a few seconds old.
  assert.deepEqual([A.serverUp({ up: true }), A.serverUp({ up: false }), A.serverUp({ up: true }, away), A.serverUp({ up: false }, { ...away, up: true })], [true, false, false, true]);
  const page = source("settings/AgentManagedSandboxes.tsx");
  assert.match(page, /<Show when=\{!online\(\) && s\(\)\.lastSeen\}>/);
  assert.match(page, /<Show when=\{online\(\) && terminalOffered\(\)\}>/);
  assert.doesNotMatch(page, /\bs\(\)\.up\b/);
  assert.equal(A.lifecycleWord(a), "Persistent");
  assert.equal(A.lifecycleWord(b), "Ephemeral");
  assert.equal(A.TRANSPORT_WORDS[a.transport], "SSH tunnel");
  assert.equal(A.TRANSPORT_WORDS[b.transport], "Outbound join");
  assert.deepEqual(A.capacityParts(a), ["4 vCPU", "8 GB"]);
  assert.deepEqual(A.capacityParts(b), []);
  assert.deepEqual(A.pauseAction(a), { word: "Pause", command: "node.pause" });
  assert.deepEqual(A.pauseAction(b), { word: "Resume", command: "node.resume" });
  assert.deepEqual(A.pauseAction({ state: "off" }), { word: "Resume", command: "node.resume" }, "any server not running resumes");
  const says = A.disconnectSays(a, "Hetzner Cloud");
  assert.equal(says.title, "Disconnect web-prod-1?");
  assert.match(says.lead, /keeps running and may still be billed until you delete it in Hetzner Cloud/, "hedged as the hub says it: a self-hosted one may not bill");
  assert.equal(says.ok, "Disconnect");
  // What the hub's reminder says (`node.detach_agent_managed`), short enough to read whole in a toast.
  const t = A.disconnectedToast(a, "Hetzner Cloud");
  assert.equal(t, "web-prod-1 disconnected. It may still be billed until you delete it in Hetzner Cloud.");
  assert.doesNotMatch(t, IDS);
  assert.ok(t.length <= 96, "read whole in a toast");
  assert.equal(A.disconnectedToast({ label: AM }, "Hetzner Cloud"), "The server disconnected. It may still be billed until you delete it in Hetzner Cloud.", "never a raw id");
  for (const w of [says.title, says.lead, t]) {
    assert.doesNotMatch(w, /·/);
    assert.doesNotMatch(w, RETIRED);
  }
});

test("D3: a managed page's address, title and wide measure, as the shell reads them", async () => {
  const str = (v) => (typeof v === "string" ? v : "");
  const sb = await loadTsx("settings/Sandboxes", { "../ui": { str, cap: (s) => s }, "solid-js": { createSignal: (v) => { let x = v; return [() => x, (n) => (x = typeof n === "function" ? n(x) : n)]; } }, "./AttachPlugin": { hubWords: (r, f) => r || f }, "./AgentManagedSandboxes": { managedTitle: () => "Hetzner Cloud", managedIndex: () => [], hasManaged: () => false } });
  assert.equal(sb.isManagedPath(["managed", "hetzner-cloud"]), true);
  assert.equal(sb.isManagedPath(["managed"]), false);
  assert.equal(sb.isManagedPath(["managed", "hetzner-cloud", "x"]), false);
  assert.equal(sb.sandboxesWide(["managed", "hetzner-cloud"]), true);
  assert.equal(sb.sandboxesWide(["managed"]), false);
  assert.equal(sb.sandboxesWide(["add"]), false);
  assert.equal(sb.sandboxesWide([]), true);
  assert.equal(sb.sandboxesTitle(["managed", "hetzner-cloud"]), "Hetzner Cloud");
  assert.equal(sb.sandboxesTitle(["managed"]), "Not found");
  assert.equal(sb.sandboxesTitle(["managed", "hetzner-cloud", "x"]), "Not found");
});

test("D3: Cloud sandboxes routes its managed pages, lists the rows, and Disconnect is asked first", () => {
  const sbx = source("settings/Sandboxes.tsx");
  assert.match(sbx, /if \(a === "managed"\) return isManagedPath\(path\) \? managedTitle\(b!\) : "Not found";/);
  assert.match(sbx, /\|\| isManagedPath\(path\);/, "its page takes the wide measure");
  assert.match(sbx, /\.\.\.managedIndex\(\),/);
  assert.match(sbx, /if \(a === "managed"\) return b && !c \? <ManagedPage integration=\{b\} go=\{props\.go\} \/>/);
  assert.equal((sbx.match(/<ManagedRows go=\{props\.go\} \/>/g) ?? []).length, 2, "Places' section and the Cloud sandboxes page");
  assert.match(sbx, /<Show when=\{list\(\)\.length \|\| hasManaged\(\)\} fallback=\{<LEmpty text="None yet" \/>\}>/);
  const am = source("settings/AgentManagedSandboxes.tsx");
  assert.match(am, /class="amn-chip">Agent Managed</);
  assert.match(am, /send\("node\.detach_agent_managed"|act\("node\.detach_agent_managed", \{ node: s\(\)\.id \}/);
  assert.match(am, /<Confirm open=\{asking\(\)\} title=\{says\(\)\.title\} lead=\{says\(\)\.lead\} ok=\{says\(\)\.ok\} strong/);
  assert.match(am, /Open thread/);
  assert.match(am, /<ThreadName id=\{s\(\)\.ownerThread\} project=\{s\(\)\.ownerProject\} class="sbxt" \/>/);
  assert.match(am, /m\.projects\(\)\.find\(\(p\) => str\(p\.id\) === s\(\)\.ownerProject\)/, "the project by its name");
  assert.doesNotMatch(am, /·|\\u00b7|\(default\)/);
  // Visible words never the retired name.
  const visible = [...am.matchAll(/>([^<>{}\n]+)</g)].map((m) => m[1].trim()).filter(Boolean);
  for (const w of visible) assert.doesNotMatch(w, RETIRED, w);
  for (const w of [...am.matchAll(/(?:name|text|label)=\{?"([^"]+)"/g)].map((m) => m[1])) assert.doesNotMatch(w, RETIRED, w);
});

// ------------------------------------------------------------------ D4

test("D4: the roster marks the Cloud/VPS integrations whose agents may attach servers, and no other", () => {
  execFileSync(process.execPath, [resolve(here, "../tools/gen-integrations-roster.mjs"), "--check"], { stdio: "pipe" });
  const roster = source("settings/integrations/roster.gen.ts");
  const marked = [...roster.matchAll(/^\s*\{"id":"([^"]+)".*"agent_managed_node":true/gm)].map((m) => m[1]).sort();
  for (const id of ["dev.pill.digitalocean", "dev.pill.hetzner-cloud", "dev.pill.linode", "dev.pill.proxmox", "dev.pill.vultr", "dev.pill.hostinger"]) assert.ok(marked.includes(id), id);
  for (const id of ["dev.pill.github", "dev.pill.linear"]) assert.ok(!marked.includes(id), id);
  const gen = readFileSync(resolve(here, "../tools/gen-integrations-roster.mjs"), "utf8");
  assert.match(gen, /if \(m\.agent_hints\?\.agent_managed_node\?\.supported === true\) out\.agent_managed_node = true;/);
});

test("D4: the catalog carries the flag, a hub's word read too, the bundled one kept where it says none", async () => {
  const C = await load("settings/integrations/catalog");
  const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
  const entries = C.buildCatalog ? C.buildCatalog(BUNDLED_MANIFESTS) : BUNDLED_MANIFESTS.map((m) => C.toEntry(m));
  const by = (id) => entries.find((e) => e.id === id);
  assert.equal(by("hetzner-cloud")?.agentManagedNode, true);
  assert.equal(by("github")?.agentManagedNode, false);
  const api = source("settings/integrations/api.ts");
  assert.match(api, /const said = hint === true \|\| \(typeof hint === "object" && hint !== null && hint\.supported === true\);/);
  assert.match(api, /said \|\| e\.agent_managed_node_supported === true \|\| e\.agent_hints\?\.agent_managed_node\?\.supported === true \? true : undefined/);
  assert.match(api, /agent_managed_node: agentManagedOfEntry\(e\),/);
  assert.match(api, /allow_agent_managed_nodes\?: boolean;/);
});

test("D4: a hub's entry that says nothing of it keeps the bundled roster's flag, through the real merge", async () => {
  const C = await load("settings/integrations/catalog");
  const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
  const API = await load("settings/integrations/api", {
    ...FEATURES_STUB,
    "../../sync": "const send = () => ({ answer: Promise.resolve({ ok: true }) }); const read = async () => ({}); const link = () => 0; const hubTakesSignInCodes = () => true; const useHealth = () => ({}); const useRow = () => undefined; const useRows = () => []; const useRowsLoaded = () => true;",
    "@pill/sync": "const keptOffDevice = () => true;",
    "../shared": "const shared = (f) => f;",
    "../../files/stream": "const directOrigin = () => null;",
    "./roster.gen": "const BUNDLED_MANIFESTS = [];",
    "./catalog": "const buildCatalog = () => []; const osWord = (o) => o;",
  });
  const wire = (extra = {}) => ({ id: "hetzner-cloud", manifest_id: "dev.pill.hetzner-cloud", name: "Hetzner Cloud", summary_line: "Cloud servers", category: "software_cloud", is_builtin: true, runtime: { mode: "cli" }, ...extra });
  const merged = (entry) => C.buildCatalog(BUNDLED_MANIFESTS, API.mergeManifests(BUNDLED_MANIFESTS, API.readCatalogAnswer({ entries: [entry] }).manifests));
  const pick = (cat) => cat.filter((e) => e.id === "hetzner-cloud").at(-1);
  assert.equal(pick(merged(wire()))?.agentManagedNode, true, "the hub said nothing: the bundled flag stands");
  assert.equal(pick(merged(wire({ agent_hints: { agent_managed_node: { supported: true } } })))?.agentManagedNode, true);
  // The hub's live shape (`integration.catalog` since AMN-4) as null: the bundled flag stands (the whole hint is read
  // below, for a built-in the bundled roster does not hold).
  assert.equal(pick(merged(wire({ agent_managed_node: null })))?.agentManagedNode, true, "null from the hub: the bundled flag stands");
  // A built-in the bundled roster does not hold yet (a newer hub's): read as the hub says it, in any of its words.
  const newer = (extra) => API.readCatalogAnswer({ entries: [{ id: "contabo", manifest_id: "dev.pill.contabo", name: "Contabo", summary_line: "VPS", category: "software_cloud", is_builtin: true, runtime: { mode: "cli" }, ...extra }] }).manifests[0];
  for (const said of [{ agent_managed_node: { supported: true, transports: ["ssh_tunnel"] } }, { agent_managed_node: true }, { agent_managed_node_supported: true }, { agent_hints: { agent_managed_node: { supported: true } } }])
    assert.equal(newer(said)?.agent_managed_node, true, JSON.stringify(said));
  for (const none of [{}, { agent_managed_node: null }, { agent_managed_node: { supported: false } }]) assert.equal(newer(none)?.agent_managed_node, undefined, `${JSON.stringify(none)}: left out, never false`);
  assert.equal(C.buildCatalog(API.mergeManifests(BUNDLED_MANIFESTS, [newer({ agent_managed_node: { supported: true, transports: ["ssh_tunnel"] } })])).find((e) => e.id === "contabo")?.agentManagedNode, true);
});

test("D4: a Cloud/VPS profile offers Agent-managed sandboxes: Ask first or Auto-allow, wired to profile_update", async () => {
  const P = await loadTsx("settings/integrations/Profile");
  assert.deepEqual(P.AGENT_SANDBOX_CHOICES.map((c) => c.name), ["Ask first", "Auto-allow"]);
  assert.equal(P.agentSandboxesOf({}), "ask");
  assert.equal(P.agentSandboxesOf({ allow_agent_managed_nodes: false }), "ask");
  assert.equal(P.agentSandboxesOf({ allow_agent_managed_nodes: true }), "auto");
  assert.equal(P.offersAgentSandboxes({ agentManagedNode: true }), true);
  assert.equal(P.offersAgentSandboxes({ agentManagedNode: false }), false);
  const src = source("settings/integrations/Profile.tsx");
  assert.match(src, /<Show when=\{offersAgentSandboxes\(e\(\)\)\}>/);
  assert.match(src, /profileUpdate\(\{ profile: props\.p\.id, allow_agent_managed_nodes: v === "auto" \}\)/);
  assert.match(src, /name="Agent-managed sandboxes" line="Skip the prompt when attaching servers agents create\."/, "Auto-allow scoped to attaching, never to making or buying");
  assert.doesNotMatch(src, /\(default\)/);
});

// ------------------------------------------------------------------ D5

test("D5: the plugin brief tells a builder to fill agent_hints.agent_managed_node", async () => {
  const P = await loadTsx("settings/integrations/AddPlugin", { "./api": { PLUGINS_NOT_HERE: "plugins-not-here" }, "../../shell/refusals": { plainWords: (r, f) => r || f } });
  const all = P.pluginBriefLines("Manage my Contabo servers").join("\n");
  for (const w of ["agent_hints.agent_managed_node", "pill/docs/plugins/integration.md", "supported: true", "transports", "provisioning_steps", "ssh_key_setup", "hub_ssh_public_key", "agent_node_list", "firewall_guidance", "session_guidance", "teardown_command", "cloud_init_flag", "fingerprint", "authorized_keys"]) assert.ok(all.includes(w), w);
  assert.ok(all.includes("Leave it in test"), "still the last word");
  assert.doesNotMatch(all, /·/);
});

// ------------------------------------------------------------------ AMN-3 FU (itm_01MA5FVZT3PMYD0PV98YMYHH1H)

const G1 = { name: "Machines (direct)", targets: [{ target: `node:${N1}`, label: "Mac", available: true }] };
const targetsOf = (...groups) => ({ groups, reaching: null });

test("FU: a thread's target the targets do not list is said: a pool of cloud sandboxes, else No longer available", () => {
  assert.equal(X.LOST_TARGET, "No longer available");
  const boat = { id: "sbx_p1", kind: "integrated", plugin: "boat.dev", name: "boat.dev" };
  const jobsOnly = { id: "sbx_p2", kind: "custom", name: "Home Offbox", capabilities: { endpoint: false } };
  const ws = (...providers) => ({ sandbox_providers: providers });
  const SB = { name: "Cloud sandboxes", targets: [{ target: "sandbox:sbx_p1", label: "boat.dev", available: true }] };
  const t = targetsOf(G1, SB);
  // A pool the targets never list as one: "Cloud sandbox" while one of its providers runs threads.
  assert.equal(X.unlistedTarget(t, "sandbox:auto", ws(boat)), "Cloud sandbox", "auto, a provider that runs threads");
  assert.equal(X.unlistedTarget(t, "sandbox:sbx_p1,sbx_p2", ws(boat, jobsOnly)), "Cloud sandbox", "a chain with a live provider");
  // A pool with none left that runs threads, a removed provider, a revoked machine: No longer available.
  assert.equal(X.unlistedTarget(t, "sandbox:auto", ws(jobsOnly)), "No longer available", "auto, no provider runs threads");
  assert.equal(X.unlistedTarget(t, "sandbox:auto", ws()), "No longer available", "auto, no provider");
  assert.equal(X.unlistedTarget(t, "sandbox:sbx_p2,sbx_gone", ws(boat, jobsOnly)), "No longer available", "a chain with none that runs threads");
  assert.equal(X.unlistedTarget(t, "sandbox:sbx_gone", ws(boat)), "No longer available", "a single provider removed");
  assert.equal(X.unlistedTarget(t, `node:${N2}`, ws(boat)), "No longer available", "a revoked machine");
  // Listed, nothing set, or the targets not answered (no flash): nothing to say.
  assert.equal(X.unlistedTarget(t, `node:${N1}`, ws(boat)), null);
  assert.equal(X.unlistedTarget(t, "sandbox:sbx_p1", ws(boat)), null);
  assert.equal(X.unlistedTarget(t, null, ws(boat)), null);
  assert.equal(X.unlistedTarget(t, "", ws(boat)), null);
  assert.equal(X.unlistedTarget(null, `node:${N2}`, ws(boat)), null);
  assert.equal(X.unlistedTarget(undefined, "sandbox:auto", ws(boat)), null);
  assert.equal(X.unlistedTarget(targetsOf(), `node:${N2}`, ws(boat)), null);
  assert.equal(X.unlistedTarget(t, `node:${N2}`), "No longer available", "no workspace given");
  // The composer's picker: the chip says it, never Any place; the listbox keeps it as a row after the first choice.
  const src = source("thread/Picker.tsx");
  assert.match(src, /const unlisted = \(\) => \(waiting\(\) \? \(before\(\)\?\.unlisted \?\? null\) : hasTargets\(\) \? unlistedTarget\(targets\(\), props\.value\.target, m\.workspace\(\)\) : null\);/);
  assert.match(src, /const placeName = \(\) => \(hasTargets\(\) \? targetSaid\(unlisted\(\) \?\? \(targetName\(\) \|\| inheritedName\(\)\)\) \|\| "Any place"/, "the chip says it, never Any place");
  assert.match(src, /<Show when=\{unlisted\(\)\}>\s*\{\(label\) => \(\s*<ListboxItem value=\{props\.value\.target!\}[^>]*>\s*<PlaceWords label=\{targetSaid\(label\(\)\)\} /);
  assert.ok(src.indexOf("<PlaceWords label={targetSaid(label())}") > src.indexOf('hint="Where new runs start"') && src.includes('hint="Where new runs start"'), "after Anywhere with room");
  // As written: those words are the `LOST_TARGET` it is given, said once, never a phrase of the picker's own.
  assert.doesNotMatch(readFileSync(resolve(SRC, "thread/Picker.tsx"), "utf8"), /"No longer available"|lostTarget/);
  // Settings' picker says it the same way.
  const ptp = source("settings/PlaceTargetPicker.tsx");
  assert.match(ptp, /import \{ unlistedTarget \} from "\.\.\/thread\/execLocation";/);
  assert.match(ptp, /const unlisted = \(\) => unlistedTarget\(targets\(\), props\.value, m\.workspace\(\)\);/);
  assert.ok(ptp.includes("missing={unlisted() ? { value: props.value!, name: targetSaid(unlisted()!) } : undefined}"));
  assert.doesNotMatch(ptp, /"No longer available"/);
});

test("FU: targetWords names a saved node Places no longer offers by its name; unknown or revoked, no words", async () => {
  const L = await load("assistant/logic");
  const groups = L.targetGroups([], [node(N1, "Mac")]);
  const sbx = node(N2, "boat sandbox", { sandbox: "sbx_01JD0000000000000000000001" });
  assert.equal(L.targetWords(`node:${N2}`, groups), "", "no nodes given: never the id");
  assert.equal(L.targetWords(`node:${N2}`, groups, [], [sbx]), "boat sandbox");
  assert.equal(L.targetWords(`vm:${N2}`, groups, [], [sbx]), "boat sandbox, Isolated VM");
  assert.equal(L.targetWords(`node:${AM}`, groups, [], [amNode]), "web-prod-1", "an Agent-Managed server");
  assert.equal(L.targetWords(`node:${N2}`, groups, [], [{ ...sbx, revoked: true }]), "", "revoked: no words");
  assert.equal(L.targetWords(`node:${N2}`, groups, [], [node(N1, "Mac")]), "", "not among them");
  assert.equal(L.targetWords(`node:${N1}`, groups, [], []), "Mac", "one offered: the groups' words");
  // A select's kept option for it: its name, else No longer available; none for one offered or nothing saved.
  assert.deepEqual(L.missingTarget(`node:${N2}`, groups, [], [sbx]), { value: `node:${N2}`, name: "boat sandbox" });
  assert.deepEqual(L.missingTarget(`node:${N2}`, groups, [], []), { value: `node:${N2}`, name: "No longer available" });
  assert.deepEqual(L.missingTarget(`sandbox:sbx_gone`, groups, [], [sbx]), { value: "sandbox:sbx_gone", name: "No longer available" });
  // A saved place: its name while it stands, else No longer available.
  const PL = "plc_01JD0000000000000000000001";
  assert.deepEqual(L.missingTarget(`place:${PL}`, groups, [{ id: PL, name: "Studio" }], [sbx]), { value: `place:${PL}`, name: "Studio" });
  assert.deepEqual(L.missingTarget(`place:${PL}`, groups, [], [sbx]), { value: `place:${PL}`, name: "No longer available" });
  assert.equal(L.missingTarget(`node:${N2}`, groups, [{ id: PL, name: "Studio" }])?.name, "No longer available", "places name no node");
  assert.equal(L.missingTarget(`node:${N1}`, groups, [], [sbx]), undefined);
  assert.equal(L.missingTarget(null, groups, [], [sbx]), undefined);
  // Where it runs, changed at once (`live`): the saved place is kept and said; elsewhere it still reads Choose.
  const parts = source("assistant/parts.tsx");
  assert.match(parts, /const lost = \(\) => \(props\.live \? missingTarget\(props\.value, props\.groups, props\.places, props\.nodes, props\.localNode\) : undefined\);/);
  assert.match(parts, /const missing = \(\) => \(state\(\) === "ready" \? lost\(\) : undefined\);/);
  assert.match(parts, /props\.loading \|\| \(!!props\.unread && \(!props\.groups\.length \|\| !!lost\(\)\)\)/, "not said to be gone until the machines and places are read");
  assert.match(parts, /value=\{state\(\) === "loading" \|\| \(!known\(\) && !missing\(\)\) \? "" : props\.value!\}/);
  assert.match(parts, /missing=\{missing\(\)\}/);
  assert.match(parts, /missing=\{props\.missing\}/, "Sel hands it to the shared Select");
  for (const f of ["assistant/Approved.tsx", "assistant/Requests.tsx"]) assert.match(source(f), /<WhereItRuns [^>]*places=\{ctx\.d\.places\(\)\} nodes=\{ctx\.d\.nodes\(\)\}[^>]* live /, f);
  // One word for it everywhere: the leaf every picker reads, never a copy.
  assert.equal((await load("thread/lostTarget")).LOST_TARGET, "No longer available");
  for (const f of ["assistant/logic.ts", "assistant/parts.tsx", "settings/Git.tsx", "thread/execLocation.ts"]) assert.doesNotMatch(readFileSync(resolve(SRC, f), "utf8").replace(/\/\/.*$|^\s*\*.*$/gm, ""), /"No longer available"/, f);
});

test("FU: a CLI account's machine no longer listed is kept and said, never the first machine in its place", async () => {
  const str = (v) => (typeof v === "string" ? v : "");
  const G = await loadTsx("settings/Git", { "../ui": { str }, "../thread/lostTarget": await load("thread/lostTarget") });
  const mac = node(N1, "Mac");
  const sbx = node(N2, "boat sandbox", { sandbox: "sbx_01JD0000000000000000000001" });
  assert.equal(G.missingMachine(N1, [mac], [mac, sbx]), undefined, "listed");
  assert.equal(G.missingMachine("", [mac], [mac]), undefined, "none chosen");
  assert.deepEqual(G.missingMachine(N2, [mac], [mac, sbx]), { value: N2, name: "boat sandbox" }, "a provider's sandbox: its name");
  assert.deepEqual(G.missingMachine(AM, [mac], [mac, amNode]), { value: AM, name: "web-prod-1" }, "an Agent-Managed server: its name");
  assert.deepEqual(G.missingMachine(N2, [mac], [mac, { ...sbx, revoked: true }]), { value: N2, name: "No longer available" }, "revoked");
  assert.deepEqual(G.missingMachine(N2, [mac], [mac]), { value: N2, name: "No longer available" }, "gone");
  // On the saved account's Connection (editing it), never the wizard's (adding one picks only listed machines).
  const git = source("settings/Git.tsx");
  const KEEP = "missing={missingMachine(chosenNode(), live(), nodes())}";
  assert.equal(git.split(KEEP).length - 1, 1, "once");
  const conn = git.indexOf("function Connection(");
  assert.ok(conn > 0 && git.indexOf(KEEP) > conn, "in Connection");
  assert.ok(git.indexOf(KEEP) > git.indexOf("<SelectIn id={`${id}-n`} value={chosenNode()}", conn), "on its Machine select");
  const form = source("settings/Form.tsx");
  // Read line by line: a signature holds `=>` and `)`, which a [^>]* or [^)]* regex cannot pass.
  const selectIn = form.split("\n").filter((l) => l.startsWith("export function SelectIn(") || l.includes("<Select aria-labelledby={props.id} "));
  assert.equal(selectIn.length, 2, "SelectIn's signature and its Select");
  assert.ok(selectIn[0].includes("missing?: { value: string; name: string }"), selectIn[0]);
  assert.ok(selectIn[1].includes("missing={props.missing}"), selectIn[1]);
});

test("FU: a confirmation's buttons take a 44px tap on a coarse pointer (an iPad)", () => {
  const css = source("design/places.css");
  const coarse = /@media \(pointer:coarse\)\{([^@]*?)\n\}/.exec(css.slice(css.indexOf("An iPad's finger")));
  assert.ok(coarse, "the coarse-pointer block");
  assert.match(coarse[1], /^\s*\.pcf \.btn\{min-height:44px;height:44px\}$/m);
  // After the 32px base, so it wins at the same specificity.
  assert.ok(css.indexOf(".pcf .btn{min-height:44px;height:44px}") > css.indexOf(".pcf .btn{height:32px"));
  // Its foot paints one pill under a finger: Cancel and the action alike, 36px inside the 44px box (#19458).
  assert.match(coarse[1], /^\s*\.pcf \.pcfb>\.btn:is\(\.ton,\.pri\)\{box-sizing:border-box;min-width:56px;padding-inline:14px;border-block:4px solid transparent;border-radius:18px\/22px;background-clip:padding-box\}$/m);
  // The fills are colours alone: a `background` shorthand would put background-clip back to border-box for one of them.
  for (const sel of [".pcf .btn.ton", ".pcf .btn.pri", ".pcf .btn.pri.dng"]) {
    const rule = css.split("\n").find((l) => l.startsWith(`${sel}{`));
    assert.ok(rule && rule.includes("background-color:") && !/background:/.test(rule), `${sel}: ${rule}`);
  }
});
