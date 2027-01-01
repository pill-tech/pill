// Integration health in the app (IH-2, waves/active #27220 / #29751): Inbox's sign-in part (`asks/ConnectPart.tsx` over
// `asks/connect.ts`) and Settings → Integrations' Health (`Detail.tsx`), Sign-in (`Profile.tsx`), the area's state
// (`catalog.ts`) and the calls they make (`api.ts`). No page: the pure parts are read from their sources (a `.tsx`
// module compiled with its JSX and its imports stood in for), `api.ts` with the hub's line stood in, and what the
// screens send and say is read from the source text.
//
// Pinned here: all seven `ProfileAuthState`s said as one of three states with the reason beside it, `missing_binary` and `unreachable` never as
// signed in or connected (P2-6); Last checked and the last error as structured rows; Test connection on every runtime,
// a hosted server's naming no machine; Assistant auto re-sign-in as the member's standing rule
// (`integration.auto_reauth:<id>`), turned on by `rule.add` and off by `rule.remove`; a sign-in part's action, Not now,
// the record's own answer (`through: "integration_health"`) and the parts from before the integrations.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { FEATURES_STUB, load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
/** A file's source without its comments. */
const code = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import is `stub` but those named in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__ihu_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`)
    .replace(/^export\s+\{[^}]*\}\s+from\s+["'][^"']+["'];?\s*$/gm, "");
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-ihu-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const C = await load("settings/integrations/catalog");
const T = await load("settings/integrations/types");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const byId = (id) => CAT.find((e) => e.id === id);
const plain = { plainWords: (r, f) => r || f };
const A = await loadTsx("settings/integrations/AccessSheet", { "./catalog": C, "../../ui": { str }, "../../shell/refusals": plain });
// This screen's own tests count as checked (`lastTested`): none here, the record's word alone.
const D = await loadTsx("settings/integrations/Detail", { "./catalog": C, "../../ui": { str }, "./AccessSheet": A, "../../shell/refusals": plain, "./lastError": await load("settings/integrations/lastError"), "./api": { lastTested: (_i, r) => r ?? 0 } });
const P = await loadTsx("settings/integrations/Profile", { "./catalog": C, "../../ui": { str }, "./AccessSheet": A, "./Detail": D, "./lastError": await load("settings/integrations/lastError") });
const K = await load("asks/connect");

const STATES = ["ok", "expired", "locked", "permission_revoked", "unchecked", "missing_binary", "unreachable"];
const mac = (id, name, connected = true) => ({ id, name, os: "macOS", connected, hub: false, sandboxes: false, screen: true });
const conn = (o = {}) => ({ id: "ico_1", integration_id: "github", default_node_id: "n1", ...o });
const prof = (o = {}) => ({ id: "ipr_1", integration_id: "github", name: "Work", slug: "work", capability_tier: "standard", ...o });

// ------------------------------------------------------------------ the seven states (P2-6)

test("every ProfileAuthState has one word and one tone; only ok is ever signed in", () => {
  assert.deepEqual([...T.PROFILE_AUTH_STATES].sort(), [...STATES].sort(), "the record's seven, no more");
  const types = source("settings/integrations/types.ts");
  for (const s of STATES) assert.ok(types.includes(`"${s}"`), `types.ts names ${s}`);
  assert.deepEqual(
    STATES.map((s) => [s, C.AUTH_STATE_WORD[s], C.authTone(s)]),
    [
      ["ok", "Signed in", "ok"],
      ["expired", "Signed out", "fault"],
      ["locked", "Locked", "quiet"],
      ["permission_revoked", "Not allowed", "fault"],
      ["unchecked", "Unchecked", "quiet"],
      ["missing_binary", "Not installed", "fault"],
      ["unreachable", "Unreachable", "quiet"],
    ],
  );
  assert.equal(C.authStateOf({}), "ok", "a row from before the checks");
  assert.equal(C.authStateOf({ auth_state: "a_state_from_later" }), "unchecked", "a word this client does not know is never signed in");
  assert.deepEqual(STATES.filter(C.authUsable), ["ok", "unreachable"], "the record's usable()");
  for (const s of STATES) assert.doesNotMatch(C.AUTH_STATE_WORD[s], /[·•.]/, "a word, never a sentence or a mid-dot");
});

test("the integration's state: missing_binary and unreachable are never Connected", () => {
  const gh = byId("github");
  const at = (s, extra = {}) => C.health(gh, conn(), [prof({ auth_state: s, ...extra })], [mac("n1", "Studio")]);
  assert.equal(at("ok").word, "Connected");
  assert.deepEqual(pick(at("missing_binary")), { word: "Needs attention", fault: true, status: "Not installed" });
  assert.deepEqual(pick(at("unreachable")), { word: "Disconnected", fault: false, status: "Unreachable" });
  assert.deepEqual(pick(at("unchecked")), { word: "Disconnected", fault: false, status: "Unchecked" });
  assert.deepEqual(STATES.map((s) => [s, at(s).word]), [["ok", "Connected"], ["expired", "Needs attention"], ["locked", "Disconnected"], ["permission_revoked", "Needs attention"], ["unchecked", "Disconnected"], ["missing_binary", "Needs attention"], ["unreachable", "Disconnected"]]);
  // Unchecked is not ready yet, nor a vault nothing here can unlock; Unreachable is still usable (`authUsable`).
  assert.deepEqual(STATES.filter((s) => at(s).notYet), ["locked", "unchecked"]);
  assert.equal(at("expired").status, "Signed out");
  assert.equal(at("permission_revoked").status, "Not allowed");
  assert.equal(at("locked").status, "Locked");
  for (const s of STATES.filter((x) => x !== "ok")) assert.notEqual(at(s).word, "Connected", s);
  // The worst first: a fault before a quiet state, whichever profile holds it.
  const two = C.health(gh, conn(), [prof({ auth_state: "unreachable" }), prof({ id: "ipr_2", name: "Home", auth_state: "missing_binary" })], [mac("n1", "Studio")]);
  assert.deepEqual([two.word, two.status, two.fault, two.why], ["Needs attention", "Not installed", true, "Home"], "the profile named, never a sentence");
  // A fault counts toward the sidebar's waiting; a quiet state does not.
  assert.deepEqual(C.areaSays([at("missing_binary"), at("unreachable")]), { waits: 1, says: "Needs attention" });
});
const pick = (h) => ({ word: h.word, fault: h.fault, status: h.status });

test("a profile's row and its Sign-in say one of the three states, and why beside it", () => {
  const gh = byId("github");
  const rows = STATES.map((s) => [s, D.profileState(gh, conn(), prof({ auth_state: s }), [mac("n1", "Studio")])]);
  assert.deepEqual(Object.fromEntries(rows.map(([s, v]) => [s, [v.word, v.fault, v.detail]])), {
    ok: ["Standard", false, undefined],
    expired: ["Needs attention", true, "Signed out"],
    locked: ["Disconnected", false, "Locked"],
    permission_revoked: ["Needs attention", true, "Not allowed"],
    unchecked: ["Disconnected", false, "Unchecked"],
    missing_binary: ["Needs attention", true, "Not installed"],
    unreachable: ["Disconnected", false, "Unreachable"],
  });
  const sign = Object.fromEntries(STATES.map((s) => [s, P.signInState(gh, conn(), prof({ auth_state: s }), [mac("n1", "Studio")])]));
  assert.deepEqual(Object.fromEntries(STATES.map((s) => [s, [sign[s].word, sign[s].why, sign[s].fault]])), {
    ok: ["Connected", "", false],
    expired: ["Needs attention", "Signed out", true],
    locked: ["Disconnected", "Locked. Pill cannot unlock it from here yet.", false],
    permission_revoked: ["Needs attention", "Not allowed", true],
    unchecked: ["Disconnected", "Unchecked", false],
    missing_binary: ["Needs attention", "Not installed", true],
    unreachable: ["Disconnected", "Unreachable", false],
  });
  for (const s of ["missing_binary", "unreachable"]) assert.equal(sign[s].fix, undefined, `${s}: Test connection is its way on, not a sign-in`);
  // Unchecked (a setup left before it finished): its sign-in is offered, as the integration's Health offers it, with
  // Test connection kept on its Status row (Review 1 note 5).
  assert.deepEqual(sign.unchecked, { word: "Disconnected", why: "Unchecked", fault: false, fix: "Sign in" });
  assert.match(source("settings/integrations/Profile.tsx"), /const testToo = \(\) => authStateOf\(props\.p\) === "unchecked" && !!s\(\)\.fix && !pair\(\);/);
  // One whose way signs in to nothing has no sign-in to offer.
  assert.equal(P.signInState({ auth: "none", tier: "open_source_cli" }, conn(), prof({ auth_state: "unchecked" }), [mac("n1", "Studio")]).fix, undefined);
  assert.equal(sign.missing_binary.fault, true);
  assert.equal(sign.unreachable.fault, false);
  assert.equal(sign.expired.fix, "Sign in again");
  assert.equal(sign.permission_revoked.fix, "Allow again");
});

// ------------------------------------------------------------------ Last checked, Last error, Test connection

test("Last checked: the newest of a test and a passing check, or Not yet", () => {
  const now = Date.UTC(2026, 11, 19, 12);
  assert.equal(C.checkedAt({}), 0);
  assert.equal(C.checkedAt({ last_tested_at: 5, health_last_ok_at: 9 }), 9);
  assert.equal(C.checkedSays(0, now), "Not yet");
  assert.equal(C.checkedSays(now - 30_000, now), "Just now");
  assert.equal(C.checkedSays(now - 4 * 60_000, now), "4 min ago");
  assert.equal(C.checkedSays(now - 26 * 3_600_000, now), "1 d ago");
  assert.equal(C.checkedSays(now - 7 * 86_400_000, now), "12 Dec", "from a week on, the date");
  assert.equal(C.checkedSays(now - 365 * 86_400_000, now), "19 Dec 2025");
  for (const at of [-1, Number.NaN, Infinity]) assert.equal(C.checkedSays(at, now), "Not yet", String(at));
  assert.equal(D.lastCheckedOf("github-nothing-tested", conn({ last_tested_at: undefined }), [prof({ health_last_ok_at: now - 2 * 3_600_000 })], now), "2 h ago");
  assert.equal(D.lastCheckedOf("github-nothing-tested", conn({ last_tested_at: undefined }), [prof()], now), "Not yet");
});

test("Last error: short, one line, named by its profile where there are several", () => {
  assert.equal(C.healthError({}), "");
  assert.equal(C.healthError({ last_health_error: "  HTTP 503\n  from api.example.com  " }), "HTTP 503 from api.example.com");
  const long = C.healthError({ last_health_error: "x".repeat(400) });
  assert.equal(long.length, C.HEALTH_ERROR_MOST);
  assert.ok(long.endsWith("\u2026"));
  assert.equal(D.lastErrorOf([prof()]), null, "no error, no row");
  assert.deepEqual(D.lastErrorOf([prof({ auth_state: "missing_binary", last_health_error: "gh: not found" })]), { name: "Last error", text: "gh: not found", details: "" });
  const two = [prof({ auth_state: "unreachable", last_health_error: "timeout" }), prof({ id: "ipr_2", name: "Home", auth_state: "expired", last_health_error: "HTTP 401 Unauthorized" })];
  assert.deepEqual(D.lastErrorOf(two), { name: "Last error: Home", text: "HTTP 401 Unauthorized", details: "" }, "the worst state's error first");
  // Wave 2C: a tool's terminal hint is never the line, and what it said in full is under Details.
  const hinted = D.lastErrorOf([prof({ auth_state: "expired", last_health_error: "You are not logged into any GitHub hosts. To log in, run: gh auth login" })]);
  assert.equal(hinted.text, "You are not logged into any GitHub hosts");
  assert.match(hinted.details, /gh auth login/);
  assert.equal(C.healthError({ last_health_error: "To get started with GitHub CLI, please run:  gh auth login" }), C.HEALTH_ERROR_FALLBACK(), "nothing plain left: said as a failed check");
});

test("Last error never shows the node's raw HTTP body, docs link, ids or code (itm_01MAD0VGE81JJTW3RSH5FKSFTF)", () => {
  const t401 = 'its test failed: gh: Bad credentials (HTTP 401) {"message":"Bad credentials","documentation_url":"https://docs.github.com/rest","status":"401"}';
  const p = prof({ auth_state: "expired", last_health_error: t401 });
  assert.equal(C.healthError(p), "gh: Bad credentials (HTTP 401)");
  // The row's line stays plain; the body the tool printed after it is Details' alone (Wave 2C).
  const { details, ...row } = D.lastErrorOf([p]);
  assert.deepEqual(row, { name: "Last error", text: "gh: Bad credentials (HTTP 401)" });
  assert.match(details, /documentation_url/);
  // A docs link outside the JSON is taken off too; a lead-in with only JSON after it is never left dangling.
  assert.equal(C.healthError({ last_health_error: "its test failed: gh: Bad credentials (HTTP 401) https://docs.github.com/rest" }), "gh: Bad credentials (HTTP 401)");
  assert.equal(C.healthError({ last_health_error: 'its test failed: gh: {"message":"Bad credentials"}' }), C.HEALTH_ERROR_FALLBACK());
  // A tool's own test timeout is said as the tool's, never as the hub out of reach.
  assert.equal(C.healthError({ last_health_error: "its test timed out after 30s" }), "Check timed out after 30s");
  // Nothing plain left: the row still says the check failed, and the profile is still the failing one.
  for (const raw of ['{"message":"Bad credentials"}', "pill_node::integrations::probe failed", "failed for ipr_01JQ4ZK3G5M8N2P6R9S7T1V3W5"]) {
    assert.equal(C.healthError({ last_health_error: raw }), C.HEALTH_ERROR_FALLBACK(), raw);
    assert.equal(D.lastErrorOf([prof({ auth_state: "expired", last_health_error: raw })])?.text, "Check did not pass", raw);
  }
  // Every Last error row reads it through healthError: Health, Sign-in and Inbox's sign-in part.
  assert.match(source("settings/integrations/Detail.tsx"), /lastErrorSays\(healthError\(p\), /);
  assert.match(source("settings/integrations/Profile.tsx"), /const err = \(\) => \(errorSaysMore\(props\.p\) \? healthError\(props\.p\) : ""\);/);
  assert.match(source("asks/ConnectPart.tsx"), /const err = p \? healthError\(p\) : "";/);
});

test("Test connection's toast: passed, the profiles that failed, or the hub's reason", () => {
  const a = prof();
  const b = prof({ id: "ipr_2", name: "Home" });
  assert.deepEqual(D.testedSays([a], []), { text: "Test passed", fault: false });
  assert.deepEqual(D.testedSays([a], [{ profile: a, reason: "gh auth login" }]), { text: "gh auth login", fault: true });
  assert.deepEqual(D.testedSays([a], [{ profile: a, reason: "" }]), { text: "Test failed", fault: true });
  assert.deepEqual(D.testedSays([a, b], [{ profile: b, reason: "x" }]), { text: "Test failed: Home", fault: true });
});

test("Health's action: the fix where there is one, else Test connection on every runtime", () => {
  const detail = code("settings/integrations/Detail.tsx");
  const health = detail.slice(detail.indexOf("function HealthSection("), detail.indexOf("function AutoReauthSwitch("));
  assert.ok(health.includes('label: "Test connection"'), "Test connection");
  assert.ok(health.includes("testProfiles(props.entry, props.k, tried)"), "through api.ts");
  assert.ok(health.includes('<LRow name="Last checked"'), "Last checked row");
  assert.ok(health.includes("lastErrorOf(props.profiles, line())"), "Last error row, beside the line under Status");
  assert.ok(!/tier\s*===\s*"remote"/.test(health), "no runtime is left out, a hosted server's included");
  const profile = code("settings/integrations/Profile.tsx");
  const signIn = profile.slice(profile.indexOf("function SignIn("), profile.indexOf("function CanDo("));
  assert.ok(signIn.includes('label: "Test connection"') && signIn.includes("testProfiles(props.entry, props.k, [props.p])"));
  assert.ok(signIn.includes('<LRow name="Last checked"') && signIn.includes('name="Last error"'));
  assert.equal(C.hostedByHub({ tier: "remote" }), true, "an Official Remote MCP");
  assert.equal(C.hostedByHub({ tier: "plugin", raw: { runtime: { mode: "remote_mcp" } } }), true, "a plugin of a hosted server");
  assert.equal(C.hostedByHub({ tier: "open", raw: { runtime: { mode: "cli" } } }), false);
});

// ------------------------------------------------------------------ api.ts: what goes to the hub

/** `api.ts` with the hub's line stood in: every command it sends is kept in `sent`, answered by `answers`. */
async function api() {
  const sent = [];
  const answers = {};
  globalThis.__ihApi = { sent, answers };
  const stubs = {
    ...FEATURES_STUB,
    "../../sync": `const send = (n, a) => { globalThis.__ihApi.sent.push([n, a]); const r = globalThis.__ihApi.answers[n]; return { answer: Promise.resolve(typeof r === "function" ? r(a) : (r ?? { ok: true, output: { ok: true } })) }; };
