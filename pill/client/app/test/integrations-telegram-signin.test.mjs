// Telegram's own sign-in as `api.ts` reads and answers it, and its sheet's own checks (`#53416`): a login QR is that one
// address alone, a prompt is one of three kinds and heard once for each number, an answer goes to the session that asked
// and is never sent where the device would keep it, and a machine with no screen will do. No page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { FEATURES_STUB, load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const api = await load("settings/integrations/api", {
  ...FEATURES_STUB,
  "../../sync": "const send = (name, args) => ({ answer: Promise.resolve(globalThis.__tgHub(name, args)) }); const read = async () => ({}); const useHealth = () => ({}); const useRow = () => undefined; const useRows = () => []; const useRowsLoaded = () => true;",
  "@pill/sync": "const keptOffDevice = () => globalThis.__tgKeptOff !== false;",
  "../areaPage": "const shared = (f) => f;",
  "./roster.gen": "const BUNDLED_MANIFESTS = [];",
  "./catalog": "const buildCatalog = () => []; const osWord = (o) => o;",
  "./types": "const LEVELS = [];",
});
const URL_ = "tg://login?token=AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA";
const events = (state, seq, parsed = {}) => ({ ok: true, output: { kind: "integration_owner_step_events", session_id: "ostep_1", state, seq, parsed: { qr_seq: 0, ...parsed } } });

test("a login QR is that one address, whole", () => {
  assert.equal(api.telegramLogin(URL_), URL_);
  assert.deepEqual(api.foundOf({ qr_data: URL_, qr_seq: 2, expires_in_secs: 29 }), { qr: URL_, qrSeq: 2, expiresIn: 29 });
  for (const bad of ["", undefined, "tg://login?token=short", `${URL_}&x=1`, `${URL_}\n`, "tg://proxy?server=x&port=1", "javascript:alert(1)", `tg://login?token=${"a".repeat(257)}`]) {
    assert.equal(api.telegramLogin(bad), "", String(bad));
    assert.deepEqual(api.foundOf({ qr_data: bad, qr_seq: 1 }), {}, String(bad));
  }
});

test("a prompt is one of three kinds, numbered", () => {
  assert.deepEqual(api.foundOf({ prompt: { kind: "code", seq: 2, delivery: "Sent by SMS." } }), { prompt: { kind: "code", seq: 2, delivery: "Sent by SMS." } });
  for (const bad of [{ kind: "session", seq: 1 }, { kind: "code" }, { kind: "code", seq: 0 }, {}, null]) assert.deepEqual(api.foundOf({ prompt: bad }), {});
});

test("each prompt is heard once, and answered to its own session; nothing after it ended", async () => {
  const sent = [];
  let polls = 0;
  let release;
  const held = new Promise((r) => (release = r));
  globalThis.__tgHub = async (name, args) => {
    sent.push({ name, args });
    if (name === "integration.owner_step_start") return { ok: true, output: { session_id: "ostep_1" } };
    if (name === "integration.owner_step_input") return { ok: true, output: { session_id: args.session_id } };
    if (++polls <= 2) return events("running", 1, { prompt: { kind: "code", seq: 1 } });
    if (polls === 3) return events("running", 2, { prompt: { kind: "code", seq: 2, error: "That code is not right." } });
    await held;
    return events("done", 3);
  };
  const heard = [];
  const run = api.runOwnerStepStream({ integration: "telegram", mode: "phone" }, (f) => heard.push(f.prompt?.seq));
  while (heard.length < 2) await new Promise((r) => setTimeout(r, 5));
  assert.deepEqual(heard, [1, 2]);
  assert.equal(sent[0].args.mode, "phone");
  assert.equal((await run.answer("code", "48151")).ok, true);
  assert.deepEqual(sent.find((s) => s.name === "integration.owner_step_input").args, { session_id: "ostep_1", kind: "code", value: "48151" });
  release();
  assert.equal((await run.done).state, "done");
  const before = sent.length;
  assert.equal((await run.answer("code", "48151")).ok, false);
  assert.equal(sent.length, before, "nothing is sent once it ended");
});

