// §15.3, a live sign-in (`integration.owner_step_start` / `_poll` / `_cancel`) as `api.ts` runs it: what the machine
// finds reaches the sheet while the step still waits, every refresh of a QR counts, a cancel ends it on the machine
// whether the start is still on its way or the session runs, and a hub or a machine from before live sign-ins is told
// apart so the sheet runs the one-shot step instead. No page: `api.ts` compiled with the line to the hub stood in for.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { FEATURES_STUB, load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));

// The hub's line, stood in for: each command goes to `globalThis.__osHub(name, args)`, which answers (or waits).
const HUB = {
  ...FEATURES_STUB,
  "../../sync": "const send = (name, args) => ({ answer: Promise.resolve(globalThis.__osHub(name, args)) }); const read = async () => ({}); const hubTakesSignInCodes = () => true; const useHealth = () => ({}); const useRow = () => undefined; const useRows = () => []; const useRowsLoaded = () => true;",
  "@pill/sync": "const keptOffDevice = () => true;",
  "../shared": "const shared = (f) => f;",
  "./roster.gen": "const BUNDLED_MANIFESTS = [];",
  "./catalog": "const buildCatalog = () => []; const osWord = (o) => o;",
  "./types": "const LEVELS = [];",
};
const api = await load("settings/integrations/api", HUB);

const tick = () => new Promise((r) => setTimeout(r, 5));
const A = Array(10).fill("█▀▀▀▀▀█ ▄▄ █▀▀▀▀▀█").join("\n");
const B = Array(10).fill("█▄▄▄▄▄█ ▀▀ █▄▄▄▄▄█").join("\n");

/** A hub that answers from a script: the start, then each poll in turn; every command kept. */
function hub(polls, { start = { ok: true, output: { kind: "integration_owner_step_started", session_id: "ostep_1" } } } = {}) {
  const sent = [];
  let i = 0;
  globalThis.__osHub = async (name, args) => {
    sent.push({ name, args });
    if (name === "integration.owner_step_start") return typeof start === "function" ? start() : start;
    if (name === "integration.owner_step_cancel") return { ok: true, output: { kind: "integration_owner_step_cancelled", session_id: args.session_id, cancelled: true } };
    if (name === "integration.owner_step_poll") {
      const next = polls[Math.min(i++, polls.length - 1)];
      return typeof next === "function" ? next(args) : next;
    }
    return { ok: false, reason: `unexpected ${name}` };
  };
  return sent;
}
const events = (state, seq, parsed = {}, more = {}) => ({ ok: true, output: { kind: "integration_owner_step_events", session_id: "ostep_1", state, seq, parsed: { qr_seq: 0, ...parsed }, ...more } });

test("a device code reaches the sheet while the step still runs, then the session ends done", async () => {
  const sent = hub([
    events("running", 2, { device_code: "WXYZ-1234", verification_uri: "https://github.com/login/device", expires_in_secs: 900 }),
    events("running", 2, { device_code: "WXYZ-1234", verification_uri: "https://github.com/login/device", expires_in_secs: 900 }),
    events("done", 4, { device_code: "WXYZ-1234", verification_uri: "https://github.com/login/device", expires_in_secs: 900 }, { exit_code: 0 }),
  ]);
  const heard = [];
  const run = api.runOwnerStepStream({ integration: "github", profile: "ipr_1", node: "nod_1" }, (f) => heard.push(f));
  const end = await run.done;
  assert.equal(end.state, "done");
  assert.equal(end.exitCode, 0);
  assert.deepEqual(heard, [{ code: "WXYZ-1234", url: "https://github.com/login/device", expiresIn: 900 }], "heard once, when it changed, before the end");
  assert.deepEqual(sent[0], { name: "integration.owner_step_start", args: { integration_id: "github", step: "login", profile_id: "ipr_1", node_id: "nod_1" } });
  const polls = sent.filter((s) => s.name === "integration.owner_step_poll").map((s) => s.args);
  assert.deepEqual(polls.map((p) => p.after_seq), [0, 2, 2], "each poll asks after the last event it read");
  assert.ok(polls.every((p) => p.session_id === "ostep_1" && p.wait_ms === api.OWNER_STEP_WAIT_MS));
  assert.ok(!sent.some((s) => s.name === "integration.owner_step_cancel"), "nothing to call off once it ended");
  run.cancel();
  await tick();
  assert.ok(!sent.some((s) => s.name === "integration.owner_step_cancel"), "a cancel after the end sends nothing");
});

test("each new QR is heard as it replaces the last; the expired end is said", async () => {
  hub([events("running", 1, { qr_data: A, qr_seq: 1 }), events("running", 3, { qr_data: B, qr_seq: 2 }), events("expired", 4, { qr_data: B, qr_seq: 2 }, { error: "wacli timed out after 900s" })]);
  const heard = [];
  const end = await api.runOwnerStepStream({ integration: "wacli" }, (f) => heard.push(f)).done;
  assert.deepEqual(
    heard.map((f) => [f.qrSeq, f.qr === A ? "A" : f.qr === B ? "B" : "?"]),
    [
      [1, "A"],
      [2, "B"],
    ],
  );
  assert.equal(end.state, "expired");
  assert.equal(end.reason, "wacli timed out after 900s");
});

test("a cancel while the session runs ends it on the machine at once; one while the start is on its way, once it lands", async () => {
  // Running: the poll waits on the machine; the cancel is sent while it waits.
  let release;
  const sent = hub([() => new Promise((r) => (release = () => r(events("running", 1))))]);
  const run = api.runOwnerStepStream({ integration: "github" }, () => {});
  for (let i = 0; i < 20 && !release; i++) await tick();
  assert.ok(release, "a poll waits");
  run.cancel();
  run.cancel();
  await tick();
  assert.deepEqual(
    sent.filter((s) => s.name === "integration.owner_step_cancel").map((s) => s.args),
    [{ session_id: "ostep_1" }],
    "sent once, while the poll still waits",
  );
  release();
  assert.equal((await run.done).state, "cancelled");
  assert.equal(sent.filter((s) => s.name === "integration.owner_step_poll").length, 1, "no poll after the cancel");

  // Starting: called off before the hub answered the start; ended on the machine once its id is known.
  let started;
  const sent2 = hub([events("running", 1)], { start: () => new Promise((r) => (started = () => r({ ok: true, output: { session_id: "ostep_1" } }))) });
  const early = api.runOwnerStepStream({ integration: "github" }, () => {});
  for (let i = 0; i < 20 && !started; i++) await tick();
  early.cancel();
  assert.ok(!sent2.some((s) => s.name === "integration.owner_step_cancel"), "nothing to name yet");
  started();
  assert.equal((await early.done).state, "cancelled");
  assert.deepEqual(sent2.filter((s) => s.name === "integration.owner_step_cancel").map((s) => s.args), [{ session_id: "ostep_1" }]);
  assert.ok(!sent2.some((s) => s.name === "integration.owner_step_poll"), "never polled");
});

test("a hub or a machine from before live sign-ins is told apart; a refused poll ends it; a lost one is tried again", async () => {
  hub([], { start: { ok: false, reason: "Studio runs a pill.dev from before live sign-in sessions: update pill.dev on that machine, then retry" } });
  assert.deepEqual(await api.runOwnerStepStream({ integration: "github" }, () => {}).done, { state: "failed", found: {}, reason: "Studio runs a pill.dev from before live sign-in sessions: update pill.dev on that machine, then retry", legacy: true });
  hub([], { start: { ok: false, reason: "`integration.owner_step_start`: unknown variant `integration.owner_step_start`" } });
  assert.equal((await api.runOwnerStepStream({ integration: "github" }, () => {}).done).legacy, true, "an older hub reads it as a command it does not know");
  hub([], { start: { ok: false, reason: "an integration's setup is the owner's alone" } });
  assert.equal((await api.runOwnerStepStream({ integration: "github" }, () => {}).done).legacy, false);
  hub([{ ok: false, reason: "that sign-in session is not running: start it again" }]);
  const refused = await api.runOwnerStepStream({ integration: "github" }, () => {}).done;
  assert.deepEqual([refused.state, refused.reason], ["failed", "that sign-in session is not running: start it again"]);
  // A poll that never reached the hub (a reconnect): tried again, and the session read on.
  const sent = hub([{ ok: false, reason: "" }, events("done", 2, {}, { exit_code: 0 })]);
  assert.equal((await api.runOwnerStepStream({ integration: "github" }, () => {}).done).state, "done");
  assert.equal(sent.filter((s) => s.name === "integration.owner_step_poll").length, 2);
});

