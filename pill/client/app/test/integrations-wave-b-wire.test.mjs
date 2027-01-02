// Settings → Integrations, Wave B: the screens' calls to the hub, held to the hub's own wire (Track 1, waves/active
// #13134; Step 2 Review 1 #13811). No page: `api.ts` is loaded with the sync engine stood in by a recorder, so each
// test reads exactly what would be sent, in order.
//
// - A create answers `Output::Created { row: { kind, id } }`: the new row's id is read from `row.id` (P1-1).
// - Removing a profile, disconnecting, and a setup called off forget the profile's secrets on its machine before the
//   row goes; a paired browser's pairing is revoked first; a machine that is away does not hold the removal up (P1-2).
// - The hub's catalog entry is laid over the bundled manifest: `per_machine`, `proxy_opt_in` and a vault's
//   `session_env` stay; `official_remote_mcp` is the vendor server's address (P2-1).
// - Merge gate G1: a profile's secrets are never sent unless the sync engine keeps that command off this device.
// - A paired browser's liveness comes from the machine's checklist and tests, never from the row (P1-4, P2-12).
// - A second "Copy link" copies the link this screen holds; it makes no new one.
// - Every `integration.extension_pair` step and read names its profile, held to Track 1's own preconditions
//   (`owners_profile`, `pair_node`, mirrored by the stand-in's `pairPrecondition`): the connection and the new
//   browser's profile are made before the tool is added or polled (N1), and 2+ browsers never meet "name the profile
//   of your-browser" (N2). A machine that is away never holds a removal up.
// - The catalog's word on each machine is never stuck (waves/active #19563): a failed read is asked again, a new line
//   or a machine coming back up reads it again (once, never a loop), reads coalesce, and an older answer never
//   replaces a newer one.

import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load, loadMany } from "./ts.mjs";
import { pairPrecondition } from "./integrations-stand-in.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import is `stub` but those named in `real`. */
async function loadTsx(rel, real = {}) {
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
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

// The sync engine, stood in: every command and read is recorded, and answered by `answers[name]`. A list reads as
// `useRowsOf` does: empty when made, its rows (`rows[kind]`, then kept current) only after a microtask; loaded from then
// on, unless `unloaded[kind]` holds it back (a hub that never catches up).
globalThis.__wire = { sent: [], answers: {}, rows: {}, unloaded: {} };
const STUBS = {
  "../../sync": `const send = (name, args) => { globalThis.__wire.sent.push({ name, args }); const a = globalThis.__wire.answers[name]; const v = typeof a === "function" ? a(args) : a; return { answer: Promise.resolve(v ?? { ok: true, output: {} }) }; };
const read = async (name, args) => { globalThis.__wire.sent.push({ name, args, read: true }); const a = globalThis.__wire.answers[name]; const v = typeof a === "function" ? a(args) : a; if (v && v.ok === false) throw new Error(v.reason ?? ""); return v?.output ?? v ?? {}; };
const link = () => globalThis.__wire.link?.() ?? 0; const hubTakesSignInCodes = () => globalThis.__wire.codes?.() ?? true; const status = () => globalThis.__wire.status?.() ?? null; const useHealth = () => () => globalThis.__wire.health?.() ?? null; const useRow = () => () => null; const listOf = (kind) => { let came = false; queueMicrotask(() => void (came = true)); return { rows: () => (came ? (globalThis.__wire.rows?.[kind] ?? []) : []), loaded: () => came && !globalThis.__wire.unloaded?.[kind] }; };
const useRows = (kind) => listOf(kind).rows; const useRowsLoaded = (kind) => listOf(kind);`,
  // The app's own table of what a hub offers (`features.ts`), on the same line.
  "./sync": "const status = () => globalThis.__wire.status?.() ?? null;",
  "../shared": "const shared = (f) => { let v; let made = false; return () => (made ? v : ((made = true), (v = f()))); };",
  "@pill/sync": "const keptOffDevice = (name, args) => globalThis.__wire.offDevice(name, args);",
};
const A = await load("settings/integrations/api", STUBS);
const C = await load("settings/integrations/catalog");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
// The real rule of the sync package, as this branch has it.
const [disk] = await loadMany(["../../sync/src/disk"]);

const names = () => globalThis.__wire.sent.map((s) => s.name);
const argsOf = (name) => globalThis.__wire.sent.find((s) => s.name === name)?.args;
beforeEach(() => {
  globalThis.__wire.sent = [];
  globalThis.__wire.answers = {};
  globalThis.__wire.rows = {};
  globalThis.__wire.unloaded = {};
  globalThis.__wire.offDevice = (n, a) => disk.keptOffDevice(n, a);
  delete globalThis.__wire.link;
  delete globalThis.__wire.health;
  delete globalThis.__wire.codes;
});

// ------------------------------------------------------------------ P1-1: a create's id

test("a create's id is read from Output::Created { row: { kind, id } }", async () => {
  assert.equal(A.createdId({ kind: "created", row: { kind: "integration_profile", id: "ipf_9" } }), "ipf_9");
  assert.equal(A.createdId({ connection: "x", id: "y" }), "", "never the old guesses (`connection`, `profile`, `id`)");
  assert.equal(A.createdId(undefined), "");
  globalThis.__wire.answers["integration.connect"] = { ok: true, output: { kind: "created", row: { kind: "integration_connection", id: "icn_1" } } };
  globalThis.__wire.answers["integration.profile_add"] = { ok: true, output: { kind: "created", row: { kind: "integration_profile", id: "ipf_1" } } };
  assert.deepEqual(await A.connect({ integration_id: "datadog", default_node: "nod_a" }), { ok: true, output: { id: "icn_1" } });
  assert.deepEqual(await A.profileAdd({ integration_id: "datadog", name: "Work", slug: "work" }), { ok: true, output: { id: "ipf_1" } });
  // A create that names no row is a refusal: the sheet never goes on with "".
  globalThis.__wire.answers["integration.profile_add"] = { ok: true, output: {} };
  assert.equal((await A.profileAdd({ integration_id: "datadog", name: "Work" })).ok, false);
});

test("the sheet reads every created id through createdId, and renames keep the slug (P1-1, P1-3)", () => {
  const s = source("settings/integrations/SetupSheet.tsx");
  assert.match(s, /ours\.connection = a\.output\.id;/);
  assert.match(s, /ours\.profile = a\.output\.id;/);
  assert.doesNotMatch(s, /output\.connection|output\.profile\b/, "no guess at another field");
  assert.match(s, /profileUpdate\(\{ profile: m\.profile, name: said \}\)/, "the last step's rename sends the name alone");
  assert.doesNotMatch(s, /profileUpdate\(\{ profile: m\.profile, name: said, slug/, "never a new slug after the secrets are kept under the old one");
});

// ------------------------------------------------------------------ P1-2: what a profile leaves on its machine

test("removing a profile forgets its secrets on its machine first, then removes the row", async () => {
  const r = await A.removeProfile("datadog", { id: "ipf_1", node_id: "nod_a" });
  assert.deepEqual(r, { ok: true, left: false, away: false });
  assert.deepEqual(names(), ["integration.profile_secret_clear", "integration.profile_remove"]);
  assert.deepEqual(argsOf("integration.profile_secret_clear"), { integration_id: "datadog", profile_id: "ipf_1", node_id: "nod_a" }, "every secret: no keys named");
});

test("a paired browser is revoked by its profile and browser_id (from the row's fields) before its secrets and its row go", async () => {
  const r = await A.removeProfile("your-browser", { id: "ipf_2", node_id: "nod_a", fields: { browser_id: "chrome-1", browser_app: "Google Chrome", browser_name: "Chrome" } }, { pair: true });
  assert.equal(r.ok, true);
  assert.deepEqual(names(), ["integration.extension_pair", "integration.profile_secret_clear", "integration.profile_remove"]);
  assert.deepEqual(argsOf("integration.extension_pair"), { integration: "your-browser", step: "revoke", profile: "ipf_2", browser_id: "chrome-1" });
});

test("a machine that is away does not hold a removal up, and says something stayed; nothing kept is no fault", async () => {
  globalThis.__wire.answers["integration.profile_secret_clear"] = { ok: false, reason: "the machine is not connected" };
  assert.deepEqual(await A.removeProfile("datadog", { id: "ipf_1" }), { ok: true, left: true, away: true });
  assert.ok(names().includes("integration.profile_remove"));
  globalThis.__wire.sent = [];
  globalThis.__wire.answers["integration.profile_secret_clear"] = { ok: false, reason: "Datadog has no profile \"ipf_1\"" };
  assert.deepEqual(await A.removeProfile("datadog", { id: "ipf_1" }), { ok: true, left: false, away: false });
  // Named by its id once it is removed (the hub's words): nothing left either.
  const removed = /const PROFILE_REMOVED: &str = "([^"]+)";/.exec(source("../../../crates/hub/src/remote_mcp_key.rs"))?.[1];
  assert.ok(removed, "the hub's words");
  globalThis.__wire.answers["integration.profile_secret_clear"] = { ok: false, reason: removed };
  assert.deepEqual(await A.removeProfile("datadog", { id: "ipf_1" }), { ok: true, left: false, away: false });
  assert.deepEqual(await A.disconnectAll("datadog", "icn_1", [{ id: "ipf_1" }, { id: "ipf_2" }]), { ok: true, left: false, away: false }, "disconnected: the same");
  // Refused for another reason (a migrated profile with no way chosen): something may stay, but never "not connected".
  globalThis.__wire.sent = [];
  globalThis.__wire.answers["integration.profile_secret_clear"] = { ok: false, reason: "choose how GitLab signs in first" };
  const other = await A.removeProfile("gitlab", { id: "ipf_3" });
  assert.deepEqual(other, { ok: true, left: true, away: false });
  assert.equal(A.leftSays(other, "Studio", true), " Pill could not confirm its sign-in was removed from Studio.");
  // Only a machine it was on before still keeps it (the hub's words): never said of the one it is on.
  const held = /_ if spot\.node != here\.node => format!\("\{name\} ([^"]+)"\)/.exec(source("../../../crates/hub/src/integrations/oauth_pkce.rs"))?.[1];
  assert.ok(held, "the hub's words");
  globalThis.__wire.answers["integration.profile_secret_clear"] = { ok: false, reason: `QuickBooks ${held}` };
  const earlier = await A.removeProfile("quickbooks", { id: "ipf_4" });
  assert.deepEqual(earlier, { ok: true, left: true, away: false, earlier: true });
  assert.equal(A.leftSays(earlier, "Studio", true), " Its sign-in is still on a machine it was on before.");
  assert.deepEqual(await A.disconnectAll("quickbooks", "icn_4", [{ id: "ipf_4" }]), earlier, "disconnected: the same");
  assert.equal(A.leftSays({ left: true, away: true }, "Studio", true), " Its sign-in is still on Studio, which is not connected.");
  assert.equal(A.leftSays({ left: false, away: false }, "Studio", true), "");
  // A hosted server: an OAuth sign-in goes from the hub with its profile, and one with none left nothing, whatever a
  // machine said. Only an API key is cleared by the hub's own answer, which is said.
  const off = { left: true, away: true };
  const kept = { left: true, away: false };
  for (const auth of ["none", "remote_mcp_oauth"]) for (const r of [off, kept]) assert.equal(A.leftAfter({ tier: "remote", auth }, undefined, [{}], r, "this hub"), "", auth);
  assert.equal(A.leftAfter({ tier: "remote", auth: "api_key_guided" }, undefined, [{}], kept, "this hub"), " Pill could not confirm its sign-in was removed from this hub.");
  assert.equal(A.leftAfter({ tier: "plugin", auth: "none", raw: { runtime: { mode: "remote_mcp" } } }, undefined, [{}], off, "this hub"), "", "a member's own hosted plugin too");
  assert.equal(A.leftAfter({ tier: "cli", auth: "api_key_guided" }, undefined, [{}], off, "Studio"), A.leftSays(off, "Studio", true), "on a machine, as before");
  assert.equal(A.leftAfter({ tier: "cli", auth: "api_key_guided" }, undefined, [{}, {}], off, "Studio"), A.leftSays(off, "Studio", false));
  for (const f of ["Profile.tsx", "Detail.tsx"]) assert.doesNotMatch(source(`settings/integrations/${f}`), /which is not connected|on a machine that is not connected/, `${f}: the reason comes from leftSays`);
});