const read = () => Promise.reject(new Error("no hub")); const link = () => 0; const hubTakesSignInCodes = () => true; const useHealth = () => () => null; const useRow = () => () => null; const useRows = () => () => []; const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });`,
    "../shared": "const shared = (f) => { let v; return () => (v ??= f()); };",
    "../../files/stream": 'const directOrigin = () => "";',
    "@pill/sync": "const keptOffDevice = () => true;",
  };
  const mod = await load("settings/integrations/api", stubs);
  return { mod, sent, answers };
}

/** An active standing approval for `gate`, for the workspace, as the record keeps one; `more` changes any of it. */
const standing = (id, gate, more = {}, limits = {}) => ({ id, state: "active", scope: { kind: "workspace" }, kind: { kind: "standing", standing: { gate, limits } }, ...more });

test("Assistant auto re-sign-in: rule.add with the member's standing approval; Off removes every approval for it (P2-2)", async () => {
  const { mod, sent, answers } = await api();
  const uber = { id: "uber", name: "Uber" };
  assert.equal((await mod.setAutoReauth(uber, true, [])).ok, true);
  assert.deepEqual(sent.pop(), [
    "rule.add",
    {
      scope: { kind: "workspace" },
      text: "My assistant may sign Uber in again.",
      kind: { kind: "standing", standing: { gate: "integration.auto_reauth:uber", limits: {}, per_thing: false, never: [], notice_after_use: true } },
      private: false,
    },
  ]);
  const rules = [
    standing("rul_1", "integration.auto_reauth:uber"),
    standing("rul_2", "integration.auto_reauth:uber:work"),
    standing("rul_3", "integration.auto_reauth:uber", { state: "removed" }),
    standing("rul_4", "outside"),
    standing("rul_5", "integration.auto_reauth:uberx"),
    standing("rul_6", "integration.auto_reauth:uber", { scope: { kind: "project", project: "prj_1" } }),
  ];
  assert.equal((await mod.setAutoReauth(uber, true, rules)).ok, true);
  assert.equal(sent.length, 0, "on for all of it already: nothing sent");
  assert.equal((await mod.setAutoReauth(uber, false, rules)).ok, true);
  assert.deepEqual(
    sent.splice(0),
    [
      ["rule.remove", { rule: "rul_1" }],
      ["rule.remove", { rule: "rul_2" }],
      ["rule.remove", { rule: "rul_6" }],
    ],
    "every active approval for it, a profile's and a project's too; never another integration's (uberx) or a removed one",
  );
  // On with a profile's approval alone adds the whole integration's.
  assert.equal((await mod.setAutoReauth(uber, true, [standing("rul_2", "integration.auto_reauth:uber:work")])).ok, true);
  assert.equal(sent.splice(0)[0][0], "rule.add");
  // M2: before the rules have come nothing is sent, so no second approval is ever added beside one already there.
  assert.deepEqual(await mod.setAutoReauth(uber, true, [], false), { ok: false, reason: "Still loading" });
  assert.deepEqual(await mod.setAutoReauth(uber, false, rules, false), { ok: false, reason: "Still loading" });
  assert.equal(sent.length, 0, "nothing sent before the rules have come");
  answers["rule.add"] = { ok: false, reason: "members only" };
  assert.deepEqual(await mod.setAutoReauth(uber, true, []), { ok: false, reason: "members only" }, "a refusal comes back to the switch");
});

test("Assistant auto re-sign-in: eligible flows, the gate, and where a profile stands", () => {
  assert.equal(C.autoReauthEligible({ auth: "browser_session" }), true);
  assert.equal(C.autoReauthEligible({ auth: "device_code" }), true);
  for (const auth of ["oauth_pkce", "qr_code", "local_permission", "remote_mcp_oauth", "api_key_guided", "extension_pair", "session_vault", "none"]) assert.equal(C.autoReauthEligible({ auth }), false, auth);
  assert.equal(C.autoReauthGate("uber"), "integration.auto_reauth:uber");
  assert.equal(C.autoReauthGate("uber", "work"), "integration.auto_reauth:uber:work");
  const rule = (gate, more, limits) => standing("rul", gate, more, limits);
  assert.equal(C.autoReauthOf([], "uber", "work"), "off");
  assert.equal(C.autoReauthOf([rule("integration.auto_reauth:uber")], "uber", "work"), "integration");
  assert.equal(C.autoReauthOf([rule("integration.auto_reauth:uber:work")], "uber", "work"), "profile");
  assert.equal(C.autoReauthOf([rule("integration.auto_reauth:uber:home")], "uber", "work"), "off");
  assert.equal(C.autoReauthOf([{ state: "active", scope: { kind: "workspace" }, kind: { kind: "way" }, text: "integration.auto_reauth:uber" }], "uber"), "off", "only a standing approval");
  // Only what the hub honours for the assistant counts (P2-2): for the workspace, for no role, not ended.
  const now = 1_000_000;
  assert.equal(C.autoReauthOf([rule("integration.auto_reauth:uber", { role: "rol_1" })], "uber", "work", now), "off", "a role's approval");
  assert.equal(C.autoReauthOf([rule("integration.auto_reauth:uber", { scope: { kind: "project", project: "prj_1" } })], "uber", "work", now), "off", "a project's approval");
  assert.equal(C.autoReauthOf([rule("integration.auto_reauth:uber", {}, { ends_at: now - 1 })], "uber", "work", now), "off", "an ended approval");
  assert.equal(C.autoReauthOf([rule("integration.auto_reauth:uber", {}, { ends_at: now + 60_000 })], "uber", "work", now), "integration", "one not ended yet");
  // The integration's page: all of it, some profiles alone, or off.
  assert.equal(C.autoReauthState([], "uber"), "off");
  assert.equal(C.autoReauthState([rule("integration.auto_reauth:uber")], "uber"), "all");
  assert.equal(C.autoReauthState([rule("integration.auto_reauth:uber:work")], "uber"), "some", "a profile's own approval never reads Off");
  assert.equal(C.autoReauthState([rule("integration.auto_reauth:uber:work"), rule("integration.auto_reauth:uber")], "uber"), "all");
  assert.equal(C.autoReauthState([rule("integration.auto_reauth:uberx")], "uber"), "off", "another integration's");
  assert.equal(C.autoReauthState([rule("integration.auto_reauth:uber:work", { role: "rol_1" })], "uber", now), "off");
  assert.equal(D.autoReauthLine("all"), "Workspace standing rule");
  assert.equal(D.autoReauthLine("some"), "Some profiles");
  assert.equal(D.autoReauthLine("off"), undefined);
  assert.deepEqual(P.autoReauthSays("integration"), { value: "On", line: "All profiles" });
  assert.deepEqual(P.autoReauthSays("profile"), { value: "On", line: "This profile" });
  assert.deepEqual(P.autoReauthSays("off"), { value: "Off" });
  // Drawn on the integration's page as the member's switch, on a profile's as a row that opens it.
  const detail = code("settings/integrations/Detail.tsx");
  assert.ok(detail.includes("<Show when={autoReauthEligible(props.entry)}>") && detail.includes("<AutoReauthSwitch entry={props.entry} />"));
  assert.ok(detail.includes("setAutoReauth(props.entry, v, rules.rows(), rules.loaded())"), "never before the rules have come (M2)");
  assert.ok(detail.includes("disabled={!rules.loaded()}"));
  assert.equal(D.AUTO_REAUTH.name, "Assistant auto re-sign-in");
});

test("Test connection: each profile on its machine; a hosted server's by the hub, naming no machine", async () => {
  const { mod, sent, answers } = await api();
  const local = { id: "github", tier: "open", raw: { runtime: { mode: "cli" } } };
  const hosted = { id: "notion", tier: "remote", raw: { runtime: { mode: "remote_mcp" } } };
  const plugin = { id: "my-docs", tier: "plugin", raw: { runtime: { mode: "remote_mcp" } } };
  assert.deepEqual(await mod.testProfiles(local, { default_node_id: "n1" }, [prof(), prof({ id: "ipr_2", node_id: "n2" })]), []);
  assert.deepEqual(sent.splice(0), [
    ["integration.profile_test", { integration_id: "github", profile_id: "ipr_1", node_id: "n1" }],
    ["integration.profile_test", { integration_id: "github", profile_id: "ipr_2", node_id: "n2" }],
  ]);
  await mod.testProfiles(hosted, { default_node_id: "n1" }, [prof({ integration_id: "notion" })]);
  await mod.testProfiles(plugin, undefined, [prof({ integration_id: "my-docs", node_id: "n3" })]);
  assert.deepEqual(sent.splice(0), [
    ["integration.profile_test", { integration_id: "notion", profile_id: "ipr_1" }],
    ["integration.profile_test", { integration_id: "my-docs", profile_id: "ipr_1" }],
  ]);
  answers["integration.profile_test"] = (a) => (a.profile_id === "ipr_2" ? { ok: true, output: { ok: false, error: "gh auth login" } } : { ok: true, output: { ok: true } });
  const failed = await mod.testProfiles(local, { default_node_id: "n1" }, [prof(), prof({ id: "ipr_2", name: "Home" })]);
  assert.deepEqual(failed.map((f) => [f.profile.name, f.reason]), [["Home", "gh auth login"]]);
});

test("M7: a profile counts as checked only where the hub ran its test, passed or not", async () => {
  const { mod } = await api();
  const read = mod.testedOf([
    { profile: "passed", answer: { ok: true, output: { kind: "integration_tested", ok: true } } },
    { profile: "failed", answer: { ok: true, output: { kind: "integration_tested", ok: false, error: "gh auth login" } } },
    { profile: "refused", answer: { ok: false, reason: "not allowed" } },
    { profile: "lost", answer: { ok: false, reason: "" } },
    { profile: "older hub", answer: { ok: true, output: { ok: true } } },
  ]);
  assert.deepEqual(read.ran, ["passed", "failed"], "a refusal, a lost line or an answer of no test checked nothing");
  assert.deepEqual(read.failed, [
    { profile: "failed", reason: "gh auth login" },
    { profile: "refused", reason: "not allowed" },
    { profile: "lost", reason: "" },
  ]);
  const apiSrc = code("settings/integrations/api.ts");
  assert.ok(apiSrc.includes("if (ran.length) noteTested(e.id, [], at, []);") && apiSrc.includes("for (const p of ran) noteTested("), "only what ran is stamped");
});

// ------------------------------------------------------------------ Inbox: the sign-in part

test("a sign-in part's target: a profile, a connection, or an account in words", () => {
  assert.deepEqual(K.connectTargetOf({ kind: "connect", integration_id: "uber", integration_profile: "ipr_1" }), { kind: "profile", integration: "uber", profile: "ipr_1" });
  assert.deepEqual(K.connectTargetOf({ kind: "connect", connection: "con_1", account: "work mail" }), { kind: "connection", connection: "con_1", account: "work mail" });
  assert.deepEqual(K.connectTargetOf({ kind: "connect", account: "work mail" }), { kind: "account", account: "work mail" });
  assert.deepEqual(K.connectTargetOf({ kind: "connect", integration_id: "uber" }), { kind: "account", account: "" }, "a profile needs both");
  assert.deepEqual(K.connectTargetOf(null), { kind: "account", account: "" });
});

test("its one action, in Settings' own words: sign, allow or pair again; open the integration; test; a connection's page", () => {
  const p = { kind: "profile", integration: "uber", profile: "ipr_1" };
  assert.equal(K.connectFix(p, "expired", "browser_session"), "Sign in again");
  assert.equal(K.connectFix(p, "unreachable", "device_code"), "Sign in again");
  assert.equal(K.connectFix(p, "expired", "session_vault"), "Sign in again", "a vault is signed in to again, never unlocked here");
  assert.equal(K.connectFix(p, "permission_revoked", "local_permission"), "Allow again");
  assert.equal(K.connectFix(p, "expired", "local_permission"), "Allow again", "M1: a machine's permission is always allowed again");
  assert.equal(K.connectFix(p, "missing_binary", "local_permission"), "Allow again", "a machine's own setup installs as it allows");
  assert.equal(K.connectFix(p, "permission_revoked", "oauth_pkce"), "Allow again");
  assert.equal(K.connectFix(p, "expired", "extension_pair"), "Pair again");
  // P2-3: a tool gone from its machine is installed again on the integration's page; signing in again skips the install.
  for (const auth of ["browser_session", "device_code", "oauth_pkce", "api_key_guided", "qr_code", "extension_pair", "providers", ""]) assert.equal(K.connectFix(p, "missing_binary", auth), "Open integration", auth);
  // M5: signed in by now, the test runs the passing check that answers the ask.
  for (const auth of ["browser_session", "local_permission", "extension_pair"]) assert.equal(K.connectFix(p, "ok", auth), "Test connection", auth);
  assert.equal(K.connectFix({ kind: "connection", connection: "con_1", account: "" }, "sign_in"), "Open connection");
  assert.equal(K.connectFix({ kind: "account", account: "x" }, ""), "", "nothing to open: Not now and words alone");
  assert.deepEqual(["Sign in again", "Allow again", "Pair again"].map(K.opensSheet), [true, true, true]);
  assert.deepEqual(["Open integration", "Test connection", "Open connection", ""].map(K.opensSheet), [false, false, false, false]);
  assert.deepEqual(["Allow again", "Pair again", "Sign in again", "Open integration", "Test connection", ""].map(K.connectHeading), ["Allow again", "Pair again", "Sign in again", "Set up again", "Test connection", "Sign in again"]);
  // Answered, by how it signs in alone, never by the state it is in since.
  assert.deepEqual(["browser_session", "api_key_guided", "local_permission", "extension_pair", ""].map((a) => K.answeredHeading(p, a)), ["Sign in again", "Sign in again", "Allow again", "Pair again", "Sign in again"]);
  assert.equal(K.answeredHeading({ kind: "connection", connection: "con_1", account: "" }), "Sign in again");
  assert.equal(K.answeredHeading({ kind: "account", account: "x" }), "Sign in again");
  // M1: the chip says what Settings says for how it signs in.
  assert.deepEqual(["local_permission", "extension_pair", "session_vault", "browser_session", ""].map((a) => C.stateWordFor(a, "expired")), ["Not allowed", "Not paired", "Signed out", "Signed out", "Signed out"]);
  assert.equal(C.stateWordFor("local_permission", "missing_binary"), "Not installed");
  const part = code("asks/ConnectPart.tsx");
  assert.ok(part.includes("openSetup({ integration: x.integration, again: x.profile })"), "signs in over the page it is on");
  assert.ok(part.includes("openIntegrations(x.integration, profile()?.slug || x.profile)"), "the integration's own page for its profile");
  assert.ok(part.includes("openIntegrations(x.connection)"), "a connection's own page");
});

test("Not now: one ask.answer of its own, no, with the revision read and the rewrite guard", () => {
  const part = code("asks/ConnectPart.tsx");
  // One `ask.answer` of its own, felt as it goes (`answerFelt`, #51394 n4).
  assert.ok(part.includes('answerFelt(ask, part, { kind: "no" }, expectRev(ask, part))'));
  assert.ok(part.includes("isRewrittenRefusal(reason)") && part.includes("refusedAsRewritten(ask, part, REWRITTEN())"));
  assert.ok(part.includes('if (props.beforeSend && !props.beforeSend(e, { kind: "no" })) return;'), "the ask's hold");
  assert.ok(part.includes('data-hold=""'), "a held key never repeats it");
});

test("the record's own answer: Signed in and Verified; Not now; words", () => {
  assert.deepEqual(K.connectAnswer({ value: { kind: "given" }, through: "integration_health" }), { word: "Signed in", verified: true, no: false });
  assert.deepEqual(K.connectAnswer({ value: { kind: "yes" }, through: "integration_health" }), { word: "Signed in", verified: true, no: false });
  assert.deepEqual(K.connectAnswer({ value: { kind: "given" }, through: "web" }), { word: "Signed in", verified: false, no: false });
  assert.deepEqual(K.connectAnswer({ value: { kind: "no" }, through: "web" }), { word: "Not now", verified: false, no: true });
  assert.equal(K.connectAnswer({ value: { kind: "text", text: "\n Use the shared mailbox.\nThanks" } }).word, "Use the shared mailbox.");
  assert.equal(K.connectAnswerLine({ value: { kind: "given" }, through: "integration_health" }), "Signed in, verified");
  assert.equal(K.HEALTH_THROUGH, "integration_health");
  // Answered in words, it reads as any answer in words does (the decision's own words).
  assert.equal(K.drawsAsConnect({ spec: { kind: "connect" } }), true);
  assert.equal(K.drawsAsConnect({ spec: { kind: "connect" }, answer: { value: { kind: "no" } } }), true);
  assert.equal(K.drawsAsConnect({ spec: { kind: "connect" }, answer: { value: { kind: "text", text: "x" } } }), false);
  assert.equal(K.drawsAsConnect({ spec: { kind: "approve" } }), false);
});

test("the scope it touches: names alone, never ids", () => {
  assert.deepEqual(K.affectedOf({ affected_scope: ["Personal", "Home", "Atlas"] }), ["Personal", "Home", "Atlas"]);
  assert.deepEqual(K.affectedOf({ scope: "Personal, Atlas" }), ["Personal", "Atlas"]);
  assert.deepEqual(K.affectedOf({ affected_scope: ["prj_01M97EWDP5QCEZDEZM20FGYDE0", "Atlas"] }), ["Atlas"]);
  assert.deepEqual(K.affectedOf({}), []);
});

test("wired where every other part of its own is: the ask's page, a card, the row, the heading", () => {
  const view = code("asks/AskView.tsx");
  assert.ok(view.includes("when={!drawsAsConnect(p())}") && view.includes("<ConnectPart ask={ask()!} part={p()} heading={false} live={partLive(p())} beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />"));
  // P2-1: the part brings its own host once its action is pressed; the ask's page mounts none of its own.
  assert.equal((view.match(/<SetupHost \/>/g) ?? []).length, 0, "no host of the page's own");
  const part = code("asks/ConnectPart.tsx");
  assert.ok(part.includes("<Show when={hosting()}>") && part.includes("<SetupHost />") && part.includes("setHosting(true);"), "a host of the part's own once pressed");
  const card = code("asks/AskCard.tsx");
  assert.ok(card.includes("when={!drawsAsConnect(props.part) || props.pending}") && card.includes("<ConnectPart ask={props.askRow ?? { id: props.ask }} part={props.part} inline heading={false} live={props.live} ensureActive={props.ensureActive} trail={props.trail?.()} />"));
  assert.ok(card.includes('s === "connect"') && card.includes("connectAnswerLine(p.answer)"));
  const rows = code("asks/rowAnswer.ts");
  assert.ok(rows.includes('export const CONNECT_ROW = (): string => "Account";') && rows.includes('if (k === "connect") return CONNECT_ROW();'));
  assert.ok(code("asks/NeedsYou.tsx").includes("r.why === CONNECT_ROW()") && code("asks/MobileInbox.tsx").includes("why() === CONNECT_ROW()"));
  const q = code("asks/Questions.tsx");
  assert.ok(q.includes('"Sign in again"') && q.includes("`Sign in to ${str(s.account)}`"), "a legacy account keeps its own heading");
});

test("the surface's own rules: no mid-dot, no status dot, no prose for a state, every hub call through api.ts", () => {
  for (const f of ["asks/ConnectPart.tsx", "asks/connect.ts", "design/connect-part.css"]) {
    const text = source(f);
    assert.doesNotMatch(text, /[·•]|&middot;/, `${f}: no mid-dot`);
    assert.doesNotMatch(text, /class="[^"]*dot/, `${f}: no status dot`);
    assert.doesNotMatch(text, /Needs you|webhook|\bNodes?\b/, `${f}: the glossary`);
  }
  const css = source("design/connect-part.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|rgb\(|hsl\(/i, "tokens only");
  assert.doesNotMatch(css, /subgrid/, "a flat ledger: no subgrid (iOS WebKit voids)");
  for (const f of ["settings/integrations/Detail.tsx", "settings/integrations/Profile.tsx"]) {
    const text = source(f);
    assert.doesNotMatch(text, /\bsend\(|\bread\(|"integration\.[a-z_]+"|"rule\.[a-z_]+"/, `${f}: every hub call goes through api.ts`);
    assert.doesNotMatch(text, /[·•]/, `${f}: no mid-dot`);
  }
  // Disjoint files (IH-2 Lane A): the dismissal notice and the setup kinds stay as they are.
  for (const f of ["asks/noticeDismiss.ts", "settings/integrations/SetupKinds.tsx"]) assert.doesNotMatch(source(f), /IH-2|ConnectPart|auto_reauth/, `${f} untouched`);
});

// ------------------------------------------------------------------ no phantom "Connected" (itm_01MA7KBN3MNKNZXSTJW38FBPSA)

test("a connection with nothing signed in yet is never Connected, and an unchecked one is never counted as connected", () => {
  const wa = byId("wacli");
  const studio = [mac("n1", "Studio")];
  const k = (id) => conn({ integration_id: id });
  // No profile on a way that signs in: its own words, by how it signs in, with the sign-in that starts it.
  assert.deepEqual(pick(C.health(wa, k("wacli"), [], studio)), { word: "Disconnected", fault: false, status: "Not signed in" });
  assert.equal(C.health(wa, k("wacli"), [], studio).fix, "Sign in");
  assert.deepEqual(C.notYetWords("extension_pair"), { word: "Not paired", fix: "Pair" });
  assert.deepEqual(C.notYetWords("local_permission"), { word: "Not allowed", fix: "Allow" });
  assert.deepEqual(C.notYetWords("qr_code"), { word: "Not signed in", fix: "Sign in" });
  // Nothing to sign in to: Connected.
  const none = CAT.find((e) => e.auth === "none");
  assert.ok(none, "an entry with nothing to sign in to");
  assert.equal(C.health(none, k(none.id), [], studio).word, "Connected");
  assert.equal(C.signsIn(none), false);
  assert.equal(C.signsIn(wa), true);
  // Several ways: the connection's own way decides; one that names none counts only where every way signs in.
  const ways = { auth: "providers", setup: { providers: [{ id: "key", flow: "api_key_guided" }, { id: "open", flow: "none" }] } };
  assert.equal(C.signsIn(ways, { way: "key" }), true);
  assert.equal(C.signsIn(ways, { way: "open" }), false);
  assert.equal(C.signsIn(ways, {}), false);
  assert.equal(C.signsIn({ auth: "providers", setup: { providers: [{ id: "a", flow: "device_code" }, { id: "b", flow: "oauth_pkce" }] } }), true);
  // An unchecked profile (a setup left before it finished): Unchecked, never Connected, with Sign in offered.
  const left = C.health(wa, k("wacli"), [prof({ integration_id: "wacli", auth_state: "unchecked", name: "Phone" })], studio);
  assert.deepEqual(pick(left), { word: "Disconnected", fault: false, status: "Unchecked" });
  assert.equal(left.fix, "Sign in");
  // The sidebar's count: only a ready connection is connected.
  const ready = C.health(wa, k("wacli"), [prof({ integration_id: "wacli", auth_state: "ok" })], studio);
  assert.equal(ready.word, "Connected");
  assert.deepEqual(C.areaSays([ready, left, C.health(wa, k("wacli"), [], studio)]), { waits: 0, says: "1 of 3 connected" });
  assert.deepEqual(C.areaSays([left]), { waits: 0, says: "0 of 1 connected" });
  assert.deepEqual(C.areaSays([ready, ready]), { waits: 0, says: "2 connected" });
  assert.deepEqual(C.areaSays([]), { waits: 0, says: "Nothing connected" });
  // A plugin not approved yet is In test: agents cannot use it, so never counted as connected (Review 1 P2-3).
  // Read off the state's own flag (`notYet`), never its reason (Review 2 minor 1): a permission never allowed yet and one
  // taken back are both "Not allowed", but only the first is not ready; the second is a fault.
  const im = byId("imessage");
  const notAllowedYet = C.health(im, k("imessage"), [], studio);
  const revoked = C.health(im, k("imessage"), [prof({ integration_id: "imessage", auth_state: "permission_revoked", name: "Mac" })], studio);
  assert.deepEqual([notAllowedYet.word, notAllowedYet.status, notAllowedYet.fault, revoked.word, revoked.status, revoked.fault], ["Disconnected", "Not allowed", false, "Needs attention", "Not allowed", true]);
  const inTest = C.pluginHealth({ state: "test" }, []);
  for (const [h, is] of [[left, false], [C.health(wa, k("wacli"), [], studio), false], [notAllowedYet, false], [inTest, false], [ready, true], [revoked, true]]) {
    assert.equal(C.readyHealth(h), is, `${h.word}${h.fault ? " (fault)" : ""}`);
  }
  assert.equal(C.readyHealth({ word: "Disconnected" }), true, "a word alone says nothing: only the flag does");
  // The Added tab lists an abandoned WhatsApp setup and a plugin in test with their honest word, and its pill counts
  // every row listed (itm_01MAESWGCG1G3ZN7BWCZR627RA); the sidebar counts the ready ones alone (Review 1 P2-3).
  const rows = [ready, left, C.health(wa, k("wacli"), [], studio), inTest];
  assert.deepEqual(rows.map(C.readyHealth), [true, false, false, false]);
  assert.equal(C.areaSays(rows).says, "1 of 4 connected");
  assert.equal(C.areaSays([left]).says, "0 of 1 connected");
  assert.equal("connectedCount" in C, false, "no ready-only tab count");
  const area = source("settings/integrations/Area.tsx");
  assert.match(area, /name: "Added", n: props\.rows\.length \}/, "the tab's pill is every row listed");
});

test("Health's action for an unchecked profile is its sign-in (Test connection stays on the Status row); none yet starts one", () => {
  const wa = byId("wacli");
  const studio = [mac("n1", "Studio")];
  const phone = prof({ id: "ipr_p", integration_id: "wacli", auth_state: "unchecked", name: "Phone" });
  const ipad = prof({ id: "ipr_i", integration_id: "wacli", auth_state: "unchecked", name: "iPad" });
  const k = conn({ integration_id: "wacli" });
  const one = D.healthFix(wa, C.health(wa, k, [phone], studio), [phone]);
  assert.equal(one.label, "Sign in");
  assert.equal(one.profile.id, "ipr_p", "signs in again as itself");
  assert.equal(D.healthFix(wa, C.health(wa, k, [phone, ipad], studio), [phone, ipad]).label, "Sign in: Phone");
  const fresh = D.healthFix(wa, C.health(wa, k, [], studio), []);
  assert.equal(fresh.label, "Sign in");
  assert.equal(fresh.profile, undefined, "a first sign-in");
  // A connected one still offers Test connection alone.
  const ok = prof({ integration_id: "wacli", auth_state: "ok" });
  assert.equal(D.healthFix(wa, C.health(wa, k, [ok], studio), [ok]), null);
  const detail = source("settings/integrations/Detail.tsx");
  assert.match(detail, /const testToo = \(\) => props\.h\.status === AUTH_STATE_WORD\.unchecked && !!fix\(\) && props\.profiles\.length > 0;/);
  assert.match(detail, /testToo\(\) && !testing\(\) \? \(\n\s*<button type="button" class="u-btn" onClick=\{\(\) => void test\(\)\}>\n\s*Test connection/);
});

// ------------------------------------------------------------------ the three states (itm_01MAF8Q5CRF15PPC2A9WX1FAP8)

test("Health's line says why, once, in a word or two; whose it is with several is its Affects row", () => {
  const gh = byId("github");
  const studio = [mac("n1", "Studio")];
  const line = (states, k = conn()) => {
    const ps = states.map((s, i) => prof({ id: `ipr_${i}`, name: ["Work", "Personal"][i], auth_state: s }));
    return D.healthDetailLine(C.health(gh, k, ps, studio), ps.length);
  };
  assert.equal(line(["ok"]), undefined);
  assert.equal(line(["expired"]), "Signed out");
  assert.equal(line(["expired", "expired"]), "Signed out");
  assert.equal(line(["permission_revoked"]), "Not allowed");
  assert.equal(line(["permission_revoked", "ok"]), "Not allowed");
  assert.equal(line(["missing_binary"]), "Not installed");
  assert.equal(line(["missing_binary", "ok"]), "Not installed");
  assert.equal(line(["unreachable"]), "Unreachable");
  assert.equal(line(["unreachable", "ok"]), "Unreachable");
  assert.equal(line(["unchecked"]), "Unchecked");
  assert.equal(line(["unchecked", "unchecked"]), "Unchecked");
  assert.equal(line(["locked"]), "Locked. Pill cannot unlock it from here yet.");
  assert.equal(line([]), "Not signed in");
  const affects = (states) => C.health(gh, conn(), states.map((s, i) => prof({ id: `ipr_${i}`, name: ["Work", "Personal"][i], auth_state: s })), studio).facts;
  for (const s of ["expired", "permission_revoked", "missing_binary", "unreachable", "unchecked"]) {
    assert.equal(affects([s]), undefined, `${s}: with one profile, the page is about it`);
    assert.deepEqual(affects([s, "ok"]), [{ name: "Affects", value: "Work" }], s);
    assert.deepEqual(affects([s, s]), [{ name: "Affects", value: "Work and Personal" }], s);
  }
  assert.equal(D.healthDetailLine(C.health(gh, conn(), [prof({ auth_state: "ok" })], [mac("n1", "Studio", false)]), 1), "Not answering", "the machine is a row of its own");
  const pair = byId("your-browser");
  assert.equal(D.healthDetailLine(C.health(pair, conn({ integration_id: "your-browser" }), [prof({ integration_id: "your-browser", name: "Edge", node_id: "n1", auth_state: "expired" })], studio), 1), "Not paired");
});

test("the page reads the reason, never the state's word, where it decides: the vault's timer and Test connection", () => {
  const detail = source("settings/integrations/Detail.tsx");
  assert.ok(detail.includes("const open = () => vaultStandsOpen(props.k, props.profiles);"));
  assert.doesNotMatch(detail, /h\.word [!=]== (?!STATUS_WORD)/, "no check on a word that is one of three");
  assert.equal(detail.match(/value=\{testing\(\) \? <Spin label="Testing" \/> : props\.h\.word\}/g).length, 2, "Health and a paired browser's");
  // A vault whose time ran out is no longer open: the state it is read from still says Locked.
  const bw = byId("bitwarden");
  const k = conn({ integration_id: "bitwarden", vault_state: { state: "unlocked", until_ms: 1 } });
  const shut = C.health(bw, k, [prof({ integration_id: "bitwarden" })], [mac("n1", "Studio")]);
  assert.deepEqual([shut.word, shut.status], ["Disconnected", "Locked"]);
});

test("no row of any integration says a fourth state: built-ins, plugins, custom connections, Git accounts", async () => {
  const three = Object.values(C.STATUS_WORD);
  assert.deepEqual(three, ["Connected", "Needs attention", "Disconnected"]);
  const Conn = await load("settings/connections");
  const Area = await loadTsx("settings/integrations/Area", { "./catalog": C, "../../ui": { str } });
  const machines = [[mac("n1", "Studio")], [mac("n1", "Studio", false)]];
  const seen = new Set();
  for (const e of CAT) for (const ms of machines) for (const s of [undefined, ...STATES, "a_state_from_later"]) {
    const ps = s ? [prof({ integration_id: e.id, node_id: "n1", auth_state: s })] : [];
    const h = C.health(e, conn({ integration_id: e.id }), ps, ms);
    assert.ok(three.includes(h.word), `${e.id} ${s}: ${h.word}`);
    // A state that is not Connected always says why.
    if (h.word !== "Connected") assert.ok(C.statusShort(h), `${e.id} ${s}: no reason`);
    assert.equal(h.fault, h.word === "Needs attention", `${e.id} ${s}: the fault colour is Needs attention's alone`);
    if (s) assert.ok(three.includes(P.signInState(e, conn({ integration_id: e.id }), ps[0], ms).word), `${e.id} ${s}`);
    seen.add(h.word);
  }
  for (const state of ["ok", "test", "error"]) for (const ms of machines) assert.ok(three.includes(C.pluginHealth({ id: "x", state, node: "n1" }, ms).word), state);
  for (const state of ["ok", "test", "sign_in", "failing", "broken", "later"]) for (const type of ["cli", "mcp", "reader"]) {
    const h = Conn.connHealth({ id: "con_1", name: "Tool", state: { state }, backend: { type } });
    assert.ok(three.includes(h.word), `${type} ${state}: ${h.word}`);
    assert.equal(!!h.line, h.word !== "Connected", `${type} ${state}: its reason`);
    assert.equal(!!h.bad, h.word === "Needs attention", `${type} ${state}`);
  }
  for (const state of ["ok", "failing", "unknown"]) assert.ok(three.includes(Area.gitState({ state }).word), state);
  assert.deepEqual([...seen].sort(), [...three].sort(), "every state is reached");
  // Two rows say something else. A connection whose integration has left the catalog needs no one, and is never ready.
  assert.deepEqual(C.REMOVED, { word: "Retired", fault: false, why: "", notYet: true });
  assert.deepEqual([C.statusShort(C.REMOVED), C.statusHint(C.REMOVED)], ["", ""], "its word says it all");
  // The other: one made before its integration was held back from the catalog, with no page either.
  assert.deepEqual(C.UNLISTED, { word: "Unlisted", fault: false, why: "", notYet: true });
  assert.deepEqual([C.statusShort(C.UNLISTED), C.statusHint(C.UNLISTED)], ["", ""]);
  assert.ok([C.REMOVED, C.UNLISTED].every((h) => Area.stateRank(h) > Area.stateRank({ word: "Disconnected" })), "both after the three states");
});

