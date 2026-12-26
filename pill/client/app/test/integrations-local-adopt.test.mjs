// "Use existing sign-in on Studio" (waves/integrations #63974): the pure half (localAdopt.ts), and what its panel, the
// sheet and the hub must agree on. No page here; the sheet on a real hub and node is integrations-local-adopt-e2e.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const REPO = resolve(SRC, "../../..");
const L = await load("settings/integrations/localAdopt");
const text = (path) => readFileSync(resolve(REPO, path), "utf8");
const manifest = (id) => JSON.parse(text(`plugins/integrations/${id}/pill-plugin.json`));
const CAN = { local_signin_adopt: true, online: true };

test("the sources are the machine's own closed list, each for its integration and way in", () => {
  const rust = text("crates/proto/src/integrations_exec.rs");
  const own = /pub enum LocalSigninSource \{([\s\S]*?)\n\}/.exec(rust)[1];
  const names = [...own.matchAll(/^ {4}([A-Z]\w+),/gm)].map((m) => m[1]).filter((n) => n !== "Unknown");
  const snake = (n) => n.replace(/([a-z])([A-Z])/g, "$1_$2").toLowerCase();
  assert.deepEqual(Object.values(L.ADOPT_SOURCES).map((s) => s.source).sort(), names.map(snake).sort());
  for (const [id, s] of Object.entries(L.ADOPT_SOURCES)) {
    const variant = names.find((n) => snake(n) === s.source);
    assert.ok(rust.includes(`Self::${variant} => "${id}",`), `${id} is ${variant}'s`);
    const { providers: ways, legacy_provider: legacy } = manifest(id).auth;
    if ((ways?.length ?? 0) > 1) assert.ok(ways.some((w) => w.id === (s.way ?? legacy)), `${id}: a way where there are several`);
    if (s.way) assert.ok(ways.some((w) => w.id === s.way) && rust.includes(`Self::${variant} => Some("${s.way}")`), `${id}: ${s.way}`);
  }
});

test("a machine is looked on only where the hub offers it, the machine can and is on, and the integration has one", () => {
  const base = { integration: "github", offered: true, machine: CAN };
  assert.equal(L.mayLook(base), true);
  for (const not of [{ offered: false }, { machine: undefined }, { machine: {} }, { machine: { local_signin_adopt: false, online: true } }, { machine: { ...CAN, online: false } }, { integration: "gitlab" }, { integration: "constructor" }]) {
    assert.equal(L.mayLook({ ...base, ...not }), false, JSON.stringify(not));
  }
});

test("a profile signed in again is offered one only where it signs in that way and keeps no values of its own", () => {
  const base = { integration: "aws", offered: true, machine: CAN, legacyWay: "access_key" };
  assert.equal(L.mayLook({ ...base, again: {}, ownWay: "access_key" }), true);
  assert.equal(L.mayLook({ ...base, again: {}, ownWay: "sso" }), false);
  assert.equal(L.mayLook({ ...base, again: { fields: { access_key_id: "AKIA" } }, ownWay: "access_key" }), false);
  assert.equal(L.mayLook({ ...base, integration: "github", legacyWay: undefined, again: { fields: {} }, ownWay: "" }), true);
  assert.equal(L.mayLook({ ...base, integration: "cloudflare", legacyWay: "api_token", again: {}, ownWay: "oauth" }), true, "its own way over the pasted one");
  assert.equal(L.mayLook({ ...base, integration: "dia", again: {}, ownWay: "" }), false, "said once, as it is connected");
});