test("disconnecting forgets every profile's secrets, then the connection", async () => {
  const r = await A.disconnectAll("github", "icn_1", [{ id: "a", node_id: "n1" }, { id: "b", node_id: "n2" }]);
  assert.deepEqual(r, { ok: true, left: false, away: false });
  assert.deepEqual(names(), ["integration.profile_secret_clear", "integration.profile_secret_clear", "integration.disconnect"]);
});

test("Remove, Disconnect and the sheet's rollback all go through the forgetting calls", () => {
  assert.match(source("settings/integrations/Profile.tsx"), /disconnectAll\(|removeProfile\(/);
  assert.doesNotMatch(source("settings/integrations/Profile.tsx"), /await profileRemove\(|await disconnect\(/);
  assert.match(source("settings/integrations/Detail.tsx"), /await disconnectAll\(/);
  const sheet = source("settings/integrations/SetupSheet.tsx");
  assert.match(sheet, /removeProfile\(e\.id, \{ id, node_id: at \}/, "the rollback forgets the new profile's secrets");
  assert.doesNotMatch(sheet, /void profileRemove\(/);
});

// ------------------------------------------------------------------ P2-5: a sheet closed mid-call, or taken down

test("a sheet closed while a create is in flight takes the row back once it lands; a host unmount ends it as a close", () => {
  const s = source("settings/integrations/SetupSheet.tsx");
  assert.match(s, /ours\.connection = a\.output\.id;\n\s*setRowsMade\(true\);\n\s*\/\/ Closed while it was on its way: taken back now that it has landed\.\n\s*if \(cancelled\) undo\(\);/);
  assert.match(s, /ours\.profile = a\.output\.id;\n\s*setRowsMade\(true\);\n\s*madeName = name;\n\s*if \(cancelled\) undo\(\);/);
  // The cleanup runs the kind's own cancel (kept past the kind's own cleanup), takes back what was made, and lets the
  // request go so the next host draws no stale sheet.
  assert.match(s, /onCleanup\(\(\) => \{\n\s*\/\/ The screen that drew the sheet went away/);
  assert.match(s, /const ending = \(parts\.cancel \?\? kindCancel\)\?\.\(\);/);
  // Closed as a close would (setupEnd.ts `cleanup`, driven in integrations-proxy-default.test.mjs), then the request let go.
  assert.match(s, /if \(ends\.cleanup\(made\(\)\)\) queueMicrotask\(\(\) => setupRequest\(\) === req && closeSetup\(\)\);/);
});

// ------------------------------------------------------------------ G1: secrets never wait in this device's outbox

test("G1: a profile's secrets are kept off the device, or never sent at all", async () => {
  const off = disk.keptOffDevice("integration.profile_secret_set", { integration_id: "x", profile_id: "x", secrets: { K: "v" } });
  globalThis.__wire.answers["integration.profile_secret_set"] = { ok: true, output: { kind: "integration_secrets_saved", ok: true, saved_keys: ["K"] } };
  const a = await A.profileSecretSet({ integration: "datadog", profile: "ipf_1", node: "nod_a", secrets: { K: "v" } });
  if (off) {
    // Track 1's disk.ts has landed: the command goes, and the outbox never holds it.
    assert.equal(a.ok, true);
    assert.deepEqual(names(), ["integration.profile_secret_set"]);
  } else {
    // Not yet: fail closed. Nothing is sent, and the sheet says why.
    assert.equal(a.ok, false);
    assert.deepEqual(names(), [], "a secret is never handed to an engine that would keep it on the device");
    assert.match(a.reason, /cannot send a secret safely/);
  }
  assert.equal(A.secretsStayOffDevice(), off);
  // Fail closed whatever the rule says, and never with an empty profile id.
  globalThis.__wire.offDevice = () => false;
  globalThis.__wire.sent = [];
  assert.equal((await A.profileSecretSet({ integration: "datadog", profile: "ipf_1", secrets: { K: "v" } })).ok, false);
  globalThis.__wire.offDevice = () => true;
  assert.equal((await A.profileSecretSet({ integration: "datadog", profile: "", secrets: { K: "v" } })).ok, false);
  assert.deepEqual(names(), []);
});

// ------------------------------------------------------------------ P2-1: the hub's entry over the bundled one

test("the hub's catalog entry keeps what the roster says and the hub leaves out", () => {
  const raw = {
    entries: [
      { id: "your-browser", manifest_id: "dev.pill.your-browser", name: "Your Browser", summary_line: "x", category: "web_media_design", subcategory: "web", is_builtin: true, official_remote_mcp: null, runtime: { mode: "cli", proxy_allowed: false, tiers: ["read_only", "standard"], os_support: [], local_host_only: true }, auth: { flow: "extension_pair" } },
      { id: "notion", manifest_id: "dev.pill.notion", name: "Notion", summary_line: "Pages", category: "files_documents", subcategory: "docs_knowledge", is_builtin: true, official_remote_mcp: "https://mcp.notion.com/mcp", runtime: { mode: "remote_mcp", tiers: ["read_only", "standard"] }, auth: { flow: "remote_mcp_oauth" } },
      { id: "openbao", manifest_id: "dev.pill.openbao", name: "OpenBao", summary_line: "Secrets", category: "security_privacy", subcategory: "vaults_network", is_builtin: true, official_remote_mcp: null, runtime: { mode: "cli" }, auth: { flow: "session_vault", vault: { unlock_ttl_secs: 300 } } },
    ],
    node_capabilities: {},
  };
  const hub = A.readCatalogAnswer(raw).manifests;
  const notion = hub.find((m) => m.folder === "notion");
  assert.equal(notion.runtime.remote_mcp_url, "https://mcp.notion.com/mcp", "the vendor's address is kept from the URL Track 1 sends");
  assert.equal(notion.tier, "official_remote_mcp");
  const merged = A.mergeManifests(BUNDLED_MANIFESTS, hub);
  const cat = C.buildCatalog(BUNDLED_MANIFESTS, merged);
  // Several servers behind one sign-in: the hub gives no address, and an older one the first's, which is not said as the service's.
  const google = { id: "google-workspace", manifest_id: "dev.pill.google-workspace", name: "Google Workspace", summary_line: "Mail", category: "everyday_personal", is_builtin: true, official_remote_mcp: "https://gmailmcp.googleapis.com/mcp/v1", runtime: { mode: "remote_mcp" }, auth: { flow: "remote_mcp_oauth" } };
  for (const official_remote_mcp of [google.official_remote_mcp, null]) {
    const gw = C.buildCatalog(BUNDLED_MANIFESTS, A.mergeManifests(BUNDLED_MANIFESTS, A.readCatalogAnswer({ entries: [{ ...google, tier: "official_remote_mcp", official_remote_mcp }, raw.entries[1]], node_capabilities: {} }).manifests));
    const runs = (id) => C.runsOn(gw.find((e) => e.id === id), undefined, [], []);
    assert.deepEqual([gw.find((e) => e.id === "google-workspace").tier, runs("google-workspace"), runs("notion")], ["remote", "Hosted server", "mcp.notion.com"], String(official_remote_mcp));
  }
  // One the app does not carry yet is still a hosted service, with no address to go by.
  const unknown = A.readCatalogAnswer({ entries: [{ ...google, id: "several", manifest_id: "dev.pill.several", tier: "official_remote_mcp", official_remote_mcp: null }], node_capabilities: {} }).manifests;
  const several = C.buildCatalog(BUNDLED_MANIFESTS, A.mergeManifests(BUNDLED_MANIFESTS, unknown)).find((e) => e.id === "several");
  assert.deepEqual([several.tier, C.runsOn(several, undefined, [], [])], ["remote", "Hosted server"]);
  const yb = cat.find((e) => e.id === "your-browser");
  const bundledYb = C.buildCatalog(BUNDLED_MANIFESTS).find((e) => e.id === "your-browser");
  assert.equal(yb.perMachine, bundledYb.perMachine, "per_machine is not lost when the hub leaves it out");
  assert.equal(yb.proxyOptIn, true);
  // Default on (#26009): neither the hub's `proxy_opt_in` nor a manifest's `proxy_allowed` shuts it; every entry a
  // machine runs keeps the owner's switch, whose off is on the connection.
  const over = (id, runtime) => C.buildCatalog(BUNDLED_MANIFESTS, A.mergeManifests(BUNDLED_MANIFESTS, A.readCatalogAnswer({ entries: [{ id, manifest_id: `dev.pill.${id}`, name: id, summary_line: "x", category: "software_cloud", subcategory: "", is_builtin: true, official_remote_mcp: null, runtime, auth: { flow: "api_key_guided" } }], node_capabilities: {} }).manifests)).find((e) => e.id === id);
  const gh = over("github", { mode: "cli", proxy_allowed: false, proxy_opt_in: true, local_host_only: false });
  assert.deepEqual([gh.proxyAllowed, gh.proxyOptIn], [true, true], "GitHub: on by default, the owner's switch");
  const dk = over("docker", { mode: "cli", proxy_allowed: false, proxy_opt_in: false, local_host_only: true });
  assert.deepEqual([dk.proxyAllowed, dk.proxyOptIn], [true, true], "Docker: on by default, its switch, whatever proxy_opt_in says");
  const op = over("ffmpeg", { mode: "cli", proxy_allowed: true, proxy_opt_in: true, local_host_only: false });
  assert.deepEqual([op.proxyAllowed, op.proxyOptIn], [true, true], "the owner's switch kept (#14665)");
  assert.equal(C.eachMachine(yb), true);
  assert.equal(cat.find((e) => e.id === "notion").runs.host, "mcp.notion.com", "the remote disclosure names its host");
  const bao = merged.find((m) => m.folder === "openbao");
  assert.equal(bao.auth.vault.session_env, "BAO_TOKEN", "a vault's session_env survives the hub's auth");
  assert.equal(bao.auth.vault.unlock_ttl_secs, 300);
});

test("a hub that signs in another way keeps its own way whole, with nothing of the roster's", () => {
  // Google Cloud and Firebase as a hub from before their Google account says them: a service account's key.
  const secrets = [{ name: "service_account_key", label: "Service account key file", kind: "file", env: "KEY_FILE" }];
  const fields = [{ name: "project", label: "Default project", type: "text", required: false }];
  const entry = (id, auth) => ({ id, manifest_id: `dev.pill.${id}`, name: id, summary_line: "x", category: "software_cloud", subcategory: "", is_builtin: true, official_remote_mcp: null, runtime: { mode: "cli" }, auth });
  const over = (id, auth) => A.mergeManifests(BUNDLED_MANIFESTS, A.readCatalogAnswer({ entries: [entry(id, auth)], node_capabilities: {} }).manifests);
  for (const id of ["gcp", "firebase"]) {
    assert.ok(C.pastesCode(BUNDLED_MANIFESTS.find((m) => m.folder === id).auth), `${id}: the roster pastes a code`);
    const old = over(id, { flow: "api_key_guided", fields, secrets, test_args: null });
    assert.deepEqual(old[0].auth, { flow: "api_key_guided", fields, secrets }, `${id}: the hub's own, and nothing beside it`);
    const setup = C.buildCatalog(BUNDLED_MANIFESTS, old).find((e) => e.id === id).setup;
    assert.deepEqual([setup.flow, C.pastesCode(setup), setup.secrets.length], ["api_key_guided", false, 1], `${id}: its key's form is drawn`);
    // The same flow: what the hub leaves out is still the roster's.
    assert.ok(C.pastesCode(over(id, { flow: "oauth_pkce" })[0].auth), id);
    // Where no pasted code is taken: the older hub's key is still a way in, the Google account's alone is none.
    assert.equal(C.withoutCodeWays(old[0]), old[0], `${id}: an older hub's own way is kept`);
    assert.equal(C.withoutCodeWays(over(id, { flow: "oauth_pkce" })[0]), null, `${id}: a hub that does not offer it lists none`);
  }
});

// ------------------------------------------------------------------ P1-4, P2-12: a paired browser

test("a browser's liveness is what the machine's checklist and tests say, by the browser_id in the row's fields", async () => {
  const p = { id: "ipf_2", fields: { browser_id: "chrome-1", browser_app: "Google Chrome", browser_name: "Chrome" } };
  assert.equal(A.browserIdOf(p), "chrome-1");
  assert.equal(A.browserAppOf(p), "Google Chrome");
  assert.equal(A.browserOnline("your-browser", p), undefined, "nothing heard yet");
  globalThis.__wire.answers["integration.extension_pair"] = { ok: true, output: { kind: "pair_status", paired: true, browsers: [{ name: "Chrome", paired: true, browser_id: "chrome-1", online: false }] } };
  await A.pairPoll("your-browser");
  assert.equal(A.browserOnline("your-browser", p), false);
  A.noteTested("your-browser", []);
  assert.equal(A.browserOnline("your-browser", p), true, "a test it passed says it answers");
  assert.ok(A.lastTested("your-browser") > 0, "Last checked moves with a test from this screen");
  assert.equal(A.lastTested("other", 5), 5, "the record's own time where it keeps one");
  const yb = C.buildCatalog(BUNDLED_MANIFESTS).find((e) => e.id === "your-browser");
  const k = { id: "k", integration_id: "your-browser", default_node_id: "nod_a" };
  const m = [{ id: "nod_a", name: "Studio", os: "macOS", connected: true, hub: true, screen: true, sandboxes: false }];
  // One browser's own test changes only that browser's word, never another's (Review 2 minor).
  globalThis.__wire.answers["integration.extension_pair"] = { ok: true, output: { kind: "pair_status", paired: true, browsers: [{ name: "Edge", paired: true, browser_id: "edge-1", online: false }] } };
  await A.pairPoll("your-browser", "ipf_edge");
  const edge = { id: "ipf_edge", fields: { browser_id: "edge-1" } };
  assert.equal(A.browserOnline("your-browser", edge), false);
  A.noteTested("your-browser", [], Date.now(), ["chrome-1"]);
  assert.equal(A.browserOnline("your-browser", edge), false, "Edge was not tested: still not answering");
  assert.equal(A.browserOnline("your-browser", p), true);
  A.noteTested("your-browser", ["chrome-1"]);
  const h = C.health(yb, k, [{ ...p, integration_id: "your-browser", name: "Chrome", node_id: "nod_a" }], m, Date.now(), (x) => A.browserOnline("your-browser", x));
  assert.deepEqual([h.word, h.status], ["Needs attention", "Not answering"]);
  assert.match(h.why, /^Chrome did not answer on Studio\./);
});

test("Connect binds the profile by Track 1's BOUND_BROWSER_FIELDS alone; Pair again replaces that browser", async () => {
  const X = await loadTsx("settings/integrations/ExtensionPairSetup", { "./catalog": C });
  assert.deepEqual(X.boundFields({ browser_id: "chrome-1", app: "Google Chrome", name: "Chrome" }), { browser_id: "chrome-1", browser_app: "Google Chrome", browser_name: "Chrome" });
  assert.deepEqual(X.boundFields({ name: "Chrome" }), { browser_name: "Chrome" });
  const s = source("settings/integrations/ExtensionPairSetup.tsx");
  assert.match(s, /fields: boundFields\(/);
  assert.doesNotMatch(s, /\bbrowser: store\(\)!\.browser \}/, "no `browser` field: Track 1 refuses it");
  assert.match(s, /replace_browser_id: replacing/);
  assert.match(X.appSays("Studio", "Chrome"), /^Pair Chrome from Pill's desktop app on Studio\.$/);
  assert.doesNotMatch(X.appSays("Studio", "Chrome"), /^Open Pill on/, "no loop back to the machine the member may already be at");
  for (const f of ["Profile.tsx", "Detail.tsx", "catalog.ts", "ExtensionPairSetup.tsx"]) assert.doesNotMatch(source(`settings/integrations/${f}`), /browser_online|\bp\.browser_id\b|\.again\?\.browser_id/, `${f}: no field the row does not have`);
});

// ------------------------------------------------------------------ N1, N2, N5: every step names its profile

/** The hub's preconditions (the stand-in's mirror of Track 1's `owners_profile` and `pair_node`), answering the wire. */
function hubLike(record, away = []) {
  return (args) => {
    const r = pairPrecondition(record, args, away);
    if (r.refused) return { ok: false, reason: r.refused };
    return args.step === "poll" ? { ok: true, output: { kind: "pair_status", paired: true, browsers: [] } } : { ok: true, output: { kind: `pair_${args.step}`, ok: true } };
  };
}

test("the stand-in holds the extension's steps to Track 1's own preconditions", () => {
  const empty = { connections: {}, profiles: [], nodes: { nod_a: "Studio", nod_b: "Mac mini" } };
  assert.match(pairPrecondition(empty, { integration: "your-browser", step: "poll" }).refused, /^pick the machine Your Browser is set up on first$/, "no profile, no connection machine");
  const one = { ...empty, connections: { "your-browser": "nod_a" } };
  assert.deepEqual(pairPrecondition(one, { integration: "your-browser", step: "poll" }), { node: "nod_a", profile: null }, "the connection's machine");
  const two = { ...one, profiles: [{ id: "p1", integration_id: "your-browser", node_id: "nod_a", slug: "edge", name: "Edge" }, { id: "p2", integration_id: "your-browser", node_id: "nod_b", slug: "chrome", name: "Chrome" }] };
  assert.equal(pairPrecondition(two, { integration: "your-browser", step: "revoke", browser_id: "x" }).refused, "name the profile of your-browser to set up");
  assert.deepEqual(pairPrecondition(two, { integration: "your-browser", step: "poll", profile: "p2" }), { node: "nod_b", profile: "p2" }, "the named profile's own machine");
  assert.match(pairPrecondition(two, { integration: "your-browser", step: "poll", profile: "p9" }).refused, /has no profile/);
  assert.equal(pairPrecondition(two, { integration: "your-browser", step: "revoke", profile: "p1" }, ["nod_a"]).refused, "Studio is away");
  const gone = { ...two, profiles: [{ id: "p3", integration_id: "your-browser", node_id: "nod_gone" }] };
  assert.equal(pairPrecondition(gone, { integration: "your-browser", step: "revoke", profile: "p3" }).refused, "nod_gone is away", "a machine the hub no longer knows");
});

test("revoking one of two browsers names its profile; Disconnect revokes each by its own", async () => {
  const record = { connections: { "your-browser": "nod_a" }, profiles: [{ id: "p1", integration_id: "your-browser", node_id: "nod_a" }, { id: "p2", integration_id: "your-browser", node_id: "nod_b" }], nodes: { nod_a: "Studio", nod_b: "Mac mini" } };
  globalThis.__wire.answers["integration.extension_pair"] = hubLike(record);
  const r = await A.removeProfile("your-browser", { id: "p2", node_id: "nod_b", fields: { browser_id: "chrome-1" } }, { pair: true });
  assert.deepEqual(r, { ok: true, left: false, away: false });
  assert.deepEqual(names(), ["integration.extension_pair", "integration.profile_secret_clear", "integration.profile_remove"]);
  globalThis.__wire.sent = [];
  const d = await A.disconnectAll("your-browser", "icn_1", [{ id: "p1", node_id: "nod_a", fields: { browser_id: "edge-1" } }, { id: "p2", node_id: "nod_b", fields: { browser_id: "chrome-1" } }], { pair: true });
  assert.equal(d.ok, true, d.reason);
  const revokes = globalThis.__wire.sent.filter((x) => x.name === "integration.extension_pair").map((x) => x.args);
  assert.deepEqual(revokes, [{ integration: "your-browser", step: "revoke", profile: "p1", browser_id: "edge-1" }, { integration: "your-browser", step: "revoke", profile: "p2", browser_id: "chrome-1" }]);
  // A profile bound to no browser has nothing of its own to revoke: an unnamed revoke would take every browser's.
  globalThis.__wire.sent = [];
  await A.removeProfile("your-browser", { id: "p1", node_id: "nod_a", fields: {} }, { pair: true });
  assert.ok(!names().includes("integration.extension_pair"));
});

test("a browser on a machine that is away or gone is still removed and disconnected: left, and said so (N2 f)", async () => {
  const record = { connections: { "your-browser": "nod_a" }, profiles: [{ id: "p1", integration_id: "your-browser", node_id: "nod_a" }, { id: "p3", integration_id: "your-browser", node_id: "nod_gone" }], nodes: { nod_a: "Studio" } };
  globalThis.__wire.answers["integration.extension_pair"] = hubLike(record, ["nod_a"]);
  globalThis.__wire.answers["integration.profile_secret_clear"] = (a) => (a.node_id === "nod_a" || a.node_id === "nod_gone" ? { ok: false, reason: `${a.node_id} is away` } : { ok: true, output: { ok: true } });
  const r = await A.removeProfile("your-browser", { id: "p3", node_id: "nod_gone", fields: { browser_id: "old-1" } }, { pair: true });
  assert.deepEqual(r, { ok: true, left: true, away: true });
  assert.ok(names().includes("integration.profile_remove"), "the row goes all the same");
  globalThis.__wire.sent = [];
  const d = await A.disconnectAll("your-browser", "icn_1", [{ id: "p1", node_id: "nod_a", fields: { browser_id: "edge-1" } }], { pair: true });
  assert.deepEqual(d, { ok: true, left: true, away: true });
  assert.ok(names().includes("integration.disconnect"));
  // Any other refusal still stops it: the pairing may be live.
  globalThis.__wire.answers["integration.extension_pair"] = { ok: false, reason: "the helper could not revoke it" };
  globalThis.__wire.sent = [];
  const no = await A.removeProfile("your-browser", { id: "p1", node_id: "nod_a", fields: { browser_id: "edge-1" } }, { pair: true });
  assert.equal(no.ok, false);
  assert.ok(!names().includes("integration.profile_remove"));
});

test("the setup names the profile on every step, and makes the connection and the profile before the tool or a poll (N1, N2)", () => {
  const s = source("settings/integrations/ExtensionPairSetup.tsx");
  // Every step and read the sheet sends: named, by the profile `named()` holds (the one paired again, or the new one).
  const steps = [...s.matchAll(/pairStep\(e\.id, "(\w+)", \{([^\n]*)\}\)/g)];
  // Revoked twice over: when it is called off, and a pairing left behind before a link is made.
  assert.deepEqual(steps.map((m) => m[1]).sort(), ["open_store", "revoke", "revoke", "start", "test"]);
  for (const [all, step] of steps) assert.match(all, step === "revoke" ? /\.\.\.mine\b/ : /\.\.\.named\(\)/, `names its profile: ${all}`);
  // Steps that wait on each other all name the profile as it was when the first was sent.
  assert.match(s, /const mine = named\(\);\n\s*const args = \{ remove_helper: toolAdded, \.\.\.mine \};/);
  assert.equal([...s.matchAll(/const mine = named\(\);/g)].length, 2);
  assert.equal([...s.matchAll(/pairStep\(/g)].length, steps.length + 1, "and no step but these and the cancel");
  assert.match(s, /pairStep\(e\.id, "cancel", args\)/);
  assert.match(s, /const named = \(\): \{ profile\?: string \} => \(pid \? \{ profile: pid \} : \{\}\);/);
  assert.match(s, /let pid = again\?\.id \?\? "";/, "pair again names the browser's own profile");
  assert.match(s, /const a = await pairPoll\(e\.id, pid \|\| undefined\);/);
  // Before the first step: unnamed only where the hub can tell the machine (no profile, the connection on it).
  assert.match(s, /if \(onHost\) return pairPoll\(e\.id, onHost\.id\);\n\s*return !mine\.length && x\.conn\(\)\?\.default_node_id === x\.host\(\) \? pairPoll\(e\.id\) : null;/);
  // "Continue": the connection, then the profile on the chosen machine, then the tool, then the poll.
  const go = s.slice(s.indexOf("const start = async () => {"), s.indexOf("const back = () => {"));
  const order = ["await x.connection()", "await x.profile({ name: freeName(store()?.name ?? label, taken), node: x.host(), fields: {} })", "pid = p.id;", "await x.whileInstalling(tool, () => install(e.id, x.host()))", "void poll();"].map((w) => go.indexOf(w));
  assert.ok(order.every((i) => i >= 0), `each step is there: ${order}`);
  assert.deepEqual([...order].sort((a, b) => a - b), order, "in that order");
  // "Connect": the profile bound, not made.
  const connect = s.slice(s.indexOf("const connectIt = async () => {"), s.indexOf("// A link that ran out"));
  assert.doesNotMatch(connect, /x\.profile\(/);
  assert.match(connect, /profileUpdate\(\{ profile: pid, account_label: account, fields: boundFields\(/);
  // The page's liveness poll and test: once for each profile, named.
  const d = source("settings/integrations/Detail.tsx");
  assert.match(d, /for \(const p of props\.profiles\) void pairPoll\(props\.entry\.id, p\.id\);/);
  assert.match(d, /pairStep\(props\.entry\.id, "test", \{ profile: p\.id, \.\.\.\(id \? \{ browser_id: id \} : \{\}\) \}\)/);
  assert.doesNotMatch(d, /pairPoll\(props\.entry\.id\)|pairStep\(props\.entry\.id, "test"\)/, "never unnamed");
  assert.match(source("settings/integrations/Profile.tsx"), /pairPoll\(props\.entry\.id, props\.p\.id\)/);
  // Revoke always names the profile.
  assert.match(source("settings/integrations/api.ts"), /pairStep\(integration, "revoke", \{ profile: p\.id, browser_id: browser \}\)/);
});

test("pairStep and pairPoll put the profile on the wire, and the stand-in refuses every unnamed step with two browsers", async () => {
  const record = { connections: { "your-browser": "nod_a" }, profiles: [{ id: "p1", integration_id: "your-browser", node_id: "nod_a" }, { id: "p2", integration_id: "your-browser", node_id: "nod_a" }], nodes: { nod_a: "Studio" } };
  globalThis.__wire.answers["integration.extension_pair"] = hubLike(record);
  for (const step of ["open_store", "start", "test", "cancel"]) {
    A.dropPairLink();
    assert.equal((await A.pairStep("your-browser", step, { profile: "p2", browser: "chrome" })).ok, true, step);
    assert.equal((await A.pairStep("your-browser", step, { browser: "chrome" })).reason, "name the profile of your-browser to set up", `${step} unnamed`);
  }
  assert.equal((await A.pairPoll("your-browser", "p1")).ok, true);
  assert.equal((await A.pairPoll("your-browser")).ok, false);
  const sentArgs = globalThis.__wire.sent.filter((x) => x.name === "integration.extension_pair" && x.args.profile).map((x) => x.args.profile);
  assert.ok(sentArgs.length >= 5 && sentArgs.every((p) => p === "p1" || p === "p2"));
});

test("a second Copy link copies the link this screen holds, without asking for a new one", async () => {
  let n = 0;
  globalThis.__wire.answers["integration.extension_pair"] = () => ({ ok: true, output: { kind: "sign_in_link", link: `secret-${++n}`, lapses_at: Date.now() + 60_000 } });
  const writes = [];
  Object.defineProperty(globalThis, "navigator", { value: { clipboard: { writeText: async (t) => void writes.push(t) } }, configurable: true });
  const first = await A.pairStep("your-browser", "start", { browser: "chrome" });
  assert.equal(first.linkWaiting, true);
  assert.equal(await A.copyPairLink(), true);
  const again = await A.pairStep("your-browser", "start", { browser: "chrome" });
  assert.equal(again.linkWaiting, true);
  assert.equal(await A.copyPairLink(), true);
  assert.deepEqual(writes, ["secret-1", "secret-1"], "the same link, copied twice; the hub made one");
  assert.equal(globalThis.__wire.sent.filter((x) => x.name === "integration.extension_pair").length, 1);
  A.dropPairLink();
  assert.equal(await A.copyPairLink(), false, "dropped with the sheet");
});

// ------------------------------------------------------------------ the rest of the wire

test("the host-proof readers never throw where the app gives none", () => {
  assert.equal(A.hereMachine(), "");
  assert.equal(A.hostProofOffered(), false);
  globalThis.__pillHere = () => {
    throw new Error("no");
  };
  assert.equal(A.hereMachine(), "");
  delete globalThis.__pillHere;
});

test("this machine's host proof goes to this machine's own hub alone, and only for the steps that need it", async () => {
  const HERE = "nod_01M9WRB5Z3M5EAWVSR3GH9H04N";
  let asked = 0;
  globalThis.__pillHere = () => HERE;
  globalThis.__pillHostProof = async () => (asked++, "f".repeat(64));
  const sentProof = () => globalThis.__wire.sent.filter((x) => x.name === "integration.extension_pair").map((x) => x.args.host_proof);
  try {
    // Connected to this machine's hub: its workspace's own node is this machine.
    globalThis.__wire.rows.workspace = [{ kind: "workspace", local_node: HERE }];
    assert.equal(await A.hubIsHereSoon(), true);
    assert.equal(A.hubIsHere(), true);
    for (const step of ["start", "open_store"]) {
      globalThis.__wire.sent = [];
      await A.pairStep("your-browser", step, { browser: "chrome" });
      assert.deepEqual(sentProof(), ["f".repeat(64)], step);
    }
    // A step that does not need the machine never asks for it.
    for (const step of ["test", "revoke", "cancel"]) {
      globalThis.__wire.sent = [];
      const before = asked;
      await A.pairStep("your-browser", step, { browser_id: "chrome-1" });
      assert.deepEqual(sentProof(), [undefined], step);
      assert.equal(asked, before, `${step} never reads the proof`);
    }
    // Connected to another hub (the desktop page pointed elsewhere), or to one whose workspace names no node or has no
    // row at all: the proof is never read, never sent; the hub there turns the step away and the sheet says to finish on
    // the machine. (A workspace not loaded yet is the P1-1 cases below.)
    for (const rows of [[{ kind: "workspace", local_node: "nod_7ZZZZZZZZZZZZZZZZZZZZZZZZZ" }], [{ kind: "workspace" }], []]) {
      globalThis.__wire.rows.workspace = rows;
      globalThis.__wire.sent = [];
      const before = asked;
      assert.equal(A.hubIsHere(), false, JSON.stringify(rows));
      await A.pairStep("your-browser", "start", { browser: "chrome" });
      assert.deepEqual(sentProof(), [undefined], JSON.stringify(rows));
      assert.equal(asked, before, "the proof is not even read");
    }
    // A page that cannot say which machine it is on (a browser): never here, whatever the hub's node.
    delete globalThis.__pillHere;
    globalThis.__wire.rows.workspace = [{ kind: "workspace", local_node: "" }];
    assert.equal(A.hubIsHere(), false, "no machine and no node are not the same machine");
    globalThis.__wire.rows.workspace = [{ kind: "workspace", local_node: HERE }];
    assert.equal(A.hubIsHere(), false);
  } finally {
    delete globalThis.__pillHere;
    delete globalThis.__pillHostProof;
  }
});

test("P1-1: the first start or open_store after the page loads waits for the workspace, then carries the proof", async () => {
  const HERE = "nod_01M9WRB5Z3M5EAWVSR3GH9H04N";
  let asked = 0;
  globalThis.__pillHere = () => HERE;
  globalThis.__pillHostProof = async () => (asked++, "f".repeat(64));
  globalThis.__wire.rows.workspace = [{ kind: "workspace", local_node: HERE }];
  try {
    // A fresh page: its workspace list is made by the first ask, and reads empty until a microtask has passed.
    const F = await load("settings/integrations/api", STUBS);
    assert.equal(F.hubIsHere(), false, "the first read is never a guess: not loaded yet");
    assert.equal(await F.hubIsHereSoon(), true, "once loaded, this machine's own hub");
    for (const step of ["start", "open_store"]) {
      // The step is the very first ask of a fresh page (a load, or the watchdog's reload).
      const G = await load("settings/integrations/api", STUBS);
      globalThis.__wire.sent = [];
      const before = asked;
      assert.equal((await G.pairStep("your-browser", step, { profile: "p1", browser: "chrome" })).ok, true, step);
      const sent = globalThis.__wire.sent.filter((x) => x.name === "integration.extension_pair");
      assert.equal(sent.length, 1, step);
      assert.equal(sent[0].args.host_proof, "f".repeat(64), `${step}: the first click carries the proof`);
      assert.equal(asked, before + 1, step);
    }
  } finally {
    delete globalThis.__pillHere;
    delete globalThis.__pillHostProof;
  }
});

test("P1-1: a workspace still not loaded after the bound, or another hub's, gets no proof (fail closed)", async () => {
  const HERE = "nod_01M9WRB5Z3M5EAWVSR3GH9H04N";
  let asked = 0;
  globalThis.__pillHere = () => HERE;
  globalThis.__pillHostProof = async () => (asked++, "f".repeat(64));
  const proofs = () => globalThis.__wire.sent.filter((x) => x.name === "integration.extension_pair").map((x) => x.args.host_proof);
  try {
    assert.equal(A.HUB_HERE_WAIT_MS, 2_000, "a step waits about 2 s at most");
    // Never loaded, though its rows already name this machine: the step waits out the bound, then goes without it.
    globalThis.__wire.rows.workspace = [{ kind: "workspace", local_node: HERE }];
    globalThis.__wire.unloaded.workspace = true;
    for (const step of ["start", "open_store"]) {
      const F = await load("settings/integrations/api", STUBS);
      F.setHubHereWait(40);
      globalThis.__wire.sent = [];
      const t0 = Date.now();
      await F.pairStep("your-browser", step, { profile: "p1", browser: "chrome" });
      const took = Date.now() - t0;
      assert.ok(took >= 35 && took < 1_000, `${step}: waited the bound, no longer (${took} ms)`);
      assert.deepEqual(proofs(), [undefined], `${step}: no proof sent`);
      assert.equal(asked, 0, `${step}: the proof is not even read`);
      assert.equal(F.hubIsHere(), false);
    }
    // Loaded, but the workspace's own node is another machine (the page is connected to another hub): no proof, and
    // no wait past the load.
    globalThis.__wire.unloaded = {};
    for (const rows of [[{ kind: "workspace", local_node: "nod_7ZZZZZZZZZZZZZZZZZZZZZZZZZ" }], [{ kind: "workspace" }], []]) {
      const F = await load("settings/integrations/api", STUBS);
      globalThis.__wire.rows.workspace = rows;
      globalThis.__wire.sent = [];
      const t0 = Date.now();
      await F.pairStep("your-browser", "start", { profile: "p1", browser: "chrome" });
      assert.ok(Date.now() - t0 < 1_000, `answered once loaded: ${JSON.stringify(rows)}`);
      assert.deepEqual(proofs(), [undefined], JSON.stringify(rows));
      assert.equal(asked, 0, "the proof is not even read");
    }
  } finally {
    delete globalThis.__pillHere;
    delete globalThis.__pillHostProof;
  }
});

test("P1-1: a page that cannot say which machine it is on never waits, even for a workspace that never loads", async () => {
  delete globalThis.__pillHere;
  globalThis.__wire.rows.workspace = [{ kind: "workspace", local_node: "nod_01M9WRB5Z3M5EAWVSR3GH9H04N" }];
  globalThis.__wire.unloaded.workspace = true;
  const F = await load("settings/integrations/api", STUBS);
  F.setHubHereWait(2_000);
  const t0 = performance.now();
  assert.equal(await F.hubIsHereSoon(), false);
  assert.ok(performance.now() - t0 < 200, `answered at once, not after the bound (${performance.now() - t0} ms)`);
});

test("P1-1: a workspace that loads part way through the wait is answered then, not at the bound", async () => {
  const HERE = "nod_01M9WRB5Z3M5EAWVSR3GH9H04N";
  globalThis.__pillHere = () => HERE;
  try {
    globalThis.__wire.rows.workspace = [{ kind: "workspace", local_node: HERE }];
    globalThis.__wire.unloaded.workspace = true;
    const F = await load("settings/integrations/api", STUBS);
    F.setHubHereWait(2_000);
    setTimeout(() => void (globalThis.__wire.unloaded = {}), 60);
    const t0 = performance.now();
    assert.equal(await F.hubIsHereSoon(), true, "this machine's own hub, once its workspace came");
    const took = performance.now() - t0;
    assert.ok(took >= 50 && took < 1_000, `waited for the load, not the 2 s bound (${took} ms)`);
  } finally {
    delete globalThis.__pillHere;
  }
});

test("P1-1: the wait is monotonic: a wall clock set forward or back mid-wait neither cuts it short nor stretches it", async () => {
  const HERE = "nod_01M9WRB5Z3M5EAWVSR3GH9H04N";
  const realNow = Date.now;
  globalThis.__pillHere = () => HERE;
  try {
    globalThis.__wire.rows.workspace = [{ kind: "workspace", local_node: HERE }];
    globalThis.__wire.unloaded.workspace = true;
    for (const jump of [60_000, -60_000]) {
      const F = await load("settings/integrations/api", STUBS);
      F.setHubHereWait(150);
      // Part way through the wait the wall clock jumps; a wait that read Date.now would end at once (forward) or run on
      // a minute (back).
      setTimeout(() => void (Date.now = () => realNow() + jump), 20);
      const t0 = performance.now();
      assert.equal(await F.hubIsHereSoon(), false, `${jump}: never loaded, so not here`);
      const took = performance.now() - t0;
      Date.now = realNow;
      assert.ok(took >= 130 && took < 1_000, `${jump}: waited the bound by the monotonic clock (${took} ms)`);
    }
  } finally {
    Date.now = realNow;
    globalThis.__wire.unloaded = {};
    delete globalThis.__pillHere;
  }
});

test("built-in icons: no Wave B surface draws an integration's icon.svg as an image, so none loses currentColor in Ink", () => {
  // The roster ships no icon, and no screen draws one through <img> or a data: address. A monochrome icon drawn later
  // goes through CSS mask-image (or inline SVG) in currentColor: this pin fails the day an <img> slips in.
  const files = ["Area.tsx", "Detail.tsx", "Profile.tsx", "SetupSheet.tsx", "SetupKinds.tsx", "SetupFields.tsx", "ExtensionPairSetup.tsx", "ThreadSuggestCard.tsx", "AccessRequestCard.tsx", "AddPlugin.tsx", "PluginDetail.tsx", "parts.tsx"];
  for (const f of files) assert.doesNotMatch(source(`settings/integrations/${f}`), /<img\b|data:image\/svg/, f);
  assert.doesNotMatch(source("settings/integrations/roster.gen.ts"), /"icon":/);
});

test("an access request is answered by the hub's own decision words", () => {
  assert.match(source("settings/integrations/types.ts"), /export type AccessDecision = "grant_to_project" \| "allow_once" \| "deny";/);
  for (const f of ["AccessRequestCard.tsx", "api.ts"]) assert.doesNotMatch(source(`settings/integrations/${f}`), /decision: "(grant|once)"/, f);
});

// ------------------------------------------------------------------ #19563: the catalog's word on each machine, kept fresh

// The browser's Solid, so effects run (Node's export is the server build); the line and the health are signals here.
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");

/** A fresh `api.ts` whose catalog reads are held until the test answers them, one by one, in any order. */
async function liveCatalog() {
  globalThis.__wire.sent = [];
  const solid = await import(SOLID);
  const [link, setLink] = solid.createSignal(0, { ownedWrite: true });
  const [health, setHealth] = solid.createSignal(null, { ownedWrite: true });
  globalThis.__wire.link = link;
  globalThis.__wire.health = health;
  const out = [];
  // Each read answered as the hub does: `only: "node_capabilities"` with that alone, else the whole catalog (`raw`: as given).
  globalThis.__wire.answers["integration.catalog"] = (args = {}) =>
    new Promise((ok, no) => out.push({ args, ok: (caps) => ok(args.only ? { only: args.only, node_capabilities: caps } : { entries: [], node_capabilities: caps }), raw: (v) => ok(v), no: () => no(new Error("the line dropped")) }));
  const [F, H] = await loadMany(["settings/integrations/api", "shell/hubSwitch"], {
    ...STUBS,
    "solid-js": `import { createEffect, createMemo, createSignal, untrack } from ${JSON.stringify(SOLID)};`,
    "../shared": `import { createRoot } from ${JSON.stringify(SOLID)}; const shared = (f) => { let v; let made = false; return () => (made ? v : ((made = true), (v = createRoot(() => f())))); };`,
  });
  const settle = async () => {
    for (let i = 0; i < 10; i++) {
      solid.flush();
      await new Promise((r) => setTimeout(r, 0));
    }
  };
  const reads = () => globalThis.__wire.sent.filter((x) => x.name === "integration.catalog").length;
  const asked = () => globalThis.__wire.sent.filter((x) => x.name === "integration.catalog").map((x) => (x.args?.only ? "caps" : "full"));
  const up = (nodes) => setHealth({ places: Object.entries(nodes).map(([id, on]) => ({ kind: "node", id, up: on })) });
  return { F, out, settle, reads, asked, bump: () => setLink((n) => n + 1), up, hubSwitched: H.hubSwitched };
}
const caps = (online, sandboxes) => ({ nod_mac: { sandboxes_integrations: sandboxes, online, os: "macos", profiles_v2: true } });

const sentOnly = () => globalThis.__wire.sent.filter((x) => x.name === "integration.catalog").map((x) => x.args?.only ?? "full");
const pluginsOf = (...ids) => ({ only: "plugins", plugins: ids.map((id) => ({ id, name: id, state: "ok" })) });

test("the plugins alone: one read, never the whole catalog, asked again on each new line until the catalog is shown", async () => {
  const c = await liveCatalog();
  const sent = sentOnly;
  const mine = { id: "com.example.mine", name: "Mine", state: "ok" };
  const rows = c.F.usePluginsAlone();
  c.F.usePluginsAlone();
  await c.settle();
  assert.deepEqual(sent(), ["plugins"], "one for any number of lines");
  assert.deepEqual(rows(), []);
  c.out[0].no();
  await c.settle();
  c.bump();
  await c.settle();
  assert.deepEqual(sent(), ["plugins", "plugins"], "one that failed is asked again on a new line");
  c.out[1].raw({ only: "plugins", plugins: [mine] });
  await c.settle();
  assert.deepEqual(rows().map((p) => p.id), [mine.id]);
  c.F.usePluginsAlone();
  await c.settle();
  assert.equal(sent().length, 2, "kept");
  c.bump();
  await c.settle();
  assert.deepEqual(sent(), ["plugins", "plugins", "plugins"], "asked again on a new line: one may have been added meanwhile");
  assert.deepEqual(rows().map((p) => p.id), [mine.id], "the last answer shown until then");
  c.out[2].no();
  await c.settle();
  assert.deepEqual(rows().map((p) => p.id), [mine.id], "and after a read that failed");
  // The whole catalog, once a screen wants it, is asked in full all the same, and is newer.
  c.F.useCatalog();
  await c.settle();
  assert.deepEqual(sent(), ["plugins", "plugins", "plugins", "full"]);
  c.out[3].raw({ entries: [], plugins: [mine, { ...mine, id: "com.example.next" }], node_capabilities: {} });
  await c.settle();
  assert.equal(rows().length, 2);
  c.bump();
  await c.settle();
  assert.equal(sent().filter((only) => only === "plugins").length, 3, "the catalog says them from here");
});

test("the plugins alone: a read never answered holds no later line up, and its late answer is dropped", async () => {
  const c = await liveCatalog();
  const rows = c.F.usePluginsAlone();
  await c.settle();
  c.bump();
  await c.settle();
  assert.deepEqual(sentOnly(), ["plugins", "plugins"], "the first still out");
  // The older one fails: the newer is still out, so a screen opened now asks nothing more.
  c.bump();
  await c.settle();
  c.out[0].no();
  await c.settle();
  c.F.usePluginsAlone();
  await c.settle();
  assert.equal(sentOnly().length, 3);
  c.out[2].raw(pluginsOf("com.example.new"));
  await c.settle();
  c.out[1].raw(pluginsOf("com.example.old"));
  await c.settle();
  assert.deepEqual(rows().map((p) => p.id), ["com.example.new"], "an older answer never replaces a newer one");
});

test("the plugins alone: another hub's are forgotten on a switch, one still on its way included, and read on its line", async () => {
  const c = await liveCatalog();
  const rows = c.F.usePluginsAlone();
  await c.settle();
  c.out[0].raw(pluginsOf("com.example.first"));
  await c.settle();
  c.bump();
  await c.settle();
  assert.equal(rows().length, 1);
  c.hubSwitched();
  await c.settle();
  assert.deepEqual(rows(), [], "none of the last hub's");
  c.out[1].raw(pluginsOf("com.example.first"));
  await c.settle();
  assert.deepEqual(rows(), [], "nor by an answer that was on its way");
  c.bump();
  await c.settle();
  assert.equal(sentOnly().length, 3);
  c.out[2].raw(pluginsOf("com.example.second"));
  await c.settle();
  assert.deepEqual(rows().map((p) => p.id), ["com.example.second"]);
  // Said on a line already open: a screen that opens asks it.
  c.hubSwitched();
  await c.settle();
  c.F.usePluginsAlone();
  await c.settle();
  assert.equal(sentOnly().length, 4);
});

test("the plugins alone, of a hub from before: its whole answer's are read, and nothing asked once the catalog is shown", async () => {
  const c = await liveCatalog();
  const rows = c.F.usePluginsAlone();
  await c.settle();
  c.out[0].raw({ entries: [], plugins: [{ id: "com.example.mine", name: "Mine" }], node_capabilities: {} });
  await c.settle();
  assert.equal(rows().length, 1);
  const d = await liveCatalog();
  d.F.useCatalog();
  await d.settle();
  d.out[0].raw({ entries: [], plugins: [], node_capabilities: {} });
  await d.settle();
  d.F.usePluginsAlone();
  await d.settle();
  assert.equal(d.reads(), 1);
});

test("#19563: a failed catalog read is never kept: the next load asks again, and so does a new line", async () => {
  const c = await liveCatalog();
  c.F.useCatalog();
  c.F.useCatalog();
  await c.settle();
  assert.equal(c.reads(), 1, "one read for any number of screens");
  c.out[0].no();
  await c.settle();
  assert.equal(c.F.nodeCapabilities("nod_mac"), undefined, "nothing heard: never a 'cannot'");
  // A screen opened again asks again (before, `asked` stayed true and nothing ever did).
  c.F.useCatalog();
  await c.settle();
  assert.equal(c.reads(), 2);
  c.out[1].no();
  await c.settle();
  // The line opens again (a hub restart): read again with no screen asking.
  c.bump();
  await c.settle();
  assert.equal(c.reads(), 3);
  c.out[2].ok(caps(true, true));
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true);
  c.F.useCatalog();
  await c.settle();
  assert.equal(c.reads(), 3, "read and kept: a screen opened again asks nothing");
});

test("#54672: a hub's word on Telegram's sign-in in the app is followed as its welcome comes and goes", async () => {
  const solid = await import(SOLID);
  const [status, setStatus] = solid.createSignal(null, { ownedWrite: true });
  globalThis.__wire.status = status;
  try {
    const c = await liveCatalog();
    const entries = c.F.useCatalog();
    const seen = [];
    solid.createRoot(() => solid.createEffect(() => (entries().find((e) => e.id === "telegram").setup.providers ?? []).map((w) => w.id).join(), (ways) => void seen.push(ways)));
    await c.settle();
    const auth = BUNDLED_MANIFESTS.find((m) => m.folder === "telegram").auth;
    c.out[0].raw({ entries: [{ id: "telegram", manifest_id: "dev.pill.telegram", name: "Telegram", summary_line: "x", category: "everyday_personal", is_builtin: true, runtime: { mode: "stdio_mcp" }, auth }], node_capabilities: {} });
    await c.settle();
    setStatus({ features: ["app_version"] });
    await c.settle();
    assert.deepEqual([...new Set(seen)], [""], "one way in, until the hub says it offers more");
    setStatus({ features: ["app_version", "feat:telegram_in_app_login"] });
    await c.settle();
    assert.equal(seen.at(-1), "telegram_login,session_string");
    const drawn = entries();
    setStatus({ features: ["feat:telegram_in_app_login"], caughtUp: true });
    await c.settle();
    assert.equal(entries(), drawn, "the catalog is not built again on each beat of the status");
    // Another hub, one from before it.
    setStatus({ features: ["app_version"] });
    await c.settle();
    assert.equal(seen.at(-1), "");
  } finally {
    delete globalThis.__wire.status;
  }
});

test("#19563: a new line reads each machine's word again (false -> true); nothing is read before any screen asks", async () => {
  const c = await liveCatalog();
  c.bump();
  await c.settle();
  assert.equal(c.reads(), 0, "no screen has asked: the line alone reads nothing");
  c.F.usePlugins();
  await c.settle();
  c.out[0].ok(caps(true, false));
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), false);
  assert.equal(c.F.hostBlocked(c.F.nodeCapabilities("nod_mac"), true), "cannot");
  c.bump();
  await c.settle();
  assert.equal(c.reads(), 2);
  c.out[1].ok(caps(true, true));
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true, "fresh without a reload");
});

test("#19563/#19691 m1: a machine coming up reads the catalog again, never in a loop while the hub still says offline", async () => {
  const c = await liveCatalog();
  c.up({ nod_mac: false });
  c.F.useCatalog();
  await c.settle();
  c.out[0].ok(caps(false, false));
  await c.settle();
  assert.equal(c.F.hostBlocked(c.F.nodeCapabilities("nod_mac"), false), "offline");
  assert.equal(c.reads(), 1, "down and said offline: nothing to read again");
  // It comes up: one read.
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 2);
  // The hub still says offline (its hello not in yet): no read on that answer's own turn; the next beat asks once
  // more (m1), once per answer, at most three times a line.
  c.out[1].ok(caps(false, false));
  await c.settle();
  assert.equal(c.reads(), 2, "never on the answer's own turn");
  c.up({ nod_mac: true });
  await c.settle();
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 3, "one more on a later beat, once for that answer");
  for (let i = 2; i <= 4; i++) {
    c.out[i].ok(caps(false, false));
    await c.settle();
    c.up({ nod_mac: true });
    await c.settle();
  }
  assert.equal(c.reads(), 5, "three times a line, then rest: no spin");
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 5);
  // The next line asks once more.
  c.bump();
  await c.settle();
  assert.equal(c.reads(), 6);
  c.out[5].ok(caps(true, true));
  await c.settle();
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 6, "online: nothing more to ask");
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true);
  // Down, then up again: one read.
  c.up({ nod_mac: false });
  await c.settle();
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 7);
});

test("#19563/#19691 m1: a machine up all along that the catalog says nothing of is asked about a bounded number of times a line", async () => {
  const c = await liveCatalog();
  c.up({ nod_mac: true });
  c.F.useCatalog();
  await c.settle();
  assert.equal(c.reads(), 1, "nothing heard yet: the first read covers it");
  c.out[0].ok({});
  await c.settle();
  assert.equal(c.reads(), 2, "up, and the answer says nothing of it: once more");
  c.out[1].ok({});
  await c.settle();
  assert.equal(c.reads(), 2, "never on the answer's own turn");
  for (let i = 2; i <= 4; i++) {
    c.up({ nod_mac: true });
    await c.settle();
    assert.equal(c.reads(), i + 1, "once more on a later beat");
    c.out[i].ok({});
    await c.settle();
  }
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 5, "never more than three more on the same line");
});

test("#19563: reloads coalesce into one more read, and an older answer never replaces a newer one", async () => {
  const c = await liveCatalog();
  c.F.useCatalog();
  await c.settle();
  // Three reloads while the first is out: one more read once it ends, not three.
  c.F.reloadCatalog();
  c.F.reloadCatalog();
  c.F.reloadCatalog();
  await c.settle();
  assert.equal(c.reads(), 1, "one out at a time");
  c.out[0].ok(caps(true, false));
  await c.settle();
  assert.equal(c.reads(), 2, "exactly one follow-up");
  c.out[1].ok(caps(true, true));
  await c.settle();
  assert.equal(c.reads(), 2);
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true);
  // A new line asks again at once, past the read still out on the old line; the old answer, come late, is dropped.
  c.F.reloadCatalog();
  await c.settle();
  c.bump();
  await c.settle();
  assert.equal(c.reads(), 4);
  c.out[3].ok(caps(true, true));
  await c.settle();
  c.out[2].ok(caps(false, false));
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true, "the old line's late answer never wins");
  assert.equal(c.F.nodeCapabilities("nod_mac").online, true);
  // The old line's read ending changes nothing: the next reload is one read, at once.
  c.F.reloadCatalog();
  await c.settle();
  assert.equal(c.reads(), 5);
});

test("#19563: why a machine is shut, in order: away, then not heard, then its own no", () => {
  const on = { sandboxes_integrations: false, profiles_v2: true, custom_plugins: false, os: "macos", online: true };
  assert.equal(A.hostBlocked(undefined, undefined), "unknown");
  assert.equal(A.hostBlocked(undefined, true), "unknown", "connected, but the catalog has not said");
  assert.equal(A.hostBlocked(undefined, false), "offline");
  assert.equal(A.hostBlocked({ ...on, online: false }, true), "offline", "the hub's word that it is away");
  assert.equal(A.hostBlocked(on, false), "offline", "the health's word that it is away");
  assert.equal(A.hostBlocked(on, true), "cannot", "up, and it said no");
  assert.equal(A.hostBlocked(on, undefined), "cannot");
});

// ------------------------------------------------------------------ #19691: the catalog's freshness, residuals

const plugin = { id: "my-tool", name: "My tool", type: "cli", state: "ok" };
const awsEntry = { id: "aws", manifest_id: "dev.pill.aws", name: "AWS", summary_line: "Hub's own line", is_builtin: true };

test("#19691 N2: once the whole catalog is shown, a new line and a machine coming up ask each machine's word alone", async () => {
  const c = await liveCatalog();
  c.up({ nod_mac: false });
  c.F.useCatalog();
  const plugins = c.F.usePlugins();
  await c.settle();
  c.out[0].raw({ entries: [awsEntry], plugins: [plugin], node_capabilities: caps(false, false) });
  await c.settle();
  const aws = () => c.F.useCatalog()().find((e) => e.id === "aws");
  assert.equal(aws().line, "Hub's own line");
  // The machine comes up, then the line opens again: each machine's word alone, never every manifest again.
  c.up({ nod_mac: true });
  await c.settle();
  c.out[1].ok(caps(true, false));
  await c.settle();
  c.bump();
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "caps", "caps"]);
  assert.deepEqual(c.out[1].args, { only: "node_capabilities" });
  c.out[2].ok(caps(true, true));
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true, "the machine's word, fresh");
  assert.equal(aws().line, "Hub's own line", "the manifests kept");
  assert.deepEqual(plugins().map((p) => p.id), ["my-tool"], "the plugins kept");
  // A plugin added or approved still reads the whole catalog.
  c.F.reloadCatalog();
  await c.settle();
  assert.deepEqual(c.asked().at(-1), "full");
});