test("only an https page, a code that reads as one and a QR in block art reach the sheet", () => {
  assert.deepEqual(api.foundOf({ device_code: "WXYZ-1234", verification_uri: "https://github.com/login/device", qr_seq: 0 }), { code: "WXYZ-1234", url: "https://github.com/login/device" });
  for (const url of ["http://github.com/login/device", "javascript:alert(1)", "https://x y", "file:///etc/passwd"]) assert.deepEqual(api.foundOf({ verification_uri: url }), {}, url);
  assert.deepEqual(api.foundOf({ device_code: "<img src=x>" }), {});
  assert.deepEqual(api.foundOf({ qr_data: "not a qr", qr_seq: 3 }), {});
  assert.deepEqual(api.foundOf({ qr_data: A, qr_seq: 3, expires_in_secs: 60 }), { qr: A, qrSeq: 3, expiresIn: 60 });
  assert.deepEqual(api.foundOf(undefined), {});
});

test("Review 1 P1-1: a QR printed as its payload (wacli --qr-format text) reaches the sheet; anything else does not", () => {
  const PAYLOAD = "2@AbCdEf123456,bm9pc2Uta2V5LW9uZQ==,aWRlbnRpdHkta2V5,YWR2LW9uZQ==";
  assert.deepEqual(api.foundOf({ qr_data: PAYLOAD, qr_seq: 2 }), { qr: PAYLOAD, qrSeq: 2 });
  for (const bad of ["2@a,b", "2@a,b,c d", "<svg onload=x>", `2@${"a".repeat(1100)},b,c`]) assert.deepEqual(api.foundOf({ qr_data: bad, qr_seq: 1 }), {}, bad);
});

test("itm_01MA7KBN3MNKNZXSTJW38FBPSA: WhatsApp's universal-link QR (wacli v0.28) reaches the sheet whole; each refresh counts; no other address does", () => {
  const LINK = "https://wa.me/settings/linked_devices#2@AbCdEf123456,bm9pc2Uta2V5LW9uZQ==,aWRlbnRpdHkta2V5,YWR2LW9uZQ==,9";
  const NEXT = "https://wa.me/settings/linked_devices#2@ZyXwVu654321,bm9pc2Uta2V5LW9uZQ==,aWRlbnRpdHkta2V5,YWR2LW9uZQ==,9";
  assert.deepEqual(api.foundOf({ qr_data: LINK, qr_seq: 1 }), { qr: LINK, qrSeq: 1 });
  assert.deepEqual(api.foundOf({ qr_data: NEXT, qr_seq: 2 }), { qr: NEXT, qrSeq: 2 });
  const payload = LINK.split("#")[1];
  for (const bad of [
    "https://wa.me/settings/linked_devices#",
    "https://wa.me/settings/linked_devices#2@a,b",
    `http://wa.me/settings/linked_devices#${payload}`,
    `https://evil.example/settings/linked_devices#${payload}`,
    `https://wa.me.evil.example/settings/linked_devices#${payload}`,
    `https://wa.me/settings/linked_devices?x=1#${payload}`,
    `https://wa.me/settings/linked_devices#${payload} x`,
    `https://wa.me/settings/linked_devices#${payload}\n${payload}`,
    `javascript:alert(1)//${payload}`,
    `https://wa.me/settings/linked_devices#2@${"a".repeat(1000)},b,c`,
  ]) assert.deepEqual(api.foundOf({ qr_data: bad, qr_seq: 1 }), {}, bad);
});

test("Review 1 Minor 8: a session given up on after polls that never reached the hub is ended on the machine too", async () => {
  const sent = hub([{ ok: false, reason: "" }, { ok: false, reason: "" }, { ok: false, reason: "" }]);
  const end = await api.runOwnerStepStream({ integration: "github" }, () => {}).done;
  assert.equal(end.state, "failed");
  assert.deepEqual(sent.filter((s) => s.name === "integration.owner_step_cancel").map((s) => s.args), [{ session_id: "ostep_1" }]);
});

test("a pasted code goes to the live session waiting for it, once it runs and only while it does", async () => {
  let release;
  const sent = hub([events("running", 1, { verification_uri: "https://accounts.google.com/o/oauth2/auth?x=1" }), () => new Promise((r) => (release = () => r(events("done", 2, {}, { exit_code: 0 }))))]);
  const base = globalThis.__osHub;
  globalThis.__osHub = async (name, args) => (name === "integration.owner_step_input" ? (sent.push({ name, args }), { ok: true, output: { kind: "integration_owner_step_input_accepted", session_id: args.session_id } }) : base(name, args));
  const run = api.runOwnerStepStream({ integration: "gcp" }, () => {});
  assert.deepEqual(await run.input("early"), { ok: false, reason: "" }, "no session to give it to yet");
  for (let i = 0; i < 40 && !release; i++) await tick();
  assert.equal((await run.input("4/0Ab")).ok, true);
  release();
  assert.equal((await run.done).state, "done");
  assert.equal((await run.input("late")).ok, false, "it has ended");
  assert.deepEqual(sent.filter((s) => s.name === "integration.owner_step_input").map((s) => s.args), [{ session_id: "ostep_1", code: "4/0Ab" }]);
});

test("a sign-in's second step carries its code, its own way in and nothing it was not given", async () => {
  const sent = [];
  globalThis.__osHub = async (name, args) => (sent.push({ name, args }), { ok: true, output: { kind: "integration_owner_step", ok: args.code === "right", exit_code: 0 } });
  assert.equal((await api.ownerStepComplete({ integration: "firebase", profile: "ipr_1", provider: "browser", node: "nod_1", code: "right" })).ok, true);
  assert.equal((await api.ownerStepComplete({ integration: "firebase", code: "wrong" })).ok, false, "the program's own no is a refusal");
  assert.deepEqual(sent, [
    { name: "integration.owner_step", args: { integration_id: "firebase", step: "login_complete", profile_id: "ipr_1", provider: "browser", node_id: "nod_1", code: "right" } },
    { name: "integration.owner_step", args: { integration_id: "firebase", step: "login_complete", code: "wrong" } },
  ]);
});

test("a code is never sent where this device would keep it: neither way, whichever of the two the sync engine keeps", async () => {
  for (const kept of ["integration.owner_step_input", "integration.owner_step"]) {
    const unsafe = await load("settings/integrations/api", {
      "../../sync": "const send = (name, args) => ({ answer: Promise.resolve(globalThis.__osHub(name, args)) }); const read = async () => ({}); const hubTakesSignInCodes = () => true; const useHealth = () => ({}); const useRow = () => undefined; const useRows = () => []; const useRowsLoaded = () => true;",
      "@pill/sync": `const keptOffDevice = (name) => name !== ${JSON.stringify(kept)};`,
      "../shared": "const shared = (f) => f;",
      "./roster.gen": "const BUNDLED_MANIFESTS = [];",
      "./catalog": "const buildCatalog = () => []; const osWord = (o) => o;",
      "./types": "const LEVELS = [];",
    });
    globalThis.__osHub = async (name) => assert.fail(`${name} was sent`);
    for (const answer of [await unsafe.ownerStepCode({ session: "ostep_1", code: "4/0Ab" }), await unsafe.ownerStepComplete({ integration: "firebase", code: "4/0Ab" })]) {
      assert.equal(answer.ok, false);
      assert.match(answer.reason, /Update Pill/);
    }
  }
});