test("what was found is said as facts, and never a token or a path", () => {
  const f = L.foundOn("github", "n1", { found: true, source_label: "GitHub CLI", account_hint: "octocat" });
  assert.deepEqual(L.adoptFacts("github", f, { machine: "Studio" }), [{ k: "Source", v: "GitHub CLI" }, { k: "Account", v: "octocat" }, { k: "Stored", v: "Isolated on Studio" }]);
  const aws = L.foundOn("aws", "n1", { found: true, source_label: "AWS CLI", provider_hint: "access_key", detail: "temporary" });
  assert.deepEqual(L.adoptFacts("aws", aws, { machine: "Studio", way: { name: "Access key" } }).map((x) => x.k), ["Source", "Sign-in", "Keys", "Stored"]);
  const tail = L.foundOn("tailscale", "n1", { found: true, source_label: "Tailscale", detail: "running" });
  assert.deepEqual(L.adoptFacts("tailscale", tail, { machine: "Studio" }).at(-1), { k: "Status", v: "Running" });
  const dia = L.foundOn("dia", "n1", { found: true, source_label: "Dia", detail: "set_up" });
  assert.equal(dia.adopts, false);
  for (const said of [undefined, {}, { found: false, source_label: "GitHub CLI" }, { found: true }]) assert.equal(L.foundOn("github", "n1", said), null);
  for (const no of ["eyJhbGciOi", "a.b.c", "/home/jane", "C:\\Users\\jane", "gho_0123456789012345678901234567890123456789", 7, "x y ".repeat(40)]) assert.equal(L.adoptAccount(no), "", String(no));
  assert.equal(L.adoptAccount(" jane.doe@mail.example.com\u202e "), "jane.doe@mail.example.com");
  assert.equal(L.adoptTitle("Studio"), "Found on Studio");
  assert.equal(L.adoptLabel("Studio"), "Use existing sign-in on Studio");
  assert.equal(L.adoptLabel("Studio", true), "Check again");
});

test("another machine chosen lets go of what was found at once, and a late answer for the last is dropped", async () => {
  const shown = [];
  const answers = {};
  const look = L.looks({ integration: "github", show: (f) => shown.push(f?.node ?? null), detect: (node) => new Promise((r) => (answers[node] = () => r({ ok: true, output: { found: true, source_label: "GitHub CLI" } }))) });
  const a = look.look("a");
  const b = look.look("b");
  answers.b();
  await b;
  answers.a();
  await a;
  assert.deepEqual(shown, [null, null, "b"]);
  await look.look("");
  assert.deepEqual(shown.slice(3), [null], "none chosen: nothing asked");
  const c = look.look("c");
  look.stop();
  answers.c();
  await c;
  assert.equal(shown.at(-1), null, "the sheet gone, nothing is shown");
});

test("a look that fails says nothing", async () => {
  const shown = [];
  for (const detect of [async () => ({ ok: false, reason: "Studio is away" }), async () => { throw new Error("gone"); }]) {
    await L.looks({ integration: "github", show: (f) => shown.push(f), detect }).look("a");
  }
  assert.deepEqual(shown, [null, null]);
});