test("#19691 N2: a hub from before answers a machine's read in full, and that is taken whole", async () => {
  const c = await liveCatalog();
  c.F.useCatalog();
  const plugins = c.F.usePlugins();
  await c.settle();
  c.out[0].raw({ entries: [], plugins: [], node_capabilities: caps(true, false) });
  await c.settle();
  c.bump();
  await c.settle();
  assert.deepEqual(c.out[1].args, { only: "node_capabilities" });
  c.out[1].raw({ entries: [awsEntry], plugins: [plugin], node_capabilities: caps(true, true) });
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true);
  assert.deepEqual(plugins().map((p) => p.id), ["my-tool"], "the whole answer is kept whole");
});

test("#19691 P2-1: a whole read still out when the line opens again makes the line's read whole too", async () => {
  const c = await liveCatalog();
  c.F.useCatalog();
  const plugins = c.F.usePlugins();
  await c.settle();
  c.out[0].ok(caps(true, false));
  await c.settle();
  // A plugin is added (a whole read out), then the line opens again: that whole read is owed, so the line's is whole.
  c.F.reloadCatalog();
  await c.settle();
  c.bump();
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "full", "full"]);
  c.out[2].raw({ entries: [], plugins: [plugin], node_capabilities: caps(true, true) });
  await c.settle();
  c.out[1].raw({ entries: [], plugins: [], node_capabilities: caps(false, false) });
  await c.settle();
  assert.deepEqual(plugins().map((p) => p.id), ["my-tool"], "the newer plugins are shown");
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true, "the old line's late answer never wins");
  assert.equal(c.F.nodeCapabilities("nod_mac").online, true);
  // Nothing owed: the next line asks each machine's word alone.
  c.bump();
  await c.settle();
  assert.equal(c.asked().at(-1), "caps");
});