test("a program's ending is read as its exit code or signal alone only where it says no more", () => {
  for (const bare of ["", "  ", "gcloud ended with exit code 1", "cf ended with exit code 1", "/usr/bin/gcloud ended with exit code 1", "exit code 1", "exited with code 2", "Exit status: 1", "code 1", "failed with exit code -1.", "gcloud was ended by a signal", "uber was ended by a signal", "/usr/bin/uber was ended by a signal"]) assert.equal(api.bareExit(bare), true, bare);
  for (const said of ["The network connection was lost while signing in", "gcloud ended with exit code 1: could not reach accounts.google.com", "gcloud was ended by a signal: out of memory", "could not connect: exit code 7"]) assert.equal(api.bareExit(said), false, said);
});

test("a program killed is told apart from one that ended by itself, and from one that says why", () => {
  for (const bare of ["gh was ended by a signal", "/usr/bin/uber was ended by a signal", "it was ended by a signal", " wacli was ended by a signal. "]) assert.equal(api.killed(bare), true, bare);
  for (const said of ["", "gh ended with exit code 1", "gcloud was ended by a signal: out of memory", "gcloud was ended by a signal\nout of memory", "The network connection was lost while signing in"]) assert.equal(api.killed(said), false, said);
});

test("a second step the hub gives neither an error nor an exit code was killed, and is said as a live session says it", async () => {
  const answers = { killed: { exit_code: null }, unsaid: {}, wrong: { exit_code: 1 }, away: { exit_code: null, error: "Studio is away" } };
  globalThis.__osHub = async (_, args) => ({ ok: true, output: { kind: "integration_owner_step", ok: false, ...answers[args.code] } });
  const reason = async (code) => (await api.ownerStepComplete({ integration: "firebase", code })).reason;
  assert.deepEqual([await reason("killed"), await reason("unsaid"), await reason("wrong"), await reason("away")], ["it was ended by a signal", "it was ended by a signal", "", "Studio is away"]);
  assert.equal(api.killed(await reason("killed")), true);
  // Said in the app's language, it is still known for what it is, and so is the hub's own English.
  const catalogs = 'import { words as CN } from "./catalogs/zh-CN/index"; import { words as TW } from "./catalogs/zh-TW/index"; const wordsOf = (l, n) => ({ "zh-CN": CN, "zh-TW": TW })[l]?.[n];';
  const [L, there] = await loadMany(["i18n/current", "settings/integrations/api"], { ...HUB, "./catalogs": catalogs });
  for (const [locale, words] of [["zh-CN", "因收到信号而终止"], ["zh-TW", "因收到訊號而終止"]]) {
    L.localeReadBy(() => locale);
    const said = (await there.ownerStepComplete({ integration: "firebase", code: "killed" })).reason;
    assert.deepEqual([said, there.killed(said), there.bareExit(said), there.killed("gh was ended by a signal"), there.killed("Studio is away")], [words, true, true, true, false], locale);
  }
});

test("a one-shot sign-in the hub gives neither an error nor an exit code was killed; a check that says nothing still says nothing", async () => {
  const answers = { killed: { exit_code: null }, unsaid: {}, wrong: { exit_code: 1 }, away: { exit_code: null, error: "Studio is away" } };
  globalThis.__osHub = async (_, args) => ({ ok: true, output: { kind: "integration_owner_step", ok: false, ...answers[args.profile_id] } });
  const reasons = (step) => Promise.all(Object.keys(answers).map(async (profile) => (await api.ownerStep({ integration: "bitwarden", step, profile })).reason));
  assert.deepEqual(await reasons("login"), ["it was ended by a signal", "it was ended by a signal", "", "Studio is away"]);
  // The sheet's own look passes over a check with no reason (LocalKind's `probe`): one killed is never a refusal to show.
  assert.deepEqual(await reasons("probe"), ["", "", "", "Studio is away"]);
  // A line lost on the way is no program killed; one that passed is handed on as it came.
  globalThis.__osHub = async () => ({ ok: false, reason: "" });
  assert.equal(api.killed((await api.ownerStep({ integration: "bitwarden", step: "login" })).reason), false);
  globalThis.__osHub = async () => ({ ok: true, output: { kind: "integration_owner_step", ok: true, exit_code: 0, stdout: "done" } });
  assert.deepEqual(await api.ownerStep({ integration: "bitwarden", step: "login" }), { ok: true, output: { kind: "integration_owner_step", ok: true, exit_code: 0, stdout: "done" } });
});

test("a session's short name reaches the sheet only where it reads as one", () => {
  assert.deepEqual(api.foundOf({ session_hint: "9F3A1", verification_uri: "https://auth.firebase.tools/login" }), { url: "https://auth.firebase.tools/login", session: "9F3A1" });
  for (const bad of ["abc", "A".repeat(17), "<b>9F3A1</b>", "9F 3A1", 9, null]) assert.deepEqual(api.foundOf({ session_hint: bad }), {}, String(bad));
});