test("an answer is never sent where this device would keep it", async () => {
  let asked = 0;
  globalThis.__tgHub = async () => (asked++, { ok: true, output: {} });
  globalThis.__tgKeptOff = false;
  try {
    const a = await api.ownerStepInput("ostep_1", "password", "hunter2");
    assert.equal(a.ok, false);
    assert.doesNotMatch(a.reason, /hunter2/);
    assert.equal(asked, 0);
  } finally {
    globalThis.__tgKeptOff = true;
  }
});

test("every word a sign-in can end with is said as it is, never hidden as code", async () => {
  const { plainWords } = await load("shell/refusals", {});
  const file = (rel) => readFileSync(resolve(SRC, "../../..", rel), "utf8");
  const driver = file("crates/node/src/integrations/telegram-auth-driver.py");
  const known = driver.slice(driver.indexOf("    known = {"), driver.indexOf("async def sign_in("));
  const ends = [...known.matchAll(/"[A-Za-z]+Error": "([^"]+)"/g), ...known.matchAll(/return "([^"]+)"/g), ...driver.matchAll(/raise Stop\("([^"]+)"\)/g)].map((m) => m[1]);
  assert.ok(ends.length >= 16, `the driver's own sentences are read: ${ends.length}`);
  const hub = [...file("crates/proto/src/integrations_exec.rs").matchAll(/TELEGRAM_NO_DEFAULT_APP: &str = "([^"]+)"/g)].map((m) => m[1]);
  assert.equal(hub.length, 1);
  for (const said of [...ends, ...hub, "Live studio runs a Pill from before Telegram sign-in: update Pill on that machine, then try again", "Telegram asks you to wait 5 minutes before trying again.", "Telegram did not finish the sign-in (KeyError)."])
    // One sentence loses its last stop; two or more keep it.
    assert.equal(plainWords(said, "FALLBACK"), /[.!?]\s/.test(said) ? said : said.replace(/\.$/, ""), said);
});

test("the sheet: a server with no screen will do, a phone starts on its number, and it is outlined by nothing", () => {
  const SHEET = source("settings/integrations/SetupSheet.tsx");
  const KINDS = source("settings/integrations/SetupKinds.tsx");
  assert.match(SHEET, /needsScreen = \(w: RawWay \| undefined\): boolean => SCREEN_KINDS\.has\(kindOf\(w\)\) && !w\?\.telegram_auth;/);
  assert.match(SHEET, /const screen = \(\) => needsScreen\(wayOf\(provider\(\)\)\);/);
  assert.match(KINDS, /if \(p\.x\.way\.telegram_auth\) return <TelegramKind x=\{p\.x\} \/>;/);
  const kind = KINDS.slice(KINDS.indexOf("function TelegramKind("), KINDS.indexOf("// ------------------------------------------------------------------ local_permission"));
  assert.match(kind, /<SealedSecretField\s+name=\{`Cloud password for/, "the cloud password is typed in the sealed field, never kept in a signal");
  // The plate and its place are flat for every tool that shows a QR, Telegram's among them.
  const CSS = source("design/integrations.css");
  for (const plate of [".um-int-qr", ".um-int-qr-loading"]) {
    const at = CSS.indexOf(`\n${plate} {`);
    assert.ok(at > 0, plate);
    assert.doesNotMatch(CSS.slice(at, CSS.indexOf("\n}", at)), /\bborder: |box-shadow/, plate);
  }
  assert.match(CSS, /\.um-int-tg \.um-int-status \{\n  border: 0;/);
  const roster = source("settings/integrations/roster.gen.ts");
  assert.match(roster, /"telegram_auth":\{"modes":\["qr","phone"\]\}/);
  // It asks for nothing and hands over no secret: Pill's own Telegram app is the only one.
  const login = JSON.parse(readFileSync(resolve(SRC, "../../../plugins/integrations/telegram/pill-plugin.json"), "utf8")).auth.providers.find((w) => w.id === "telegram_login");
  assert.deepEqual([login.fields, login.secrets], [undefined, undefined]);
  assert.match(roster, /"id":"telegram_login","name":"QR code or phone","note":"[^"]*","flow":"qr_code","telegram_auth":\{"modes":\["qr","phone"\]\}\}/);
  assert.doesNotMatch(kind, /api_id|api_hash|useInputs|secrets:/);
  // What stands under a field is a sentence, whoever said it: the sheet's check, the hub's refusal, Telegram's own word.
  assert.match(kind, /return asSentence\(miss\(\) \|\| \(q && edited\(\) !== q\.seq && !busy\(\) \? \(q\.error \?\? ""\) : ""\)\);/);
  assert.equal(kind.match(/miss\(\)/g).length, 1, "never drawn past it");
});

test("a machine's own word on the sign-in: false only where the hub says so", () => {
  const caps = (c) => api.readCatalogAnswer({ entries: [], node_capabilities: { nod_a: { online: true, ...c } } }).capabilities.nod_a;
  assert.deepEqual([caps({}).telegram_auth, caps({ telegram_auth: true }).telegram_auth, caps({ telegram_auth: false }).telegram_auth], [true, true, false], "a hub from before it says nothing: never read as an old machine");
  const said = source("settings/integrations/api.ts").match(/return (!c\?\.online \? [^;]+);/)?.[1];
  const lack = new Function("c", `return ${said}`);
  assert.deepEqual([undefined, { online: false, telegram_auth: false }, { online: true, telegram_auth: false }, { online: true, telegram_auth: true }, { online: true, telegram_auth: true, telegram_default_app: true }].map(lack), ["", "", "update", "app", ""]);
});

test("the sheet: QR or phone is its one switch, and the session string a quiet line that goes through the sheet's own pick", () => {
  const SHEET = source("settings/integrations/SetupSheet.tsx");
  const KINDS = source("settings/integrations/SetupKinds.tsx");
  const kind = KINDS.slice(KINDS.indexOf("function TelegramKind("), KINDS.indexOf("// ------------------------------------------------------------------ local_permission"));
  assert.equal(kind.match(/<Seg\b/g)?.length, 1);
  // Stripe Link's switches and every other integration's choice are drawn as before; Telegram's own way draws no choice over it.
  assert.match(SHEET, /\) : quiet \? \(\s*backTo\(\) \? <WayLine back [^\n]+ onPick=\{\(\) => pickWay\(quiet\.main\.id \?\? ""\)\} \/> : null\s*\) : \(\s*<WaysChoice/);
  // The way back is never to one the member may not take, nor a machine that cannot.
  assert.match(SHEET, /const backTo = \(\) => \(quiet && provider\(\) === quiet\.other\.id && openWays\(\)\.some\(\(w\) => w\.id === quiet\.main\.id\) && !telegramLack\(host\(\)\) \? quiet\.main : undefined\);/);
  // The foot reads the machines as one word, never their list, which is new at every beat of their health.
  const foot = SHEET.slice(SHEET.indexOf("  const foot = () => {"), SHEET.indexOf("  // The kind is drawn again from the start for each way"));
  assert.doesNotMatch(foot, /nowhere\(\)|stranded\(\)|[^a-zA-Z]gone\(\)|elig\(\)/);
  assert.match(kind, /const without = createMemo\(/);
  // Drawn only before it waits, and never beside the foot's own on a machine without the app.
  assert.match(kind, /const w = working\(x\) \|\| without\(\) \? undefined : other\(\);\n\s*return w \? <WayLine [^\n]+ onPick=\{\(\) => x\.pick\(w\.id!\)\} \/> : null;/);
  assert.match(kind, /if \(without\(\)\) return other\(\) \? \{ label: useWay\(other\(\)!\), on: \(\) => x\.pick\(other\(\)!\.id!\) \} : null;/);
});