test("#19691 P2-1: a whole read lost with the line is read in full on the next line", async () => {
  const c = await liveCatalog();
  c.F.useCatalog();
  const plugins = c.F.usePlugins();
  await c.settle();
  c.out[0].raw({ entries: [], plugins: [], node_capabilities: caps(true, true) });
  await c.settle();
  // A plugin is added; the line drops before the hub answers (every read out on it fails), then opens again.
  c.F.reloadCatalog();
  await c.settle();
  c.out[1].no();
  await c.settle();
  c.bump();
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "full", "full"], "before: full, full, caps, and the plugin stayed missing");
  c.out[2].raw({ entries: [], plugins: [plugin], node_capabilities: caps(true, true) });
  await c.settle();
  assert.deepEqual(plugins().map((p) => p.id), ["my-tool"]);
});

test("#19691 P2-1: a whole read lost is asked again by the next screen that loads the catalog", async () => {
  const c = await liveCatalog();
  c.F.useCatalog();
  await c.settle();
  c.out[0].ok(caps(true, true));
  await c.settle();
  c.F.reloadCatalog();
  await c.settle();
  c.out[1].no();
  await c.settle();
  assert.equal(c.reads(), 2);
  c.F.useCatalog();
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "full", "full"], "a remount heals it");
  c.out[2].ok(caps(true, true));
  await c.settle();
  c.F.useCatalog();
  await c.settle();
  assert.equal(c.reads(), 3, "and once shown, a screen asks nothing");
});