test("the sheet runs a device code's and a QR's login live, and ends it on the machine however the wait ends", () => {
  const SHEET = source("settings/integrations/SetupSheet.tsx");
  const KINDS = source("settings/integrations/SetupKinds.tsx");
  for (const k of ["DeviceKind", "QrKind"]) {
    const at = KINDS.indexOf(`function ${k}`);
    const body = KINDS.slice(at, KINDS.indexOf("\nfunction ", at + 10));
    assert.match(body, /step: "login",\s*stream: true/, `${k} runs its login live`);
    assert.match(body, /alt: \(\) => \(working\(x\) \? waits\.stop : null\)/, `${k}: "Stop waiting" while it waits, the code shown or not`);
  }
  // Each way a wait ends calls the live session off: a stage moved on ("Stop waiting", a code run out), the sheet
  // closed or taken down, another way in chosen.
  assert.match(SHEET, /const to = \(s: Stage, w = ""\) => \{\n    gen\+\+;\n[^]*?stopStream\(\);/);
  assert.match(SHEET, /const letGo = \(\) => \{\n    cancelled = true;\n    gen\+\+;\n    stopStream\(\);/);
  assert.match(SHEET, /const callOff = \(\) => \{\n    letGo\(\);\n    req\.onCancel\?\.\(\);\n  \};/, "a close lets go, then says it was cancelled");
  assert.match(SHEET, /const choose = \(id: string\) => \{\n    if \(id === provider\(\)\) return;\n    gen\+\+;\n    stopStream\(\);/);
  // A hub or a machine from before: the one-shot step, as before.
  assert.match(SHEET, /if \(end\.legacy\) oneShot = true;/);
  assert.match(SHEET, /readStepOutput\(s\.output\)/);
  // The code's time is the step's own where it said one, never past the session's end (Review 1 Minor 3).
  assert.match(KINDS, /const secs = \(\) => Math\.min\(found\(\)\.expiresIn \?\? DEVICE_CODE_SECS, DEVICE_CODE_SECS\);/);
  // Layer 2: Stop waiting stands in for Cancel while a live sign-in waits; the page is a link; "Expires in".
  assert.match(SHEET, /\{parts\.replacesCancel\?\.\(\) \? null : <Btn onClick=\{leave\}>\{parts\.onlyCloses\?\.\(\) \|\| diaWell\(\) \? "Close" : "Cancel"\}<\/Btn>\}/);
  for (const k of ["DeviceKind", "QrKind"]) {
    const at = KINDS.indexOf(`function ${k}`);
    const body = KINDS.slice(at, KINDS.indexOf("\nfunction ", at + 10));
    assert.match(body, /replacesCancel: \(\) => working\(x\)/, k);
    // Review 1 Minor 10: the long-wait note is armed by the run as its step starts, so
    // after its own move to "working" (whose stop ends every timer before it) and never while the tool is installing.
    assert.match(body, /void x\.run\(\{[\s\S]*?phase: \(p\) => p === "login" && waits\.begin\(\),[\s\S]*?\}\);/, k);
    assert.equal((body.match(/waits\.begin\(\)/g) ?? []).length, 1, `${k}: armed there alone`);
  }
  assert.match(KINDS, /<a\s+class="um-int-link"\s+href=\{found\(\)\.url\}\s+target="_blank"\s+rel="noopener noreferrer"/);
  assert.match(KINDS, /<Within words=\{`Expires in \$\{clock\(left\(\)\)\}`\} draw=\{\(v\) => <span class="um-int-clock">/);
  // Step 4c: the plate's place holds "Generating QR code…" until the first QR; then "Waiting for scan…" at the foot's
  // start on the desktop and the iPad (`status`), under the copy on a phone; the copy says what to do once.
  assert.match(KINDS, /<span>Generating QR code…<\/span>/);
  assert.match(KINDS, /<span>Waiting for scan…<\/span>/);
  assert.match(KINDS, /status: \(\) => \(working\(x\) && !!live\(\) && !phone\(\) \? <span class="um-int-foot-status">\{waiting\(\)\}<\/span> : null\)/);
  assert.match(KINDS, /phone\(\) \? `Open this on another screen to scan with \$\{app\}` : `Scan with \$\{app\} on your phone`/);
  // Wave 2C: where the code goes on the phone is the manifest's own (`auth.scan_hint`), never one app's words here.
  assert.match(KINDS, /const where = \(x\.way\.scan_hint \?\? ""\)\.trim\(\);/);
  assert.match(SHEET, /\{parts\.status\?\.\(\) \?\? null\}\n\s*\{parts\.replacesCancel\?\.\(\) \? null : <Btn onClick=\{leave\}>\{parts\.onlyCloses\?\.\(\) \|\| diaWell\(\) \? "Close" : "Cancel"\}<\/Btn>\}/, "the status leads the foot");
  // The title is read once: the sheet's own new profile never turns "Connect X" into "New X profile" mid-flow.
  assert.match(SHEET, /const hadProfiles = profiles\(\)\.length > 0;/);
  assert.match(SHEET, /more: !first && hadProfiles/);
});

test("a browser window's login runs live, and a first sign-in that fails takes back what the sheet made (itm_01MA013QCQVFS5SADB1YNHRCF4)", () => {
  const SHEET = source("settings/integrations/SetupSheet.tsx");
  const KINDS = source("settings/integrations/SetupKinds.tsx");
  const at = KINDS.indexOf("function BrowserKind");
  const body = KINDS.slice(at, KINDS.indexOf("\nfunction ", at + 10));
  // The window may take minutes, more than a one-shot step waits; closing the sheet ends it on the machine.
  assert.match(body, /step: "login", stream: true, fail: failSays/);
  // Every way the step or the test fails after the profile was made goes through `fell`: never a profile left
  // reading "Connected" behind a failed sheet. Taken back before it says so, so trying again starts clean.
  const run = SHEET.slice(SHEET.indexOf("const run = async (f: Flow)"), SHEET.indexOf("const finish = async"));
  assert.equal((run.match(/if \(!s\.ok\) return fell\(\(\) => no\(s\.reason\)\);/g) ?? []).length, 2, "the secrets handed over, and a sign-in already on the machine");
  assert.equal((run.match(/if \(!s\.ok\) return fell\(\(\) => noEnd\(s\.reason\)\);/g) ?? []).length, 2, "a pasted code's second step, and the one-shot step");
  assert.match(run, /const noEnd = \(r: string\) => no\(bareExit\(r\) \? "" : r, killed\(r\) \? cutOff\(\) : undefined\);/);
  assert.match(run, /return fell\(\(\) => no\(one\.reason, testFailWords\(\{ step: f\.step, name: e\.name, fail: failSays\(\) \}\), more\)\);/, "the test");
  // A check that never reached its server is said first, with what the server's tool said kept for Details.
  assert.match(run, /if \(reached\) return fell\(\(\) => fail\(saidAs\(one\.reason, more \? `\$\{reached\.replace\(\/\\\.\$\/, ""\)\}\. \$\{more\}` : reached\)\)\);\n\s*return fell\(\(\) => no\(one\.reason,/, "the test, its server not reached");
  assert.match(run, /if \(!one\.ok\) \{\n\s*const more = f\.untested\?\.\(\);\n\s*const reached = unreached\(one\.reason\);/);
  // The address is what to look at only where the way asks for one.
  assert.match(run, /const hasServer = asksForServer\(wayOf\(provider\(\)\)\.fields\);/);
  // OpenBao's token probe the same: a server not reached never blames the token.
  assert.match(run, /const reached = unreached\(v\.reason\);\n\s*return fell\(\(\) => \(reached \? fail\(saidAs\(v\.reason, reached\)\) : no\(v\.reason, `\$\{e\.name\} did not accept that token`\)\)\);/);
  assert.match(run, /else if \(end\.state === "expired"\) return fell\(\(\) => to\("expired"\)\);/, "a live step that ran out");
  assert.match(run, /else if \(end\.state !== "done"\) return fell\(\(\) => \(bareExit\(end\.reason\) \? fail\(plainly\(killed\(end\.reason\) \? cutOff\(\) : failSays\(\), end\.reason, end\.output \?\? ""\)\) : noEnd\(end\.reason\)\)\);/, "a live step that failed");
  assert.doesNotMatch(run, /return void no\((s|t|end)\.reason\)/, "no failure of the step or the test leaves its rows");
  // A second sign-in keeps its profile; so does one whose secrets were handed over, on this try or an earlier one of
  // the sheet (their fields are emptied, M1: `madeRows.ts`, tested below). The failure is said at once, the take-back
  // behind it (M6).
  assert.match(run, /const fell = \(then: \(\) => void\): void => \{\n\s*if \(!again\) ours\.fall\(\);\n\s*then\(\);\n\s*\};/);
  // The machine picked stays picked for the next try (#24889 N3): a take-back never sets `rowsMade` back.
  assert.doesNotMatch(run, /setRowsMade\(false\)/);
  assert.match(run, /ours\.handed\(id\);\n\s*f\.clear\?\.\(\);/);
  // Review 1 P2-1: every try first waits for each take-back begun before it ("Stop waiting", then the next try at
  // once), and a connection the sheet took back is never built on, even while the rows still list it.
  assert.match(run, /^const run = async \(f: Flow\): Promise<void> => \{\n\s*to\("working"\);\n\s*const my = gen;\n(\s*\/\/[^\n]*\n|\s*const adds = [^\n]*\n|\s*if \(adds\) setInstalling\(true\);\n)*\s*await ours\.settled\(\);\n\s*if \(!live\(my\)\) return;\n/);
  assert.ok(run.indexOf("await ours.settled();") < run.indexOf("await install(at)") && run.includes("await install(at)"), "before anything is built");
  assert.match(SHEET, /const k = conn\(\);\n\s*if \(k && !ours\.tookBack\(k\.id\)\) return \{ id: k\.id \};/);
  // The kind's take-back: a create still on its way lands first, then what was made goes, and it ends once every
  // take-back before it has. Closing the sheet takes back what it made, as before (`callOff` → `letGo` → `undo`).
  assert.match(SHEET, /const takeBack = \(\) => ours\.takeBack\(\);/);
  const offAt = SHEET.indexOf("const letGo = () => {");
  const letGo = SHEET.slice(offAt, SHEET.indexOf("const callOff = () => {", offAt));
  assert.match(letGo, /else undo\(\);/);
});

// ------------------------------------------------------------------ the sheet's rows and their take-back (`madeRows.ts`)

const { inFlight } = await load("settings/integrations/inFlight");
const { madeRows } = await load("settings/integrations/madeRows");

const until = async (ok, label) => {
  for (let i = 0; i < 400 && !ok(); i++) await tick();
  assert.ok(ok(), label);
};

/**
 * The sheet's rows on a hub stood in for: each take-back call kept; `hold(name)` keeps that call on its way until
 * `release`; `refuse(name)` has the hub refuse it (`{ ok: false }`, as `api.ts` answers, never a throw).
 */
function sheetRows() {
  const rows = { connections: [], profiles: [] };
  const calls = [];
  const held = new Set();
  const refused = new Set();
  const waiting = [];
  const call = (name, args, apply) => {
    calls.push([name, ...args]);
    const go = () => {
      if (refused.has(name)) return { ok: false, reason: "" };
      apply();
      return { ok: true, output: {} };
    };
    if (held.has(name)) return new Promise((r) => waiting.push(() => r(go())));
    return tick().then(go);
  };
  const creates = inFlight();
  const made = madeRows({
    inFlight: creates,
    removeProfile: (id, at) => call("removeProfile", [id, at], () => (rows.profiles = rows.profiles.filter((p) => p !== id))),
    disconnect: (id) => call("disconnect", [id], () => (rows.connections = rows.connections.filter((k) => k !== id))),
    keepsOtherThan: (id) => rows.profiles.some((p) => p !== id),
    host: () => "nod_mac",
  });
  /** A try's creates, as the sheet's `connection()` and `profile()` make them. */
  const makes = async (n) => {
    const k = rows.connections.find((x) => !made.tookBack(x)) ?? made.connection;
    if (!k) {
      made.connection = `icn_${n}`;
      rows.connections.push(made.connection);
    }
    if (!made.profile) {
      made.profile = `ipr_${n}`;
      rows.profiles.push(made.profile);
    }
    return { connection: made.connection || k, profile: made.profile };
  };
  return {
    rows,
    calls,
    made,
    creates,
    makes,
    hold: (name) => held.add(name),
    release: () => (held.clear(), waiting.splice(0).forEach((go) => go())),
    refuse: (name) => refused.add(name),
    allow: (name) => refused.delete(name),
  };
}

test("M5: a first sign-in that fails takes back its profile, then its connection, on the machine it was made on", async () => {
  const s = sheetRows();
  await s.makes(1);
  s.made.fall();
  await s.made.settled();
  assert.deepEqual(s.calls, [["removeProfile", "ipr_1", "nod_mac"], ["disconnect", "icn_1"]]);
  assert.deepEqual(s.rows, { connections: [], profiles: [] }, "nothing left reading Connected");
  assert.deepEqual([s.made.profile, s.made.connection], ["", ""]);
  // Nothing more to take: a second fall, and closing the sheet after it, take nothing twice.
  s.made.fall();
  await s.made.undo();
  await s.made.settled();
  assert.equal(s.calls.length, 2);
});

test("itm_01MA7KBN Review 1 P2-1: a superseded try that ends late never takes back the next try's rows", async () => {
  const s = sheetRows();
  // Try 1 streams on its own rows, as `run()` notes them when its stream starts.
  const first = await s.makes(1);
  const mine = { profile: first.profile, connection: first.connection };
  // "Stop waiting": its rows go at once (`useStoppable` calls `fall`).
  s.made.fall();
  await s.made.settled();
  assert.deepEqual(s.rows, { connections: [], profiles: [] });
  // "Show a QR code" again at once: try 2 makes its own rows before try 1's stream has settled.
  const second = await s.makes(2);
  assert.notEqual(second.profile, first.profile);
  // Try 1's stream ends now (its last poll came back): its late take-back names its own rows alone.
  s.made.fall(mine);
  await s.made.settled();
  assert.deepEqual(s.rows, { connections: [second.connection], profiles: [second.profile] }, "try 2's rows stay");
  assert.deepEqual([s.made.profile, s.made.connection], [second.profile, second.connection], "still the sheet's");
  assert.equal(s.calls.filter(([name, id]) => (name === "removeProfile" && id === second.profile) || (name === "disconnect" && id === second.connection)).length, 0, "never called on try 2's");
  // Its own rows, still held when it ends (no newer try): taken back as before.
  s.made.fall({ profile: second.profile, connection: second.connection });
  await s.made.settled();
  assert.deepEqual(s.rows, { connections: [], profiles: [] }, "the try's own rows go");
});

test("Review 1 P2-1: a try right after a failed one waits for its take-back, and never builds on the connection going", async () => {
  const s = sheetRows();
  await s.makes(1);
  s.hold("disconnect");
  // The step failed: the failure is said at once (M6), the take-back runs behind it.
  s.made.fall();
  // "Stop waiting", then the next try at once: `run()` waits for `settled` before it makes anything.
  let built = null;
  const retry = s.made.settled().then(() => s.makes(2)).then((m) => (built = m));
  await until(() => s.calls.length === 2, "the profile gone, the connection on its way out");
  await tick();
  assert.equal(built, null, "the next try waits while the connection is still going");
  assert.deepEqual(s.rows.connections, ["icn_1"], "the rows still list it");
  assert.ok(s.made.tookBack("icn_1"), "and it is never built on");
  s.release();
  await retry;
  assert.deepEqual(built, { connection: "icn_2", profile: "ipr_2" }, "the next try makes its own rows");
  assert.deepEqual(s.rows, { connections: ["icn_2"], profiles: ["ipr_2"] });
});

test("Review 1 M1: a profile handed its secrets stays for every later try of the sheet, whatever that try hands", async () => {
  const s = sheetRows();
  await s.makes(1);
  s.made.handed("ipr_1");
  // That try fails after the secrets were handed over: kept.
  s.made.fall();
  await s.made.settled();
  // A later try hands nothing (all-optional secrets, their sealed fields emptied) and fails too: still kept.
  await s.makes(1);
  s.made.fall();
  await s.made.settled();
  assert.deepEqual(s.calls, [], "never taken back by a failed try");
  assert.deepEqual(s.rows, { connections: ["icn_1"], profiles: ["ipr_1"] });
  // Closing the sheet takes it back, as before.
  await s.made.undo();
  assert.deepEqual(s.rows, { connections: [], profiles: [] });
  // A profile made after that one went was never handed anything: a failure takes it back.
  await s.makes(3);
  s.made.fall();
  await s.made.settled();
  assert.deepEqual(s.rows, { connections: [], profiles: [] });
});

test("a failed try keeps a connection another profile is on, and a create still on its way lands before anything goes", async () => {
  const s = sheetRows();
  s.rows.connections.push("icn_had");
  s.rows.profiles.push("ipr_work");
  s.made.connection = "icn_had";
  let land;
  s.made.profile = "";
  const create = s.creates.track(new Promise((r) => (land = r)));
  s.made.fall();
  s.made.profile = "ipr_new";
  s.rows.profiles.push("ipr_new");
  await tick();
  assert.deepEqual(s.calls, [], "nothing goes while a create is on its way");
  land();
  await create;
  await s.made.settled();
  assert.deepEqual(s.calls, [["removeProfile", "ipr_new", "nod_mac"]], "the new profile goes; the connection another profile is on stays");
  assert.deepEqual(s.rows, { connections: ["icn_had"], profiles: ["ipr_work"] });
  assert.equal(s.made.tookBack("icn_had"), false, "and is still built on");
});

test("Review 1 M2: a machine from before sign-ins at a terminal is said as the hub says it, never as a closed window", async () => {
  const { plainWords } = await load("shell/refusals");
  // `owner_step_terminal_gate`'s words (crates/hub/src/files.rs), as the hub hands them back.
  const hub = "MacBook Pro runs a Pill from before sign-ins that open their own window: update Pill on that machine, then try again";
  assert.equal(plainWords(hub, "Uber's sign-in could not finish. Try again."), hub);
  assert.equal(api.fromBeforeStreaming(hub), false, "never mistaken for a hub from before live sign-ins (the one-shot step would be refused alike)");
  const RUST = readFileSync(resolve(SRC, "../../../crates/hub/src/files.rs"), "utf8");
  assert.ok(RUST.includes('"{machine} runs a Pill from before sign-ins that open their own window: update Pill on that machine, then try again"'), "the hub's words, as tested");
});

test("Review 2 m1: a take-back the hub refuses leaves the connection the sheet's, so the next try builds on it", async () => {
  const s = sheetRows();
  await s.makes(1);
  s.refuse("disconnect");
  s.made.fall();
  await s.made.settled();
  assert.deepEqual(s.calls, [["removeProfile", "ipr_1", "nod_mac"], ["disconnect", "icn_1"]]);
  assert.deepEqual(s.rows, { connections: ["icn_1"], profiles: [] }, "the hub still has the connection");
  assert.equal(s.made.tookBack("icn_1"), false, "so it is not one the sheet took back");
  assert.equal(s.made.connection, "icn_1", "it is the sheet's again");
  // The next try reuses it rather than making a second one (the hub's "connected already").
  s.allow("disconnect");
  assert.deepEqual(await s.makes(2), { connection: "icn_1", profile: "ipr_2" });
  assert.deepEqual(s.rows, { connections: ["icn_1"], profiles: ["ipr_2"] });
  // Closing the sheet takes it back once more, this time for good.
  await s.made.undo();
  assert.deepEqual(s.rows, { connections: [], profiles: [] });
  assert.ok(s.made.tookBack("icn_1"));
});

test("Review 2 m2: the next try waits for a create still on its way, and reuses what it made", async () => {
  const s = sheetRows();
  // "Stop waiting" while the connection's create is still on its way to the hub.
  let land;
  const create = s.creates.track(new Promise((r) => (land = r))).then((id) => {
    s.made.connection = id;
    s.rows.connections.push(id);
  });
  // The next try at once: `run()` waits for `settled` before it makes anything.
  let built = null;
  const retry = s.made.settled().then(() => s.makes(2)).then((m) => (built = m));
  for (let i = 0; i < 20; i++) await tick();
  assert.equal(built, null, "the next try waits while the create is on its way");
  land("icn_1");
  await create;
  await retry;
  assert.deepEqual(built, { connection: "icn_1", profile: "ipr_2" }, "and builds on what landed, never a second create");
  assert.deepEqual(s.rows.connections, ["icn_1"], "one connection, not two");
  assert.deepEqual(s.calls, [], "nothing taken back");
});

test("#45188: a check that fails after a device code was approved is never said as GitHub turning the request down", async () => {
  const { plainWords } = await load("shell/refusals");
  const { testFailWords } = await load("settings/integrations/setupEnd");
  const SHEET = source("settings/integrations/SetupSheet.tsx");
  const KINDS = source("settings/integrations/SetupKinds.tsx");
  // DeviceKind's failure sentence, as the sheet reads it for GitHub.
  const at = KINDS.indexOf("function DeviceKind");
  const body = KINDS.slice(at, KINDS.indexOf("\nfunction ", at + 10));
  assert.match(body, /const failSays = \(\) => \(link \? `\$\{who\} turned the request down\.` : "The sign-in was not approved\."\);/);
  assert.equal((body.match(/fail: failSays/g) ?? []).length, 2, "the run's own, and the sheet's");
  const refused = "The sign-in was not approved.";
  // The hub's reason for the post-login check (`gh auth status` / the API answering 401), as it came back.
  const t401 = 'its test failed: gh: Bad credentials (HTTP 401) {"message": "Bad credentials", "documentation_url": "https://docs.github.com/rest", "status": "401"}';
  assert.equal(plainWords(t401, ""), "", "filtered: never shown raw");
  // The sheet's words: `words(reason, fallback)` is `plainWords(reason, fallback) || fallback`.
  const words = (r, w) => plainWords(r, w) || w;
  const after = words(t401, testFailWords({ step: "login", name: "GitHub", fail: refused }));
  assert.equal(after, "Signed in, but GitHub's check did not pass. Try again.");
  assert.notEqual(after, refused);
  // A plain reason the hub gives is still said as it is.
  assert.equal(words("GitHub did not accept that token", testFailWords({ step: "login", name: "GitHub", fail: refused })), "GitHub did not accept that token");
  // The login itself refused with a reason that is not plain: still the vendor's refusal (the step's `no`, its own `fail`).
  const run = SHEET.slice(SHEET.indexOf("const run = async (f: Flow)"), SHEET.indexOf("const finish = async"));
  assert.match(run, /const failSays = \(\) => f\.fail\?\.\(\) \?\? parts\.fail\?\.\(\) \?\? `\$\{e\.name\} did not connect\.`;/);
  assert.match(run, /const no = \(r: string, w = failSays\(\), more = ""\) => fail\(more \? [^\n]+ : words\(r, w\)\);/);
  assert.match(run, /else if \(end\.state !== "done"\) return fell\(\(\) => \(bareExit\(end\.reason\) \? fail\(plainly\(killed\(end\.reason\) \? cutOff\(\) : failSays\(\), end\.reason, end\.output \?\? ""\)\) : noEnd\(end\.reason\)\)\);/, "a live login that failed keeps the step's sentence, its exit code under Details");
  assert.equal(words("", refused), refused);
  // A new run's page is not opened yet, though it may come before its code.
  assert.match(body, /setSeen\(0\);\s*(?:\/\/[^\n]*\s*)?setWent\(false\);\s*paste\.clear\(\);\s*void x\.run\(/);
  assert.equal(words('error: {"message": "access_denied"}', refused), refused);
  // No step (a pasted key) or a machine's probe: the flow's own sentence, as before.
  assert.equal(testFailWords({ name: "Linear", fail: "Linear did not accept the key." }), "Linear did not accept the key.");
  assert.equal(testFailWords({ step: "probe", name: "Docker", fail: "Docker did not answer on MacBook Pro." }), "Docker did not answer on MacBook Pro.");
});

const DOJO = "its test tool get_current_user failed: Error executing tool get_current_user: Could not reach DefectDojo at https://localhost:3448 (ConnectError). Check DEFECTDOJO_URL, network access and TLS settings.";

test("a first check that never reached its server says so, never that the key was refused (itm_01MAT5ZQ5CZ0PK22S57XP2EXGP)", async () => {
  const { testReachFailure } = await load("settings/integrations/setupEnd");
  const said = (reason, o = {}) => testReachFailure({ reason, name: "DefectDojo", hasServer: true, ...o });
  assert.equal(said(DOJO), "Could not reach DefectDojo. Check the address, network, and TLS certificate.");
  assert.equal(said(new Error(DOJO)), said(DOJO), "an error's message alike");
  // A certificate that was not verified, as each stack says it.
  for (const r of [
    "[SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: self-signed certificate (_ssl.c:1032)",
    "requests.exceptions.SSLError: SSLCertVerificationError(1, 'x')",
    "tls: failed to verify certificate: x509: certificate signed by unknown authority",
    "self-signed certificate in certificate chain",
    "self signed certificate",
    "SELF_SIGNED_CERT_IN_CHAIN",
    "DEPTH_ZERO_SELF_SIGNED_CERT",
    "ERR_TLS_CERT_ALTNAME_INVALID",
    "CERT_HAS_EXPIRED",
    "net::ERR_CERT_AUTHORITY_INVALID",
    "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
    "unable to verify the first certificate",
    "unable to get local issuer certificate",
    "remote error: tls: unknown CA",
    "remote error: tls: unknown certificate authority",
    "invalid peer certificate: UnknownIssuer",
    "Hostname/IP does not match certificate's altnames: Host: dojo.example.com",
    "curl: (60) SSL certificate problem: certificate has expired",
    "TLS handshake failed",
    "Hostname mismatch, certificate is not valid for 'a.example.com'",
    "[SSL: WRONG_VERSION_NUMBER] wrong version number (_ssl.c:1032)",
    "TLS to dojo.example.com:443 did not finish",
    "certificate verify\nfailed",
  ]) {
    assert.equal(said(`its test failed: ${r}`), "Could not verify DefectDojo's TLS certificate.", r);
    assert.equal(said(r, { hasServer: false }), "Could not verify DefectDojo's TLS certificate. Check your network's TLS settings.", r);
    assert.equal(said(r, { step: "login" }), "Signed in, but Pill could not verify DefectDojo's TLS certificate.", r);
  }
  // No connection at all.
  for (const r of [
    "connect ECONNREFUSED 127.0.0.1:3448",
    "Connection refused",
    "Connection reset by peer",
    "read ECONNRESET",
    "httpx.ConnectError: All connection attempts failed",
    "httpx.ConnectTimeout",
    "connection timed out",
    "Network is unreachable",
    "No route to host",
    "Could not resolve host: dojo.example.com",
    "dial tcp: lookup dojo.example.com: no such host",
    "[Errno -2] Name or service not known",
    "getaddrinfo ENOTFOUND dojo.example.com",
    "getaddrinfo EAI_AGAIN dojo.example.com",
    "Failed to establish a new connection",
    "Cannot connect to host dojo.example.com:443 ssl:default",
    "TypeError: fetch failed",
    "dns error: failed to lookup address information",
    "DefectDojo's server could not be reached",
  ]) {
    assert.equal(said(r), "Could not reach DefectDojo. Check the address and network.", r);
    assert.equal(said(r, { hasServer: false }), "Could not reach DefectDojo. Check your network connection.", r);
    assert.equal(said(r, { step: "login" }), "Signed in, but Pill could not reach DefectDojo. Try again.", r);
  }
  assert.equal(said("Cannot connect to host https://dojo.example.com ssl:default"), "Could not reach DefectDojo. Check the address, network, and TLS certificate.");
  // Any other failure is said as before: the server answered, or the check never ran.
  for (const r of [
    "",
    null,
    undefined,
    "its test failed: gh: Bad credentials (HTTP 401)",
    "its test failed: DefectDojo answered HTTP 403",
    "HTTP/1.1 401",
    '{"code": 401, "detail": "x"}',
    "status_code=403 failed to connect",
    "401 Client Error for url: https://dojo.example.com: could not connect",
    "failed to connect: 401 error",
    "failed to connect: (401) error",
    "failed to connect: 401: error",
    "failed to connect: 401-error",
    'failed to connect: "401" error',
    "batch: 401 error: connection reset",
    "Unauthorized: could not reach the API",
    "invalid_grant",
    "Invalid API key",
    "Authentication failed: connection closed",
    "unauthenticated but not connected: connection reset",
    "refused the key",
    "its test timed out after 30s",
    "MacBook Pro is away",
    "the machine MacBook Pro is away: connection closed",
    "its machine did not answer the check: connection reset",
    "no answer from the hub",
    "Pill could not reach the hub. Try again.",
    "403 Google Search Console API has not been used in project 123456789012 before or it is disabled: failed to connect",
    "DNS records lookup",
    "HTTP 503",
  ]) assert.equal(said(r), "", String(r));
  // The sign-in was taken and the connection behind it dropped: no refusal, so the drop is said.
  assert.equal(said("Authentication failed: User is authenticated but not connected: connection reset", { hasServer: false }), "Could not reach DefectDojo. Check your network connection.");
  // Docker Hub is a service, never Pill's hub; 401 as a duration is no refusal.
  assert.notEqual(said("could not reach Docker Hub"), "");
  assert.notEqual(said("Failed to connect to dojo.example.com port 443 after 401 ms"), "");
  // Nor is a port, a line or a count beside "error", as the hub reads them.
  for (const r of ["dial dojo.example.com:401 error connecting", "batch 401 error: connection reset by peer", "line 401: error: connection reset", "row #401 error: connection reset", "could not connect (401: http://dojo.example.com)"]) assert.match(said(r), /^Could not reach DefectDojo\./, r);
  // Advice on a certificate it may have is no certificate that failed; one that failed is said beside the same advice.
  const advice = "If it uses a self-signed certificate, set DEFECTDOJO_VERIFY=false.";
  assert.equal(said(`Could not reach DefectDojo at https://dojo.example.com (connection refused). ${advice}`), "Could not reach DefectDojo. Check the address, network, and TLS certificate.");
  assert.equal(said(`Connection refused. Set DEFECTDOJO_VERIFY=false if it uses a self-signed certificate.`), "Could not reach DefectDojo. Check the address, network, and TLS certificate.");
  for (const r of [`Could not reach DefectDojo: certificate verify failed. ${advice}`, `${advice} The TLS handshake failed.`, "Could not check if it is up: certificate has expired"]) assert.equal(said(r), "Could not verify DefectDojo's TLS certificate.", r);
});

test("a way in asks for its server where a field is an address, typed as one or shown one (Review 1 P2-2)", async () => {
  const { asksForServer, testReachFailure } = await load("settings/integrations/setupEnd");
  for (const f of [{ type: "url" }, { type: "host" }, { default: "http://127.0.0.1:8188" }, { type: "text", placeholder: "https://mlflow.example.com" }]) assert.equal(asksForServer([{ type: "text" }, f]), true, JSON.stringify(f));
  for (const none of [undefined, [], [{ type: "text", placeholder: "you@example.com" }, { type: "email" }, { type: "select", default: "false" }]]) assert.equal(asksForServer(none), false);
  // As the catalog has them: ComfyUI's and MLflow's fields name no type.
  for (const [id, field] of [["comfyui", "http://127.0.0.1:8188"], ["mlflow", "https://mlflow.example.com"]]) {
    const { auth } = JSON.parse(readFileSync(resolve(SRC, `../../../plugins/integrations/${id}/pill-plugin.json`), "utf8"));
    const fields = [auth, ...(auth.providers ?? [])].flatMap((w) => w.fields ?? []);
    assert.ok(fields.some((d) => !d.type && (d.default === field || d.placeholder === field)), id);
    assert.equal(asksForServer(fields), true, id);
  }
  assert.equal(testReachFailure({ reason: "connect ECONNREFUSED 127.0.0.1:8188", name: "ComfyUI", hasServer: asksForServer([{ default: "http://127.0.0.1:8188" }]) }), "Could not reach ComfyUI. Check the address and network.");
});

test("the failed sheet keeps the server's own words under Details, and a refused key is still a refused key (itm_01MAT5ZQ5CZ0PK22S57XP2EXGP)", async () => {
  const { testFailWords, testReachFailure } = await load("settings/integrations/setupEnd");
  const { copyAs, failureCopy } = await load("settings/integrations/failureCopy");
  const line = testReachFailure({ reason: DOJO, name: "DefectDojo", hasServer: true });
  const c = copyAs(DOJO, line);
  assert.equal(c.summary, line);
  assert.match(c.details, /Could not reach DefectDojo at https:\/\/localhost:3448 \(ConnectError\)/);
  const no401 = "its test tool get_current_user failed: Error executing tool get_current_user: DefectDojo rejected the key (HTTP 401)";
  assert.equal(testReachFailure({ reason: no401, name: "DefectDojo", hasServer: true }), "");
  assert.equal(failureCopy(no401, testFailWords({ name: "DefectDojo", fail: "DefectDojo did not accept the key." }), "hub").summary, "DefectDojo did not accept the key.");
});

test("itm_01MA7KBN3MNKNZXSTJW38FBPSA: Stop waiting, a code run out, a failed program test and Back leave no new profile behind", () => {
  const SHEET = source("settings/integrations/SetupSheet.tsx");
  const KINDS = source("settings/integrations/SetupKinds.tsx");
  const PAIR = source("settings/integrations/ExtensionPairSetup.tsx");
  // "Stop waiting" (a QR's, a device code's): the stage moves on, then the first sign-in's rows go (`Setup.fall`).
  const stoppable = KINDS.slice(KINDS.indexOf("function useStoppable"), KINDS.indexOf("/** The host of an address"));
  assert.match(stoppable, /label: "Stop waiting",\n\s*on: \(\) => \{\n\s*x\.to\("idle"\);\n\s*x\.fall\(\);/);
  // A device code that ran out on this screen's clock.
  assert.match(KINDS, /x\.to\("expired", out\(\)\);\n(\s*\/\/[^\n]*\n)*\s*x\.fall\(\);/);
  // A program's own sign-in whose test did not pass.
  assert.match(KINDS, /checkFailedAfterSignIn\(x\.entry\.name\)\)\);\n(\s*\/\/[^\n]*\n)*\s*return takeBack\(\);/);
  // The frame's `fall`: a first sign-in's alone, through `madeRows.fall` (a profile handed its secrets stays).
  assert.match(SHEET, /const fall = \(\) => \{\n\s*if \(!again\) ours\.fall\(\);\n\s*\};/);
  assert.match(SHEET, /\n\s+fall,\n/);
  // Stopped or run out while it streamed, the sheet still open: what it made goes too.
  // A late end names this try's own rows alone (Review 1 P2-1), as they stood when its stream started.
  assert.match(SHEET, /if \(!live\(my\)\) \{\n\s*session\.cancel\(\);\n(\s*\/\/[^\n]*\n)*\s*if \(!again && !ends\.closed\) ours\.fall\(mine\);\n\s*return;\n\s*\}/);
  assert.match(SHEET, /const mine = \{ profile: ours\.profile, connection: ours\.connection \};\n\s*const session = runOwnerStepStream\(/);
  // A browser's "Back": its pairing called off, then its rows taken back; the next Continue waits for that.
  const back = PAIR.slice(PAIR.indexOf("const back = () => {"), PAIR.indexOf("// A step that may carry the host proof"));
  assert.match(back, /const cancelled = cancelPairing\(\);/);
  assert.match(back, /\.then\(\(\) => x\.takeBack\(\)\)/);
  assert.match(PAIR, /x\.to\("working"\);\n\s*const gen = x\.gen\(\);\n(\s*\/\/[^\n]*\n)*\s*await backing;/);
});

test("itm_01MA7KBN3MNKNZXSTJW38FBPSA: a failed try's take-back waits for a create still on its way, so a row landing after Stop goes too", async () => {
  const s = sheetRows();
  let land;
  const create = s.creates.track(new Promise((r) => (land = r)));
  // "Stop waiting" while the profile is still being made: nothing is the sheet's yet.
  s.made.fall();
  s.made.connection = "icn_1";
  s.rows.connections.push("icn_1");
  s.made.profile = "ipr_1";
  s.rows.profiles.push("ipr_1");
  land();
  await create;
  await s.made.settled();
  assert.deepEqual(s.rows, { connections: [], profiles: [] }, "what landed after Stop went with the rest");
});

test("a device-code sign-in that failed takes its spent code off the sheet and offers Try again (itm_01MAD0VGE81JJTW3RSH5FKSFTF)", () => {
  const KINDS = source("settings/integrations/SetupKinds.tsx");
  const at = KINDS.indexOf("function DeviceKind");
  const body = KINDS.slice(at, KINDS.indexOf("\nfunction ", at + 10));
  // Failed, or stopped (Stop waiting moves it to idle): the code and its clock are cleared (no Copy code, no "Expires
  // in"), as a new try would.
  assert.match(body, /createEffect\(\s*\(\) => x\.stage\(\) === "failed" \|\| x\.stage\(\) === "idle",\s*\(spent\) => \{\s*if \(!spent\) return;\s*setFound\(\{\}\);\s*setSeen\(0\);/);
  assert.match(KINDS, /label: "Stop waiting",\s*on: \(\) => \{\s*x\.to\("idle"\);/, "Stop waiting moves the sheet to idle, where the spent code is cleared");
  assert.match(body, /<Show when=\{found\(\)\.code\}>/, "the code block is drawn only while a code is held");
  // Its primary action reads as a retry, never "Get a code" over a spent one.
  assert.match(body, /: x\.stage\(\) === "failed"\s*\? \{ label: "Try again", on: open \}\s*: \{ label: link \? "Get a phrase" : page \? "Get sign-in link" : "Get a code", on: open \}/);
  // The first-run intro is not drawn over a failure.
  assert.match(body, /<Show when=\{!ready\(\) && \(away\(\) \|\| \(link && x\.stage\(\) !== "failed"\)\)\}>\s*<p class="um-int-say">/);
  // A program's own sign-in through the hub (RemoteKind) says a failed check as the device-code sign-in does.
  const remote = KINDS.slice(KINDS.indexOf("export function RemoteKind"));
  assert.match(remote, /x\.words\(t\.reason, checkFailedAfterSignIn\(x\.entry\.name\)\)/);
  assert.match(KINDS, /import \{ checkFailedAfterSignIn \} from "\.\/setupEnd";/);
});

test("a sign-in that asks twice hands over the page it waits on now, never the one already answered", async () => {
  // vdirsyncer's Google: calendars, then contacts; the machine's `verification_uri` stays the first page.
  const page = (what) => `https://accounts.google.com/o/oauth2/v2/auth?scope=${what}&state=s`;
  const out = (seq, text, stream = "stdout") => ({ seq, stream, text });
  const first = { verification_uri: page("calendar") };
  hub([
    events("running", 1, first, { chunks: [out(1, `Opening ${page("calendar")} ...\n`)] }),
    events("running", 2, first, { chunks: [out(2, "See https://help.example.com/x\nOpening https://accounts.google.com/o/oau")] }),
    events("running", 3, first, { chunks: [out(3, `th2/v2/auth?scope=carddav&state=s ...\n`), out(4, `${page("stderr")}\n`, "stderr")] }),
    events("done", 5, first, { exit_code: 0 }),
  ]);
  const heard = [];
  const end = await api.runOwnerStepStream({ integration: "vdirsyncer" }, (f) => heard.push(f.url)).done;
  assert.deepEqual(heard, [page("calendar"), page("carddav")], "each page once, whole; no other host's, none half printed");
  assert.equal(end.found.url, page("carddav"));

  // A code keeps the page it was printed with.
  const code = { device_code: "WXYZ-1234", verification_uri: "https://github.com/login/device" };
  hub([events("done", 1, code, { chunks: [out(1, "Enter it at https://github.com/login/device\nDocs: https://github.com/cli/cli\n")], exit_code: 0 })]);
  assert.equal((await api.runOwnerStepStream({ integration: "github" }, () => {}).done).found.url, "https://github.com/login/device");
  assert.equal(api.pageNow("", page("calendar")), page("calendar"), "nothing said: the machine's own");
});

test("what a failed sign-in printed is kept from a whole word on, so a code cut from its name is never shown", async () => {
  const code = `4%2F0${"Ab1".repeat(20)}`;
  const line = `GET /?state=s&code=${code}`;
  // The cut falls inside the code: its `code=` is gone.
  const rest = ` HTTP/1.1\n${"y".repeat(1960)}`;
  hub([events("failed", 1, {}, { exit_code: 1, chunks: [{ seq: 1, stream: "stderr", text: line + rest }] })]);
  const end = await api.runOwnerStepStream({ integration: "vdirsyncer" }, () => {}).done;
  assert.match((line + rest).slice(-2000), /^[Ab1]+ HTTP/, "cut inside the code");
  assert.doesNotMatch(end.output, /Ab1/);
  assert.match(end.output, /^HTTP\/1\.1\ny+$/);
});