test("a sign-in part's chip for a custom connection: ok once it is connected, quiet while it is not ready, a fault in the fault's colour", async () => {
  const part = source("asks/ConnectPart.tsx");
  const tone = /tone: (h\.bad \? "fault" : !h\.notYet \? "ok" : "quiet")/.exec(part)?.[1];
  assert.ok(tone, "read off the flags, never the word");
  const of = new Function("h", `return ${tone};`);
  const Conn = await load("settings/connections");
  const at = (state) => of(Conn.connHealth({ id: "con_1", name: "Tool", state: { state }, backend: { type: "mcp", server: "docs" } }));
  assert.deepEqual(["ok", "test", "later", "sign_in", "failing", "broken"].map(at), ["ok", "quiet", "quiet", "fault", "fault", "fault"]);
});

test("a project's Git rows: one moved onto a forge the catalog lacks stays listed; one GitHub took over is GitHub's row alone", async () => {
  const src = source("settings/ProjectParts.tsx");
  assert.ok(src.includes("const mineGit = createMemo(() => gitLeft(gits(), ints.profiles(), catalog()).filter(covered));"), "the catalog given, as Integrations gives it");
  const Git = await loadTsx("settings/Git", { "../ui": { str } });
  const { gitLeft, gitState } = await loadTsx("settings/integrations/Area", { "./catalog": C, "../../ui": { str }, "../Git": Git });
  const accounts = [{ id: "g1", forge: "other", login: "lab", state: "failing" }, { id: "g2", forge: "github", login: "octo", state: "ok" }, { id: "g3", forge: "gitlab", login: "new", state: "unchecked" }];
  const profiles = [
    { id: "p1", integration_id: "git", name: "Lab", git_config: { legacy_git_account: "g1" } },
    { id: "p2", integration_id: "github", name: "octo", git_config: { legacy_git_account: "g2" } },
  ];
  const left = gitLeft(accounts, profiles, CAT);
  assert.deepEqual(left.map((g) => [g.id, gitState(g).word]), [["g1", "Needs attention"], ["g3", "Disconnected"]]);
  assert.ok(src.includes('line={s().fault ? s().status : withReason("Git", s().status)}'), "why, in its second line");
  assert.equal(gitState({ state: "failing", reason: "HTTP 401: Bad credentials" }).status, "The forge refused the token");
  assert.equal(C.withReason("Git", gitState(accounts[2]).status), "Git, not checked yet");
  assert.equal(C.withReason("Git", gitState(accounts[1]).status), "Git");
});