test("#19691 P2-1: a refused whole read is followed in full, even where a machine's read was asked for meanwhile", async () => {
  const c = await liveCatalog();
  c.up({ nod_mac: false });
  c.F.useCatalog();
  const plugins = c.F.usePlugins();
  await c.settle();
  c.out[0].raw({ entries: [], plugins: [], node_capabilities: caps(false, false) });
  await c.settle();
  c.F.reloadCatalog();
  await c.settle();
  // The machine comes up while that whole read is out: one more read, queued.
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 2);
  c.out[1].no();
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "full", "full"], "the follow-up is whole, never a machine's word alone");
  c.out[2].raw({ entries: [], plugins: [plugin], node_capabilities: caps(true, true) });
  await c.settle();
  assert.deepEqual(plugins().map((p) => p.id), ["my-tool"]);
});

test("#19691 P2-1: a whole read waiting behind a machine's read is never dropped by a new line", async () => {
  const c = await liveCatalog();
  c.F.useCatalog();
  await c.settle();
  c.out[0].ok(caps(true, true));
  await c.settle();
  c.bump();
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "caps"]);
  // A plugin is added while the machine's read is out (a whole read waits), then the line opens again.
  c.F.reloadCatalog();
  await c.settle();
  c.bump();
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "caps", "full"], "the waiting whole read goes, at once");
  c.out[2].ok(caps(true, true));
  await c.settle();
  c.out[1].ok(caps(true, true));
  await c.settle();
  assert.equal(c.reads(), 3, "nothing more waits");
});

