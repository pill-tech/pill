// Telegram's sign-in in the app is drawn only on a hub that says it offers it (`#54672`): never on an older hub, which
// refuses both of its ways' ids, nor on a newer one told to leave it out, nor before a hub has said anything. There
// Telegram has the one way in from before, and no way's id is sent. And what the sheet writes when the way is changed
// after a failed try, or an update is refused, against a hub that keeps the real one's rules. And a sign-in opened (Connect,
// a new profile, "Sign in again") before the hub's catalog has come: the wait, the try again, and only then the form or the word that it is gone. No page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { saidAt } from "./product-features.mjs";
import { load, loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const source = (rel) => readFileSync(resolve(here, "../src", rel), "utf8");
const OFFERED = "feat:telegram_in_app_login";
const STUBS = {
  "../../sync": `const status = () => globalThis.__tgGate.status; const hubTakesSignInCodes = () => true; const link = () => 0; const send = () => ({ answer: Promise.resolve({ ok: true, output: {} }) }); const read = async (name, args) => ((globalThis.__tgGate.asked ??= []).push([name, args]), globalThis.__tgGate.catalog);
const useHealth = () => () => null; const useRow = () => () => null; const useRows = () => () => []; const useRowsLoaded = () => () => true;`,
  // The app's own table of what a hub offers (`features.ts`), on the same line.
  "./sync": "const status = () => globalThis.__tgGate.status;",
  "../areaPage": "const shared = (f) => { let v; let made = false; return () => (made ? v : ((made = true), (v = f()))); };",
  "@pill/sync": "const keptOffDevice = () => true;",
};
globalThis.__tgGate = { status: null, catalog: {} };
const [A, C, R, F] = await loadMany(["settings/integrations/api", "settings/integrations/catalog", "settings/integrations/roster.gen", "features"], STUBS);
const W = await load("settings/integrations/profileWrites");

/** The manifest shipped before the sign-in in the app (`d3c6f14`), and the one shipped now, as a hub's catalog gives each. */
const OLD = JSON.parse(readFileSync(resolve(here, "fixtures/telegram-before-in-app-login.json"), "utf8"));
const NEW = JSON.parse(readFileSync(resolve(here, "../../../plugins/integrations/telegram/pill-plugin.json"), "utf8"));
const wire = (m) => ({ id: "telegram", manifest_id: m.id, name: m.name, summary_line: m.summary, category: m.category, subcategory: m.subcategory, is_builtin: true, official_remote_mcp: null, auth: m.auth, runtime: { mode: m.runtime.mode, command: m.runtime.command, tiers: m.runtime.capability_tiers, os_support: m.runtime.os_support }, setup_note: m.setup_note, setup_steps: m.setup_steps });
const hubs = (m) => A.readCatalogAnswer({ entries: [wire(m)], node_capabilities: {} }).manifests;
const telegram = (list) => list.find((e) => e.id === "telegram");
const secrets = (way) => way.secrets.map((s) => s.name);

/** One way in, as it was before: a pasted session string, with no choice of ways and so no id to send. */
function asBefore(setup, where) {
  assert.equal(setup.flow, "api_key_guided", where);
  assert.deepEqual([setup.providers, setup.providers_label, setup.legacy_provider, setup.telegram_auth, setup.id], [undefined, undefined, undefined, undefined, undefined], where);
  assert.deepEqual([setup.fields.map((f) => f.name), secrets(setup)], [["api_id"], ["api_hash", "session_string"]], where);
  assert.ok(setup.secrets.every((s) => s.required !== false) && setup.fields.every((f) => f.required !== false), `${where}: each is needed`);
}

test("an older hub's one way in is never laid over with the bundled choice of ways", () => {
  assert.equal(OLD.auth.flow, "api_key_guided");
  const [merged] = A.mergeManifests(R.BUNDLED_MANIFESTS, hubs(OLD));
  asBefore(merged.auth, "merged");
  assert.deepEqual(merged.auth, OLD.auth, "the older hub's own words for it");
  // Of any integration, not Telegram alone: AWS on a hub from before its second way.
  const aws = R.BUNDLED_MANIFESTS.find((m) => m.folder === "aws");
  assert.ok(aws.auth.providers.length > 1 && aws.auth.legacy_provider);
  const { id, name, note, ...key } = aws.auth.providers.find((w) => w.id === aws.auth.legacy_provider);
  const [older] = A.mergeManifests(R.BUNDLED_MANIFESTS, [{ ...aws, auth: key }]);
  assert.deepEqual([older.auth.flow, older.auth.providers, older.auth.legacy_provider], [key.flow, undefined, undefined]);
  // A hub that gives the ways keeps them, and one that says nothing of the sign-in leaves the roster's word.
  assert.deepEqual(A.mergeManifests(R.BUNDLED_MANIFESTS, hubs(NEW))[0].auth.providers.map((w) => w.id), ["telegram_login", "session_string"]);
  const [silent] = A.mergeManifests(R.BUNDLED_MANIFESTS, [{ ...aws, auth: undefined }]);
  assert.equal(silent.auth.providers.length, aws.auth.providers.length);
});

test("the hub's welcome alone says it is offered", () => {
  for (const status of [null, undefined, {}, { features: null }, { features: [] }, { features: ["telegram_in_app_login", "app_version", "feat:telegram"] }]) assert.equal(F.hasFeatureIn(status, "telegram_in_app_login"), false, JSON.stringify(status));
  assert.equal(F.hasFeatureIn({ features: ["app_version", OFFERED] }, "telegram_in_app_login"), true);
  assert.match(source("settings/integrations/api.ts"), /createMemo\(\(\) => hasFeature\("telegram_in_app_login"\)\)/, "read as it draws, off the app's one table");
  // The hub's own table: said by every hub, unless it is told to leave it out.
  assert.ok(saidAt("Stable").includes(OFFERED));
  assert.doesNotMatch(readFileSync(resolve(here, "../../sync/src/frames.ts"), "utf8"), /"feat:/, "never a feature of the frames");
});

test("without it Telegram has the one way in from before, whichever hub answers; with it, both", () => {
  for (const [where, hub] of [["no answer yet", null], ["an older hub", hubs(OLD)], ["a hub told to leave it out that gives both ways", hubs(NEW)]]) {
    const list = A.catalogOf(R.BUNDLED_MANIFESTS, hub, false, true, true);
    asBefore(telegram(list).setup, where);
    // No other integration's ways are touched.
    if (!hub) for (const e of C.buildCatalog(R.BUNDLED_MANIFESTS)) if (e.id !== "telegram") assert.deepEqual(list.find((x) => x.id === e.id).setup, e.setup, e.id);
  }
  const both = telegram(A.catalogOf(R.BUNDLED_MANIFESTS, hubs(NEW), true, true, true)).setup;
  assert.deepEqual(both.providers.map((w) => w.id), ["telegram_login", "session_string"]);
  assert.deepEqual([both.legacy_provider, both.providers[0].telegram_auth], ["session_string", { modes: ["qr", "phone"] }]);
  // Said to be offered by a hub whose own entry has one way all the same: that hub's word on its ways stands.
  asBefore(telegram(A.catalogOf(R.BUNDLED_MANIFESTS, hubs(OLD), true, true, true)).setup, "one way, whatever is said");
});

test("what the screens read waits for the welcome and for the catalog, both", async () => {
  const drawn = async (status, catalog) => {
    globalThis.__tgGate = { status, catalog };
    const [api] = await loadMany(["settings/integrations/api"], STUBS);
    const entries = api.useCatalog();
    const first = telegram(entries()).setup;
    await new Promise((r) => setTimeout(r, 20));
    return [first, telegram(entries()).setup];
  };
  const now = { entries: [wire(NEW)], node_capabilities: {} };
  for (const setup of await drawn(null, now)) asBefore(setup, "before a welcome");
  for (const setup of await drawn({ features: ["app_version"] }, now)) asBefore(setup, "a hub that does not say it");
  const [before, after] = await drawn({ features: [OFFERED] }, now);
  asBefore(before, "said, and the catalog not in yet");
  assert.equal(after.providers.length, 2);
  // It says it draws the sign-in, in the hub's own word for it: a hub gives an app that does not say so the old way in.
  assert.deepEqual(globalThis.__tgGate.asked[0], ["integration.catalog", { draws: ["telegram_auth"] }]);
  assert.match(readFileSync(resolve(here, "../../../crates/hub/src/integrations.rs"), "utf8"), /CATALOG_DRAWS_TELEGRAM_AUTH: &str = "telegram_auth";/);
});

test("the sheet sends no way's id where there is one way in", () => {
  const SHEET = source("settings/integrations/SetupSheet.tsx");
  assert.match(SHEET, /const ways: readonly RawWay\[\] \| null = \(e\.setup\.providers\?\.length \?\? 0\) > 1 \? e\.setup\.providers! : null;/);
  assert.match(SHEET, /const startWay = ways \? .* : "";/);
  assert.match(SHEET, /\.\.\.\(way \? \{ provider: way \} : \{\}\)/);
});

// ------------------------------------------------------------------ what the sheet writes over a profile kept

/**
 * A hub and its machine as far as one Telegram profile goes, by the real ones' rules: a value or a secret only of the
 * profile's own way (`check_profile_fields`, `named_secrets`), and every required value given. `fail`: the next call of
 * that name is refused.
 */
function hub(profile) {
  const way = () => NEW.auth.providers.find((w) => w.id === (profile.provider ?? NEW.auth.legacy_provider));
  const sent = [];
  const h = { profile, sent, fail: "" };
  const answer = (name, args, run) => {
    sent.push([name, args]);
    const reason = h.fail === name ? "the hub is away" : run();
    if (h.fail === name) h.fail = "";
    return Promise.resolve(reason ? { ok: false, reason } : { ok: true, output: {} });
  };
  h.update = ({ profile: _, ...a }) =>
    answer("update", a, () => {
      const next = { ...profile, ...a };
      const to = NEW.auth.providers.find((w) => w.id === next.provider);
      const asks = to.fields ?? [];
      const odd = Object.keys(next.fields).find((k) => !asks.some((f) => f.name === k));
      if (odd) return `${odd} is not a field`;
      const lacks = asks.find((f) => f.required !== false && !next.fields[f.name]);
      if (lacks) return `${lacks.name} is required`;
      Object.assign(profile, a);
    });
  h.forget = () => answer("forget", {}, () => void (profile.secrets = {}));
  h.keep = (values) => {
    const odd = Object.keys(values).find((k) => !(way().secrets ?? []).some((s) => s.name === k));
    if (odd) return `"${odd}" is not a secret Telegram keeps`;
    Object.assign(profile.secrets, values);
    return "";
  };
  return h;
}

const HASH = "0123456789abcdef0123456789abcdef";
const pasted = { way: "session_string", name: "Session string", fields: { api_id: "12345" } };
const login = { way: "telegram_login", name: "Personal", fields: {} };

test("a bad session string, then the QR: the same profile moves to it with nothing of the old way left", async () => {
  const h = hub({ provider: "session_string", name: pasted.name, fields: pasted.fields, secrets: { api_hash: HASH, session_string: "1bad" } });
  const { written, refused } = await W.mendMade(h, "ipf_1", pasted, login);
  assert.equal(refused, null);
  assert.deepEqual(written, login);
  assert.deepEqual(h.profile, { provider: "telegram_login", name: "Personal", fields: {}, secrets: {} });
  // Its secrets go first, while they are still ones its way keeps.
  assert.deepEqual(h.sent, [["forget", {}], ["update", { name: "Personal", provider: "telegram_login", fields: {} }]]);
  // Tried again as it is, nothing more is written.
  assert.equal((await W.mendMade(h, "ipf_1", written, login)).refused, null);
  assert.equal(h.sent.length, 2);
});

test("the QR refused, then a session string: it takes both of its secrets, which the QR's way takes neither of", async () => {
  const h = hub({ provider: "telegram_login", name: login.name, fields: {}, secrets: {} });
  for (const stray of [{ api_hash: HASH }, { session_string: "1good" }]) assert.match(h.keep(stray), /is not a secret Telegram keeps/);
  assert.deepEqual(await h.update({ profile: "ipf_1", fields: { api_id: "12345" } }), { ok: false, reason: "api_id is not a field" });
  const { written, refused } = await W.mendMade(h, "ipf_1", login, pasted);
  assert.equal(refused, null);
  assert.deepEqual(written, pasted);
  assert.equal(h.keep({ api_hash: HASH, session_string: "1good" }), "");
  assert.deepEqual(h.profile, { provider: "session_string", name: "Session string", fields: { api_id: "12345" }, secrets: { api_hash: HASH, session_string: "1good" } });
});

test("a move refused half way starts over on the next try", async () => {
  for (const at of ["forget", "update"]) {
    const h = hub({ provider: "session_string", name: pasted.name, fields: pasted.fields, secrets: { api_hash: HASH, session_string: "1bad" } });
    h.fail = at;
    const first = await W.mendMade(h, "ipf_1", pasted, login);
    assert.deepEqual([first.refused, first.written], [{ reason: "the hub is away" }, pasted], at);
    assert.equal(h.profile.provider, "session_string", `${at}: nothing after it was sent`);
    assert.equal((await W.mendMade(h, "ipf_1", first.written, login)).refused, null, at);
    assert.deepEqual([h.profile.provider, h.profile.secrets], ["telegram_login", {}], at);
  }
  // The same way with other values: the values alone, no secret touched and no name changed under the member.
  const h = hub({ provider: "session_string", name: pasted.name, fields: pasted.fields, secrets: { api_hash: HASH, session_string: "1bad" } });
  const kept = await W.mendMade(h, "ipf_1", pasted, { ...pasted, fields: { api_id: "54321" }, name: "Work" });
  assert.deepEqual(h.sent, [["update", { fields: { api_id: "54321" } }]]);
  assert.equal(kept.written.name, pasted.name);
});

test("signing in again ends where its update is refused, before any secret is touched", async () => {
  const h = hub({ provider: "session_string", name: pasted.name, fields: pasted.fields, secrets: { api_hash: HASH, session_string: "1good" } });
  h.fail = "update";
  const other = { api_id: "54321" };
  assert.deepEqual(await W.writeAgain(h, "ipf_1", { fields: other }), { reason: "the hub is away" });
  assert.deepEqual([h.profile.fields, h.profile.secrets], [{ api_id: "12345" }, { api_hash: HASH, session_string: "1good" }], "it works as it did");
  assert.equal(await W.writeAgain(h, "ipf_1", { fields: other, account: "sam" }), null);
  assert.deepEqual(h.sent.at(-1), ["update", { fields: other, account_label: "sam" }]);
  const sent = h.sent.length;
  assert.equal(await W.writeAgain(h, "ipf_1", {}), null);
  assert.equal(h.sent.length, sent, "nothing to write, nothing sent");
  // The sheet stops there: `run` hands over a secret only past `profile`'s answer.
  const SHEET = source("settings/integrations/SetupSheet.tsx");
  const run = SHEET.slice(SHEET.indexOf("  const run = async (f: Flow)"), SHEET.indexOf("  const answer = async (kind: PromptKind"));
  const at = (s) => (assert.ok(run.includes(s), s), run.indexOf(s));
  assert.ok(at('if ("reason" in p) return void fail(p.reason);') < at("await profileSecretSet("));
  // What it sent may be kept though no answer came: noted before each is sent, so a change of way forgets it.
  assert.match(run, /handed = true;\n\s*const s = await profileSecretSet\(/);
  assert.match(run, /handed = true;\n\s*f\.phase\?\.\("import"\);\n\s*const s = await profileSecretImport\(/);
  assert.match(SHEET, /forget: \(id\) => \(handed \? profileSecretClear\(/);
  assert.match(SHEET, /const no = await writeAgain\(writes, again\.id, .*\);\n\s*return no \? \{ reason: words\(no\.reason, /);
});

test("the password's field keeps its spaces, no other does, and nothing opens a login address", () => {
  const KINDS = source("settings/integrations/SetupKinds.tsx");
  assert.equal(KINDS.match(/^\s*preserveWhitespace$/gm)?.length, 1);
  assert.match(KINDS, /<SealedSecretField\s+name=\{`Cloud password for \$\{app\}`\}\s+placeholder="Type your password"\s+preserveWhitespace\n/);
  assert.doesNotMatch(source("settings/integrations/SetupFields.tsx"), /preserveWhitespace/);
  const FIELD = source("kit/SealedSecretField.tsx");
  assert.match(FIELD, /const clean = \(raw: unknown\): string => \(props\.preserveWhitespace \? exactSecretValue\(raw\) : cleanSecretValue\(raw\)\);/);
  assert.match(FIELD, /read: \(\) => clean\(ta\?\.value \?\? ""\)/);
  assert.match(FIELD, /let t = props\.preserveWhitespace \? clean\(raw\) : normalizeBreaks\(raw\);/);
  assert.doesNotMatch(KINDS, /Open in Telegram|or open it in|telegramLogin|tg:/);
  assert.doesNotMatch(readFileSync(resolve(here, "../../../desktop/src/main.rs"), "utf8"), /telegram|"tg"/i);
});

// ------------------------------------------------------------------ a sign-in opened before the catalog has come

// The browser's Solid, so effects run (Node's export is the server build).
const SOLID_AT = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const SOLID = await import(SOLID_AT);
const settle = async () => {
  for (let i = 0; i < 8; i++) {
    SOLID.flush();
    await new Promise((r) => setImmediate(r));
  }
  SOLID.flush();
};

/** A fresh `api.ts` on a line and a welcome of the test's own, each catalog read held until the test answers it. */
async function heldCatalog(features = [OFFERED]) {
  const [link, setLink] = SOLID.createSignal(0, { ownedWrite: true });
  const [status, setStatus] = SOLID.createSignal({ features }, { ownedWrite: true });
  const reads = [];
  globalThis.__tgHeld = { link, status, read: (args) => new Promise((ok, no) => reads.push({ whole: !args.only, ok, no: () => no(new Error("the line dropped")) })) };
  const [api] = await loadMany(["settings/integrations/api"], {
    ...STUBS,
    "../../sync": `const { link, status } = globalThis.__tgHeld; const held = globalThis.__tgHeld; const hubTakesSignInCodes = () => true; const send = () => ({ answer: Promise.resolve({ ok: true, output: {} }) }); const read = (name, args) => (name === "integration.catalog" ? held.read(args) : Promise.resolve({}));
const useHealth = () => () => null; const useRow = () => () => null; const useRows = () => () => []; const useRowsLoaded = () => () => true;`,
    "./sync": "const { status } = globalThis.__tgHeld;",
    "solid-js": `import { createEffect, createMemo, createSignal } from ${JSON.stringify(SOLID_AT)};`,
    "../areaPage": `import { createRoot } from ${JSON.stringify(SOLID_AT)}; const shared = (f) => { let v; let made = false; return () => (made ? v : ((made = true), (v = createRoot(() => f())))); };`,
  });
  const catalog = api.useCatalog();
  await settle();
  const answer = { entries: [wire(NEW)], node_capabilities: {} };
  return { api, catalog, reads, answer, relink: () => setLink((n) => n + 1), says: () => [catalog.loaded(), catalog.failed()], setStatus };
}

test("the catalog says whether a whole answer has come, and whether the newest read of it failed", async () => {
  const c = await heldCatalog();
  assert.deepEqual(c.says(), [false, false], "on its way");
  assert.ok(c.catalog().length > 200, "still the list itself, the bundled one meanwhile");
  c.reads[0].no();
  await settle();
  assert.deepEqual(c.says(), [false, true]);
  c.catalog.reload();
  await settle();
  assert.deepEqual([c.reads.length, c.reads[1].whole, ...c.says()], [2, true, false, false], "another is out: no longer failed");
  // One that cannot be read is no answer.
  c.reads[1].ok({ get entries() { throw new Error("not a catalog"); } });
  await settle();
  assert.deepEqual(c.says(), [false, true]);
  c.catalog.reload();
  await settle();
  c.reads[2].ok(c.answer);
  await settle();
  assert.deepEqual(c.says(), [true, false]);
  assert.equal(telegram(c.catalog()).setup.providers.length, 2);
  // Whole once, it stays so: a later read that fails takes nothing back, and a machine's word alone is no whole read.
  c.relink();
  await settle();
  assert.equal(c.reads[3].whole, false);
  c.reads[3].no();
  c.catalog.reload();
  await settle();
  c.reads.at(-1).no();
  await settle();
  assert.deepEqual(c.says(), [true, false]);
});

test("a line that drops: failed until the next one asks again, and the old line's read says nothing of the new", async () => {
  const c = await heldCatalog();
  c.reads[0].no();
  await settle();
  assert.deepEqual(c.says(), [false, true]);
  c.relink();
  await settle();
  assert.deepEqual([c.reads.length, c.reads[1].whole, ...c.says()], [2, true, false, false], "a new line reads the whole catalog, with nobody pressing");
  // Another line before that one answered: its failure comes late, while the newest is out.
  c.relink();
  await settle();
  c.reads[1].no();
  await settle();
  assert.deepEqual([c.reads.length, ...c.says()], [3, false, false]);
  c.reads[2].no();
  await settle();
  assert.deepEqual(c.says(), [false, true], "the newest failed too");
  c.catalog.reload();
  await settle();
  c.reads[3].ok(c.answer);
  await settle();
  assert.deepEqual(c.says(), [true, false]);
});

test("try again goes past a read the hub never answers; once a whole answer is shown it waits its turn", async () => {
  const c = await heldCatalog();
  c.catalog.reload();
  await settle();
  assert.equal(c.reads.length, 2, "sent, with the first still out");
  // The first answers after all: shown, whichever it is.
  c.reads[0].ok(c.answer);
  await settle();
  assert.deepEqual(c.says(), [true, false]);
  c.reads[1].ok(c.answer);
  await settle();
  c.catalog.reload();
  c.catalog.reload();
  await settle();
  assert.equal(c.reads.length, 3, "one out at a time from then on");
  c.reads[2].ok(c.answer);
  await settle();
  assert.equal(c.reads.length, 4);
});

/**
 * The sheet's own wrapper and its wait, on Solid's real core with the catalog above: its JSX draws nothing, so what
 * stands is read from the sheet itself (`instead`, `framed`, and the wait's `stuck`, its words and its Try again).
 */
async function sheetModule() {
  const anything = new Proxy(function () {}, { get: (_, k) => (k === Symbol.toPrimitive ? () => "" : anything), apply: () => anything });
  let text = source("settings/integrations/SetupSheet.tsx");
  const hook = (before, code) => {
    assert.equal(text.split(before).length, 2, `the rig reads the sheet at: ${before.trim()}`);
    text = text.replace(before, `${code}${before}`);
  };
  hook('\n  return (\n    <>\n      <Show when={instead() === "none"}>', "\n  globalThis.__tgSheet = { instead, framed, waiting, again, more, close, gone, rise, open };");
  hook("\n  return (\n    <SheetShell\n      open={props.open}\n", "\n  globalThis.__tgWait = { stuck, offered, again, lost, title };");
  const js = ts.transpileModule(text, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" } }).outputText;
  const body = js.replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
    const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
    return `const { ${list.join(", ")} } = new Proxy(globalThis.__tgDeps[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.__tgAny) });`;
  });
  assert.doesNotMatch(body, /^import\s/m);
  globalThis.__tgAny = anything;
  const at = join(mkdtempSync(join(tmpdir(), "pill-tg-sheet-")), "SetupSheet.mjs");
  writeFileSync(at, `const __h = () => null; const __F = null;\n${body}\nexport { SetupSheet as __Sheet, CatalogWait as __Wait };`);
  return (deps) => ((globalThis.__tgDeps = deps), import(`${pathToFileURL(at).href}?${Math.random()}`));
}
const sheetWith = await sheetModule();
/** Connect, with no profile yet. */
const CONNECT = { profile: null, request: { integration: "telegram" } };
const LOGIN = { id: "ipf_1", slug: "personal", integration_id: "telegram", name: "Personal", provider: "telegram_login" };

async function openedSheet({ features, profile = LOGIN, connected = !!profile, request = { integration: "telegram", again: "ipf_1" }, came = false, rowsIn = true } = {}) {
  const c = await heldCatalog(features);
  if (came) {
    c.reads[0].ok(c.answer);
    await settle();
  }
  const [loaded, setLoaded] = SOLID.createSignal(rowsIn, { ownedWrite: true });
  const said = { cancelled: 0, closed: 0 };
  const req = { ...request, onCancel: () => said.cancelled++ };
  const S = await sheetWith({
    "solid-js": SOLID,
    "./catalog": C,
    "./types": await load("settings/integrations/types"),
    "./launch": { setupRequest: () => req, closeSetup: () => said.closed++ },
    "./api": { ...c.api, useCatalog: () => c.catalog, integrationRows: () => ({ connections: () => (loaded() && connected ? [{ id: "icn_1", integration_id: profile?.integration_id ?? "telegram" }] : []), profiles: () => (loaded() && profile ? [profile] : []), profilesLoaded: loaded }), useMachines: () => () => [] },
  });
  const r = { ...c, said, setLoaded };
  SOLID.createRoot((dispose) => {
    r.dispose = dispose;
    S.__Sheet({ request: req });
  });
  await settle();
  r.sheet = globalThis.__tgSheet;
  /** What stands: the frame (by the ways its entry has), the wait ("loading", "retry"), or nothing yet. */
  r.stands = () => (r.sheet.framed().length ? `frame:${(r.sheet.framed()[0].setup.providers ?? []).map((w) => w.id).join() || "one way"}` : r.sheet.instead() === "wait" ? (r.wait.stuck() ? "retry" : "loading") : r.sheet.instead());
  if (r.sheet.instead() === "wait") {
    SOLID.createRoot((dispose) => {
      r.unwait = dispose;
      // Its props as the sheet gives them, read off the sheet itself.
      S.__Wait({ entry: c.catalog().find((e) => e.id === request.integration), again: r.sheet.again(), more: r.sheet.more(), catalog: c.catalog, open: true, onClose: r.sheet.close, onRise: r.sheet.rise, onGone: r.sheet.gone });
    });
    await settle();
    r.wait = globalThis.__tgWait;
  }
  return r;
}

test("sign in again before the catalog: the wait, never the frame; then the ways the hub offers", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const r = await openedSheet();
  t.after(() => r.dispose());
  assert.equal(r.stands(), "loading", "neither the pasted session's form nor \"does not offer now\"");
  // The catalog comes while the wait's sheet is still on its way up: it comes to rest first.
  r.reads[0].ok(r.answer);
  await settle();
  assert.equal(r.stands(), "loading");
  t.mock.timers.tick(320);
  await settle();
  assert.equal(r.stands(), "frame:telegram_login,session_string");
  // Drawn, it stays on the entry it was drawn with, whatever the catalog says next.
  const [entry] = r.sheet.framed();
  r.setStatus({ features: [] });
  await settle();
  assert.equal(telegram(r.catalog()).setup.providers, undefined);
  assert.equal(r.sheet.framed()[0], entry);
  // The wait went for the frame: nothing is closed nor called off.
  r.unwait();
  await settle();
  assert.deepEqual(r.said, { cancelled: 0, closed: 0 });
});

test("a hub that does not offer the way is said so only once its catalog has come", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const r = await openedSheet({ features: ["app_version"] });
  t.after(() => r.dispose());
  assert.equal(r.stands(), "loading");
  t.mock.timers.tick(320);
  r.reads[0].ok(r.answer);
  await settle();
  assert.equal(r.stands(), "frame:one way", "the frame says the way is gone (`wayGone`)");
  assert.match(source("settings/integrations/SetupSheet.tsx"), /const wayGone = again\?\.provider && !ways \? /);
});

test("a catalog that fails, or never answers, is said, and Try again waits anew", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const r = await openedSheet();
  t.after(() => r.dispose());
  r.reads[0].no();
  await settle();
  assert.equal(r.stands(), "retry");
  assert.equal(r.wait.lost, "Sign-in options did not load.");
  assert.equal(r.wait.title(), "Sign in to Telegram again");
  r.wait.again();
  await settle();
  assert.deepEqual([r.stands(), r.reads.length], ["loading", 2]);
  // Never answered: eight seconds from the press, not from the sheet's opening.
  t.mock.timers.tick(7_999);
  await settle();
  assert.equal(r.stands(), "loading");
  t.mock.timers.tick(1);
  await settle();
  assert.equal(r.stands(), "retry");
  r.wait.again();
  await settle();
  assert.deepEqual([r.stands(), r.reads.length], ["loading", 3], "sent past the one never answered");
  r.reads[2].ok(r.answer);
  await settle();
  assert.equal(r.stands(), "frame:telegram_login,session_string");
});

test("Try again, once offered, stays through a new read, pressed or not, and a press meanwhile sends nothing", async (t) => {
  const r = await openedSheet();
  t.after(() => r.dispose());
  assert.deepEqual([r.stands(), r.wait.offered()], ["loading", false], "none on the first wait");
  r.reads[0].no();
  await settle();
  assert.deepEqual([r.stands(), r.wait.offered()], ["retry", true]);
  r.relink();
  await settle();
  assert.deepEqual([r.stands(), r.wait.offered(), r.reads.length], ["loading", true, 2]);
  r.wait.again();
  await settle();
  assert.equal(r.reads.length, 2, "busy: the read already out is the answer to it");
});

const AWS_WAY = R.BUNDLED_MANIFESTS.find((m) => m.folder === "aws").auth.providers[0].id;

test("a way the bundled list does not have, among several it has, is waited for too", async (t) => {
  // An app from before the way was added: drawn at once, the sheet would start on another way, or on none.
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const r = await openedSheet({ profile: { ...LOGIN, integration_id: "aws", provider: "a_newer_way" }, request: { integration: "aws", again: "ipf_1" } });
  t.after(() => r.dispose());
  assert.equal(r.stands(), "loading");
  t.mock.timers.tick(320);
  r.reads[0].ok(r.answer);
  await settle();
  assert.match(r.stands(), /^frame:.+,/, "the hub's word is in: drawn, whatever it lists");
});

test("the wait is only for ways not known yet: every other sheet opens at once", async () => {
  for (const [what, o, stands] of [
    ["the catalog is in", { came: true }, "frame:telegram_login,session_string"],
    ["Connect, the catalog in", { ...CONNECT, came: true }, "frame:telegram_login,session_string"],
    ["Connect to one the bundled list has whole", { profile: null, request: { integration: "aws" } }, /^frame:.+,/],
    ["Connect to one with a single way", { profile: null, request: { integration: "linear" } }, "frame:one way"],
    ["another profile of one the bundled list has whole", { profile: { ...LOGIN, integration_id: "aws", provider: AWS_WAY }, request: { integration: "aws" } }, /^frame:.+,/],
    ["a way asked for that the bundled list has", { profile: null, request: { integration: "aws", provider: AWS_WAY } }, /^frame:.+,/],
    ["a profile from before the ways", { profile: { ...LOGIN, provider: undefined } }, "frame:one way"],
    ["an entry the bundled list has whole", { profile: { ...LOGIN, integration_id: "aws", provider: AWS_WAY }, request: { integration: "aws", again: "ipf_1" } }, /^frame:.+,/],
    ["the rows are not in", { rowsIn: false }, ""],
    ["no such integration", { request: { integration: "nothing-by-this-name" } }, "none"],
  ]) {
    const r = await openedSheet(o);
    if (typeof stands === "string") assert.equal(r.stands(), stands, what);
    else assert.match(r.stands(), stands, what);
    r.dispose();
  }
});

test("the entries that wait are those a hub's catalog adds ways to: Telegram's alone today", () => {
  assert.deepEqual(R.BUNDLED_MANIFESTS.filter(A.waitsForCatalog).map((m) => m.folder), ["telegram"]);
  for (const id of ["telegram", "dev.pill.telegram"]) assert.equal(A.catalogWaits(id), true, id);
  for (const id of ["aws", "dev.pill.aws", "github", "linear", "cloudflare", "flighty", "a-plugin-of-my-own", ""]) assert.equal(A.catalogWaits(id), false, id);
  // Off the manifest, not a name: any other one that signs in in the app waits as well.
  const next = { id: "dev.pill.next", auth: { legacy_provider: "old", providers: [{ id: "new", flow: "qr_code", telegram_auth: { modes: ["qr"] } }, { id: "old", flow: "api_key_guided" }] } };
  assert.equal(A.waitsForCatalog(next), true);
  assert.equal(A.waitsForCatalog({ ...next, auth: { flow: "api_key_guided" } }), false);
});

test("Connect and a new profile before the catalog: the wait under the frame's own title, then the ways the hub offers", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const [what, o, title] of [
    ["the first", CONNECT, "Connect Telegram"],
    ["another", { request: CONNECT.request }, "New Telegram profile"],
    ["a profile whose connection is gone", { connected: false, request: CONNECT.request }, "Connect Telegram"],
  ]) {
    for (const [features, ways] of [[[OFFERED], "frame:telegram_login,session_string"], [["app_version"], "frame:one way"]]) {
      const r = await openedSheet({ ...o, features });
      const at = `${what}, ${features}`;
      assert.deepEqual([r.stands(), r.wait.offered(), r.wait.title()], ["loading", false, title], at);
      // In while the sheet is still on its way up: it comes to rest first.
      r.reads[0].ok(r.answer);
      await settle();
      assert.equal(r.stands(), "loading", at);
      t.mock.timers.tick(320);
      await settle();
      assert.equal(r.stands(), ways, at);
      r.unwait();
      await settle();
      assert.deepEqual(r.said, { cancelled: 0, closed: 0 }, at);
      r.dispose();
    }
  }
  // The frame's title is made of the same two words.
  assert.match(source("settings/integrations/SetupSheet.tsx"), /titleOf\(\{ name: e\.name, kind: kind\(\), again, more: !first && hadProfiles \}\)/);
});

test("Connect with a catalog that fails, or never answers: said, tried again, and closed once", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const r = await openedSheet(CONNECT);
  t.after(() => r.dispose());
  t.mock.timers.tick(7_999);
  await settle();
  assert.equal(r.stands(), "loading");
  t.mock.timers.tick(1);
  await settle();
  assert.deepEqual([r.stands(), r.wait.offered(), r.wait.title()], ["retry", true, "Connect Telegram"]);
  r.wait.again();
  await settle();
  assert.deepEqual([r.stands(), r.wait.offered(), r.reads.length], ["loading", true, 2], "sent past the one never answered");
  r.reads[1].no();
  await settle();
  assert.equal(r.stands(), "retry");
  r.wait.again();
  await settle();
  r.reads[2].ok(r.answer);
  await settle();
  assert.equal(r.stands(), "frame:telegram_login,session_string");
  const gone = await openedSheet(CONNECT);
  gone.sheet.close();
  gone.unwait();
  await settle();
  assert.deepEqual([gone.said.cancelled, gone.said.closed, gone.sheet.open()], [1, 1, false]);
  gone.dispose();
});

test("a way asked for that the bundled list does not have is waited for, whatever the integration", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const request of [{ integration: "aws", provider: "a_newer_way" }, { integration: "linear", provider: "a_newer_way" }]) {
    const r = await openedSheet({ profile: null, request });
    assert.equal(r.stands(), "loading", request.integration);
    t.mock.timers.tick(320);
    r.reads[0].ok(r.answer);
    await settle();
    assert.match(r.stands(), /^frame:/, "the hub's word is in: drawn, whatever it lists");
    r.dispose();
  }
});

test("the wait closed, or gone with its screen, ends the request once", async () => {
  const r = await openedSheet();
  r.sheet.close();
  r.unwait();
  await settle();
  assert.deepEqual([r.said.cancelled, r.said.closed, r.sheet.open()], [1, 1, false]);
  r.dispose();
  const gone = await openedSheet();
  gone.unwait();
  await settle();
  assert.deepEqual([gone.said.cancelled, gone.said.closed], [1, 1], "no old sheet is drawn by the next screen");
  gone.dispose();
});