test("Last error: no row where it only says the state again; kept where it, its details or another profile says more", () => {
  const at = (auth_state, last_health_error, more = {}) => prof({ auth_state, last_health_error, ...more });
  assert.equal(D.lastErrorOf([at("locked", "Locked")]), null);
  assert.equal(D.lastErrorOf([at("locked", "locked.")]), null, "its case and its full stop aside");
  assert.equal(D.lastErrorOf([at("locked", "")]), null);
  assert.equal(D.lastErrorOf([at("locked", "The vault did not answer")])?.text, "The vault did not answer");
  assert.equal(D.lastErrorOf([at("expired", "Locked")])?.text, "Locked", "another state's word is news");
  assert.equal(D.lastErrorOf([at("locked", "Locked"), at("unreachable", "Connection timed out", { id: "ipr_2", name: "Personal" })])?.name, "Last error: Personal");
  assert.ok(source("settings/integrations/Profile.tsx").includes('const err = () => (errorSaysMore(props.p) ? healthError(props.p) : "");'), "the profile's page alike");
});

test("a reason is never in the fault's colour: red is the state's word alone", () => {
  for (const f of ["settings/integrations/Profile.tsx", "settings/integrations/Detail.tsx", "settings/integrations/PluginDetail.tsx", "settings/integrations/Area.tsx", "settings/Integrations.tsx", "settings/Git.tsx", "settings/ProjectParts.tsx"]) assert.ok(!code(f).includes("lineFault"), f);
});