test("#19691 m4: an answer the hub says is each machine's word alone never replaces the catalog, whatever else it carries", async () => {
  const c = await liveCatalog();
  c.F.useCatalog();
  const plugins = c.F.usePlugins();
  await c.settle();
  c.out[0].raw({ entries: [awsEntry], plugins: [plugin], node_capabilities: caps(true, false) });
  await c.settle();
  c.bump();
  await c.settle();
  c.out[1].raw({ only: "node_capabilities", plugins: [], node_capabilities: caps(true, true) });
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true);
  assert.deepEqual(plugins().map((p) => p.id), ["my-tool"], "the plugins kept");
  assert.equal(c.F.useCatalog()().find((e) => e.id === "aws").line, "Hub's own line", "the manifests kept");
});

test("#19691 N2: reloads asked while a machine's read is out are one whole read after it", async () => {
  const c = await liveCatalog();
  c.up({ nod_mac: false });
  c.F.useCatalog();
  await c.settle();
  c.out[0].ok(caps(false, false));
  await c.settle();
  c.up({ nod_mac: true });
  await c.settle();
  c.F.reloadCatalog();
  c.F.reloadCatalog();
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "caps"]);
  c.out[1].ok(caps(true, true));
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "caps", "full"], "the follow-up keeps the whole read asked for");
});