test("nothing is copied but by the press, and the copy's check is the machine's: no test of the sheet's own", () => {
  const sheet = readFileSync(resolve(SRC, "settings/integrations/SetupSheet.tsx"), "utf8");
  assert.equal(sheet.match(/profileLocalSigninAdopt\(/g).length, 1);
  const panel = readFileSync(resolve(SRC, "settings/integrations/LocalAdoptPanel.tsx"), "utf8");
  assert.ok(!panel.includes("profileLocalSigninAdopt"));
  assert.equal(panel.match(/o\.run\(/g).length, 1);
  const api = readFileSync(resolve(SRC, "settings/integrations/api.ts"), "utf8");
  for (const name of ["localSigninDetect", "profileLocalSigninAdopt", "profileLocalSigninCancel"]) assert.ok(!/path|secret|token/.test(api.slice(api.indexOf(`export const ${name}`)).split("});")[0].split("=>")[1]), `${name} names no path and no secret`);
});

test("a press stays on the machine it named, from the install to the copy", () => {
  const sheet = readFileSync(resolve(SRC, "settings/integrations/SetupSheet.tsx"), "utf8");
  const run = sheet.slice(sheet.indexOf("const run = async (f: Flow)"), sheet.indexOf("if (f.step) {"));
  assert.match(run, /const at = f\.adopts\?\.node;/);
  assert.match(run, /await install\(at\)/);
  assert.match(run, /await connection\(f\.adopts\?\.way, at\)/);
  assert.match(run, /\{ way: f\.adopts\.way, node: f\.adopts\.node \}/);
  const adopts = run.slice(run.indexOf("if (f.adopts) {"));
  assert.ok(!adopts.includes("host()"), adopts);
  assert.match(adopts, /if \(strayed\(\)\) return fell\(\(\) => fail\(STRAYED\)\);\s*f\.adopts\.verifying\(\);\s*const press = \{ integration: e\.id, profile: id, node: f\.adopts\.node, attempt: attemptId\(\) \};/);
  // Whatever machine connects meanwhile: the sheet's own is the one pressed for.
  assert.match(sheet, /run: \(f, phase, missed\) => \{\s*\/\/[^\n]*\n\s*setPicked\(f\.node\);/);
});

test("closing the sheet stops the press on its machine first, then takes back what the sheet made", () => {
  const sheet = readFileSync(resolve(SRC, "settings/integrations/SetupSheet.tsx"), "utf8");
  const body = (name) => sheet.slice(sheet.indexOf(`const ${name} = (`), sheet.indexOf("\n  };", sheet.indexOf(`const ${name} = (`)));
  const off = body("letGo");
  assert.ok(off.indexOf("stopAdopting()") > 0 && off.indexOf("stopAdopting()") < off.indexOf("undo()"));
  // Every way out of it before it is done: a close, and another integration set up in its stead.
  for (const out of ["callOff", "switchTo"]) assert.match(body(out), /\n {4}letGo\(\);/, out);
  // The hub keeps whose sign-in it is with the check that passed: the sheet never writes it after.
  assert.match(sheet, /if \(id && m\.account && !m\.accountKept &&/);
  const ids = new Set(Array.from({ length: 50 }, () => L.attemptId()));
  assert.equal(ids.size, 50);
  for (const id of ids) assert.match(id, /^[0-9a-f]{32}$/);
});

test("while the sheet waits, is done or asks to raise a level, no sign-in already on the machine is drawn or pressed", () => {
  const panel = readFileSync(resolve(SRC, "settings/integrations/LocalAdoptPanel.tsx"), "utf8");
  assert.match(panel, /f\.node === o\.host\(\) && \(o\.idle\(\) \|\| running\(\)\) \? f : null/, "drawn only then");
  assert.match(panel, /if \(!f\?\.adopts \|\| busy \|\| !o\.idle\(\)\) return;/, "pressed only then");
});

test("Your Browser's sheet looks for no sign-in of Dia's: its chips say already that the machine has it", () => {
  const sheet = readFileSync(resolve(SRC, "settings/integrations/SetupSheet.tsx"), "utf8");
  assert.match(sheet, /useLocalAdopt\(\{\n(?: *\/\/[^\n]*\n)? *integration: props\.unified \? "" : e\.id,/);
  assert.equal(L.mayLook({ integration: "", offered: true, machine: CAN }), false, "none named: no machine is asked");
  assert.equal(L.mayLook({ integration: "dia", offered: true, machine: CAN }), true, "so it is the sheet that leaves it out");
});

test("the hub's reasons are shown as they are written, a machine named as people name one included", async () => {
  const { failureCopy } = await load("settings/integrations/failureCopy");
  for (const machine of ["Studio", "Abdullah’s MacBook Pro", "build-01.lan"]) {
    for (const said of [
      `The GitHub CLI sign-in on ${machine} has expired or was revoked. Renew it there, or sign in below.`,
      `Pill couldn't check the GitHub CLI sign-in on ${machine}. Check again, or sign in below.`,
      `Pill couldn't safely read the Google Cloud CLI sign-in on ${machine}. Sign in to Google Cloud below.`,
      `GitHub is not installed on ${machine}. Check again to add it, or sign in below.`,
    ]) {
      assert.equal(failureCopy(said, "GitHub did not connect.", "hub").summary, said);
    }
  }
});