test("a locked vault: not ready where the hub offers no unlock per lease, connected where it does (itm_01MAF5CJ5M0X79GQZW5TVBBSGM)", () => {
  const studio = [mac("n1", "Studio")];
  for (const id of ["bitwarden", "openbao"]) {
    const e = byId(id);
    const k = conn({ integration_id: id, vault_state: { state: "locked" } });
    const at = (perLease, ...states) => C.health(e, k, states.map((s, i) => prof({ id: `ipr_${i}`, integration_id: id, name: `Vault ${i + 1}`, auth_state: s })), studio, Date.now(), undefined, perLease);
    // Not offered: nothing here can unlock it, so agents cannot use it.
    const shut = at(false, "locked");
    assert.deepEqual([shut.word, shut.status, shut.fault, shut.notYet], ["Disconnected", "Locked", false, true], id);
    assert.equal(D.healthDetailLine(shut, 1), "Locked. Pill cannot unlock it from here yet.");
    assert.deepEqual(C.areaSays([shut]), { waits: 0, says: "0 of 1 connected" });
    // Offered: locked is how it stands between leases. Its Vault row says so, so its Status has no line, nor its row.
    const rests = at(true, "locked");
    assert.deepEqual(rests, { word: "Connected", fault: false, why: "Unlocks each time in Inbox", status: "Locked" }, id);
    assert.equal(C.readyHealth(rests), true);
    assert.equal(D.healthDetailLine(rests, 1), undefined, "said once, on the Vault row");
    assert.deepEqual([C.statusShort(rests), C.statusHint(rests)], ["", ""]);
    assert.deepEqual(C.areaSays([rests]), { waits: 0, says: "1 connected" });
    // Unreachable is still usable either way, and is never hidden behind the lock where the unlock is offered.
    const away = at(true, "locked", "unreachable");
    assert.deepEqual([away.word, away.status, away.notYet], ["Disconnected", "Unreachable", undefined], id);
    assert.deepEqual(C.areaSays([away]), { waits: 0, says: "1 connected" });
    // A vault with no profile left is not signed in, whatever its last state was: never Connected.
    const none = at(true);
    assert.deepEqual([none.word, none.status, none.notYet], ["Disconnected", "Not signed in", true], id);
  }
  // Every screen that says a built-in's state reads the same flag, so one vault never says two things.
  for (const f of ["settings/integrations/Area.tsx", "settings/integrations/Detail.tsx", "settings/integrations/ThreadSuggestCard.tsx", "settings/Places.tsx"]) assert.ok(code(f).includes('hasFeature("vault_lease")'), f);
});