test("#19691 M1: a machine's read that fails is asked again on the next health beat, a bounded number of times a line", async () => {
  const c = await liveCatalog();
  c.up({ nod_mac: true });
  c.F.useCatalog();
  await c.settle();
  c.out[0].ok(caps(false, false));
  await c.settle();
  assert.equal(c.reads(), 2, "up, and the hub says offline: once more");
  // That read fails: before, the machine stayed "offline" until the next line. Now each beat asks again, three times.
  for (let i = 1; i <= 4; i++) {
    c.out[i].no();
    await c.settle();
    c.up({ nod_mac: true });
    await c.settle();
  }
  assert.equal(c.reads(), 5, "three more reads on this line, then rest");
  c.out[4].no();
  await c.settle();
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 5, "never a storm");
  // A new line counts again, and an answer ends it.
  c.bump();
  await c.settle();
  assert.equal(c.reads(), 6);
  c.out[5].ok(caps(true, true));
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true);
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 6);
});

test("#19691 M1: a machine come up whose read fails is asked about again, never left offline", async () => {
  const c = await liveCatalog();
  c.up({ nod_mac: false });
  c.F.useCatalog();
  await c.settle();
  c.out[0].ok(caps(false, false));
  await c.settle();
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 2);
  c.out[1].no();
  await c.settle();
  c.up({ nod_mac: true });
  await c.settle();
  assert.equal(c.reads(), 3, "asked again on the next beat");
  c.out[2].ok(caps(true, true));
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true);
});

test("#19691 M2: an answer that cannot be read never keeps a read out", async () => {
  const c = await liveCatalog();
  c.F.useCatalog();
  await c.settle();
  c.F.reloadCatalog();
  await c.settle();
  assert.equal(c.reads(), 1);
  c.out[0].raw({ get entries() { throw new Error("not the shape"); }, node_capabilities: {} });
  await c.settle();
  assert.equal(c.reads(), 2, "the reload asked for meanwhile still goes");
  c.out[1].ok(caps(true, true));
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true);
  c.F.reloadCatalog();
  await c.settle();
  assert.equal(c.reads(), 3, "and the next is one read, at once: nothing latched");
});

test("#19691 M3: a machine is not called offline before the workspace's health has come", () => {
  const n = { id: "nod_mac", name: "Mac mini", os: "macos" };
  const cold = A.machineOf(n, [], "", false);
  assert.equal(cold.heard, false);
  assert.equal(A.hostConnected(cold), undefined);
  assert.equal(A.hostBlocked(undefined, A.hostConnected(cold)), "unknown", "not heard: never 'offline'");
  const warm = A.machineOf(n, [], "");
  assert.equal("heard" in warm, false);
  assert.equal(A.hostBlocked(undefined, A.hostConnected(warm)), "offline", "heard, and not up");
  const up = A.machineOf(n, [{ kind: "node", id: "nod_mac", up: true }], "");
  assert.equal(A.hostConnected(up), true);
  assert.equal(A.hostConnected(undefined), undefined, "a machine not listed");
});

test("r1 (Review 2 #22465): a machine's read queued behind a whole read that lands stays a machine's read", async () => {
  const c = await liveCatalog();
  c.up({ nod_mac: false });
  c.F.useCatalog();
  await c.settle();
  c.out[0].ok(caps(false, false));
  await c.settle();
  c.F.reloadCatalog();
  await c.settle();
  // The machine comes up while that whole read is out: a machine's read, queued.
  c.up({ nod_mac: true });
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "full"]);
  c.out[1].ok(caps(true, false));
  await c.settle();
  assert.deepEqual(c.asked(), ["full", "full", "caps"], "before: a third whole read, though the whole catalog had just come");
  c.out[2].ok(caps(true, true));
  await c.settle();
  assert.equal(c.F.sandboxesIntegrations("nod_mac"), true);
  assert.equal(c.reads(), 3);
});

test("r2 (Review 2 #22465): a whole read that keeps failing is asked again by screens a bounded number of times a line", async () => {
  const c = await liveCatalog();
  c.F.useCatalog();
  await c.settle();
  c.out[0].no();
  await c.settle();
  // A screen drawn again on each health beat loads the catalog each time: three more reads on this line, then rest.
  for (let i = 0; i < 6; i++) {
    c.F.useCatalog();
    await c.settle();
    c.out[c.out.length - 1].no();
    await c.settle();
  }
  assert.equal(c.reads(), 4, "never once a beat");
  // A new line counts again.
  c.bump();
  await c.settle();
  assert.equal(c.reads(), 5);
  c.out[4].no();
  await c.settle();
  c.F.useCatalog();
  await c.settle();
  assert.equal(c.reads(), 6);
  // A whole answer shown gives the count back: a later failure is asked again by the next screen.
  c.out[5].ok(caps(true, true));
  await c.settle();
  c.F.useCatalog();
  await c.settle();
  assert.equal(c.reads(), 6, "shown: nothing to ask");
  c.F.reloadCatalog();
  await c.settle();
  c.out[6].no();
  await c.settle();
  c.F.useCatalog();
  await c.settle();
  assert.equal(c.reads(), 8);
});

test("#24889 n1: the catalog's read doc block is wrapped as its neighbors are (no line past 120 columns)", () => {
  const api = source("settings/integrations/api.ts");
  const at = api.indexOf(" * The catalog, read once it is first wanted");
  const block = api.slice(at, api.indexOf("const catalogState = shared(", at));
  assert.ok(at > 0 && block.length > 0);
  for (const line of block.split("\n")) assert.ok(line.length <= 120, `${line.length} columns: ${line.slice(0, 60)}…`);
});

// ------------------------------------------------------------------ sign-in with a pasted code: only where the hub offers it

test("Google Cloud and Firebase are listed where the hub offers their sign-in, and on an older hub with a key of its own", async () => {
  const solid = await import(SOLID);
  const [codes, setCodes] = solid.createSignal(false, { ownedWrite: true });
  const entry = (id, auth) => ({ id, manifest_id: `dev.pill.${id}`, name: id, summary_line: "x", category: "software_cloud", subcategory: "", is_builtin: true, official_remote_mcp: null, runtime: { mode: "cli" }, auth });
  const key = { flow: "api_key_guided", secrets: [{ name: "service_account_key", label: "Service account key file", kind: "file", env: "KEY_FILE" }], test_args: null };
  const hub = async (auth) => {
    const c = await liveCatalog();
    globalThis.__wire.codes = codes;
    const list = c.F.useCatalog();
    const flows = () => ["gcp", "firebase"].map((id) => list().find((e) => e.id === id)?.setup.flow ?? null);
    await c.settle();
    const cold = flows();
    c.out[0].raw({ entries: [...["gcp", "firebase"].map((id) => entry(id, auth)), awsEntry], plugins: [], node_capabilities: {} });
    await c.settle();
    assert.ok(list().some((e) => e.id === "aws"), "the rest of the catalog is there");
    return { c, cold, flows };
  };

  const now = await hub({ flow: "oauth_pkce" });
  assert.deepEqual([now.cold, now.flows()], [[null, null], [null, null]], "a Stable hub: neither, before its catalog comes or after");
  setCodes(true);
  await now.c.settle();
  assert.deepEqual(now.flows(), ["oauth_pkce", "oauth_pkce"], "a Redpill hub's welcome: both, with the same catalog");
  setCodes(false);
  await now.c.settle();
  assert.deepEqual(now.flows(), [null, null], "and gone with the next hub's");

  const older = await hub(key);
  assert.deepEqual([older.cold, older.flows()], [[null, null], ["api_key_guided", "api_key_guided"]], "a hub from before: its own key, once it says so");
});

// ------------------------------------------------------------------ itm_01MA86QCQHGGAMRJPJGMTV9AY8: pinned installs

test("the catalog's pinned installs are read as the hub says them, and nothing is read where it says none", () => {
  const raw = {
    entries: [],
    node_capabilities: {},
    pinned_installs: [
      { node: "nod_01ARZ3NDEKTSV4RRFFQ69G5FA1", integration_ids: ["dia"], plugin_id: "dev.pill.dia", pinned_version: "0.1.8", installed_version: "0.1.8", state: "current", failures: 0 },
      { node: "nod_01ARZ3NDEKTSV4RRFFQ69G5FA2", integration_ids: ["nextcloud-files", "nextcloud-talk"], plugin_id: "dev.pill.nextcloud", pinned_version: "2.0.0", state: "retrying", failures: 2, retry_in_secs: 118 },
      { node: "nod_01ARZ3NDEKTSV4RRFFQ69G5FA3", integration_ids: ["actionlint"], plugin_id: "dev.pill.actionlint", pinned_version: "1.7.7", state: "something-new", failures: -1, retry_in_secs: "soon" },
      { node: "", integration_ids: ["x"], plugin_id: "dev.pill.x", pinned_version: "1" },
      { node: "nod_01ARZ3NDEKTSV4RRFFQ69G5FA4", integration_ids: ["y"], plugin_id: "dev.pill.y" },
    ],
  };
  const got = A.readCatalogAnswer(raw).pinnedInstalls;
  assert.deepEqual(got, [
    { node: "nod_01ARZ3NDEKTSV4RRFFQ69G5FA1", integrationIds: ["dia"], pluginId: "dev.pill.dia", pinnedVersion: "0.1.8", installedVersion: "0.1.8", state: "current", failures: 0 },
    { node: "nod_01ARZ3NDEKTSV4RRFFQ69G5FA2", integrationIds: ["nextcloud-files", "nextcloud-talk"], pluginId: "dev.pill.nextcloud", pinnedVersion: "2.0.0", state: "retrying", failures: 2, retryInSecs: 118 },
    { node: "nod_01ARZ3NDEKTSV4RRFFQ69G5FA3", integrationIds: ["actionlint"], pluginId: "dev.pill.actionlint", pinnedVersion: "1.7.7", state: "pending", failures: 0 },
  ], "a row with no machine, folder or pin is dropped; a state not known reads as pending");
  // A hub that keeps none (its reconciler off) or is from before: nothing, never "none installed".
  assert.equal(A.readCatalogAnswer({ entries: [], node_capabilities: {} }).pinnedInstalls, undefined);
  assert.equal("pinnedInstalls" in A.readCatalogAnswer({ entries: [], node_capabilities: {} }), false);
  assert.deepEqual(A.readCatalogAnswer({ entries: [], node_capabilities: {}, pinned_installs: [] }).pinnedInstalls, []);
  assert.equal(A.readPinnedInstalls({ not: "a list" }), undefined);
});
