// The Vault password in the app (VP-2; wiki `security/vault-password-unlock`), with no page: what a new password must be
// and what a refusal means; an ask's part the password answers, which no row, sweep or key ever answers in passing; this
// screen's unlock of Settings' Vault (`settings/vaultLock.ts`), its token in memory alone, sent with every read and change
// and ended by Lock, time, the hub's word and a switch of hub; and guards on the source. The parts drawn and pressed on a
// real hub: vault-password-e2e.test.mjs.

import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const src = (p) => readFileSync(resolve(HERE, "../src", p), "utf8");
const code = (p) => src(p).replace(/^\s*\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");

const W = await load("secret-form/vaultWords");
const [L, U, Q, O, R] = await loadMany(["asks/vaultLocked", "asks/vaultUnlock", "asks/quick", "asks/ownParts", "asks/rowAnswer"]);

test("a new password: 8 bytes to 1,024, never blank, never trimmed", () => {
  assert.equal(W.newPasswordProblem(""), "Required");
  assert.equal(W.newPasswordProblem("          "), "Required");
  assert.equal(W.newPasswordProblem("1234567"), "At least 8 characters");
  assert.equal(W.newPasswordProblem("12345678"), "");
  assert.equal(W.newPasswordProblem(" 123456 "), "", "its spaces are its own");
  assert.equal(W.newPasswordProblem("éééé"), "", "counted in bytes, as the hub does");
  assert.equal(W.newPasswordProblem("x".repeat(1024)), "");
  assert.equal(W.newPasswordProblem("x".repeat(1025)), "Too long");
  assert.equal(W.confirmProblem("12345678", ""), "Required");
  assert.equal(W.confirmProblem("12345678", "12345678 "), "Passwords don't match");
  assert.equal(W.confirmProblem("12345678", "12345678"), "");
});

test("a refusal is read from the hub's own words, as its source has them", () => {
  const rs = (p) => readFileSync(resolve(HERE, "../../../crates/hub/src", p), "utf8");
  const said = (text, name) => new RegExp(`${name}: &str = "([^"]+)"`).exec(text)?.[1];
  const unlock = rs("vault_unlock.rs");
  const lock = rs("keys/vault_lock.rs");
  const wrong = said(unlock, "WRONG");
  const key = said(unlock, "WRONG_RECOVERY");
  assert.ok(wrong && key);
  assert.deepEqual(W.vaultRefusal(wrong), { why: "wrong", words: "Wrong password" });
  assert.deepEqual(W.vaultRefusal(`${wrong}: 2 tries left`), { why: "wrong", words: "Wrong password" });
  assert.deepEqual(W.vaultRefusal(key), { why: "wrong", words: "Wrong recovery key" });
  assert.deepEqual(W.vaultRefusal(`${wrong}: this link is used up; ask for a new one`), { why: "spent", words: "No tries left" });
  assert.deepEqual(W.vaultRefusal("too many wrong passwords: try again in 4 seconds"), { why: "wait", words: "Too many tries. Try again in 4 s" });
  assert.equal(W.vaultRefusal(said(lock, "NOT_ON")).why, "off");
  assert.equal(W.vaultRefusal(said(rs("secret_intake.rs"), "IN_THE_APP_ALONE")).why, "app");
  assert.equal(W.vaultRefusal("this ask was changed since: read it again").why, "changed");
  assert.equal(W.vaultRefusal("no open part by that id").why, "changed");
  // Too many tries with other links that are good no more: to wait, whatever link this is.
  assert.deepEqual(W.vaultRefusal(said(rs("secret_intake.rs"), "TOO_MANY")), { why: "wait", words: "Too many tries. Try again in a minute" });
  assert.deepEqual(W.vaultRefusal("anything else"), { why: "other", words: "" });
  assert.deepEqual(W.vaultRefusal(undefined), { why: "other", words: "" });
  // What `vaultLock.ts` reads as this screen's unlock having ended.
  const shut = /const SHUT = \/(.+)\/i;/.exec(src("settings/vaultLock.ts"))[1];
  assert.match(said(unlock, "SETTINGS_LOCKED"), new RegExp(shut, "i"));
});

test("a recovery key's groups, an amount, the tries left", () => {
  assert.deepEqual(W.keyGroups("PRK1-ABCD-EFGH"), ["PRK1", "ABCD", "EFGH"]);
  assert.equal(W.triesWords(1), "1 try left");
  assert.equal(W.triesWords(2), "2 tries left");
  assert.match(W.moneyWords(1250, "usd"), /12\.50/);
  assert.match(W.moneyWords(5000, "JPY"), /5,000/);
  assert.equal(W.moneyWords(null, "USD"), "");
  assert.equal(W.actionWords("card_fill"), "Fill card");
  assert.equal(W.actionWords("use"), "");
  assert.equal(W.actionWords("toString"), "");
});

test("a name all in capitals reads as a title; any other is a person's own, and stays", () => {
  for (const [name, title] of [
    ["TRAVEL_CARD", "Travel card"],
    ["STRIPE_API_KEY", "Stripe API key"],
    ["AWS_PROD_2", "AWS prod 2"],
    ["GITHUB_LOGIN", "GitHub login"],
    ["CONSTRUCTOR_KEY", "Constructor key"],
  ])
    assert.equal(W.itemTitle(name), title);
  for (const name of ["", "X", "STRIPE", "github-token", "Travel_Card", "demo/imessage-token", "_KEY", "A__B", "vs_a1/item"]) assert.equal(W.itemTitle(name), name);
});

const part = (spec, more = {}) => ({ id: "p1", spec, ...more });
const ask = (...parts) => ({ id: "ask_1", title: "Buy it", state: "open", parts });
const UNLOCK = { kind: "vault_unlock", secret: "SUPPLIER_LOGIN", action: "login_fill", reason: "Download\u0000 the invoices", target: "portal.example.com" };
const SPEND = { kind: "spend", vendor: "Hetzner", item: "Hosting", amount: 1250, currency: "USD", card: "TRAVEL_CARD" };
const none = () => ({});

test("a vault_unlock part: its item, use, place and reason, and how it was answered", () => {
  assert.deepEqual(U.readVaultUnlock(UNLOCK), { secret: "SUPPLIER_LOGIN", label: "", action: "login_fill", kind: "Password", reason: "Download the invoices", target: "portal.example.com" });
  assert.deepEqual(U.readVaultUnlock({ kind: "vault_unlock", secret: "X" }), { secret: "X", label: "", action: "use", kind: "", reason: "", target: "" });
  assert.equal(U.unlockHeading({ secret: "X" }), "Unlock X?");
  // By its label where one is said, else by its name as a title.
  assert.equal(U.readVaultUnlock({ ...UNLOCK, label: "Supplier portal" }).label, "Supplier portal");
  assert.equal(U.unlockHeading({ secret: "SUPPLIER_LOGIN", label: "Supplier portal" }), "Unlock Supplier portal?");
  assert.equal(U.unlockHeading({ secret: "SUPPLIER_LOGIN" }), "Unlock Supplier login?");
  assert.equal(U.unlockDone({ value: { kind: "yes" } }).word, "Allowed");
  assert.equal(U.unlockDone({ value: { kind: "no" } }).word, "Denied");
  assert.equal(U.unlockDone({ value: { kind: "text" } }).word, "Answered in words");
});

test("nothing answers what the Vault password answers in passing: no tick, no sweep, no A key, no answer bar", () => {
  L.vaultLockedBy(() => true);
  try {
    for (const spec of [UNLOCK, SPEND]) {
      const a = ask(part(spec, { recommended: "yes" }));
      assert.ok(L.takesVaultPassword(a.parts[0]), spec.kind);
      assert.ok(O.isOwnPart(a.parts[0]), spec.kind);
      assert.ok(Q.reviewFirst(a.parts[0]));
      assert.equal(Q.approvablePart(a), null);
      assert.equal(Q.quickPlan(a), null);
      assert.equal(Q.recommendationOf(a.parts[0]), null);
      assert.equal(Q.outsideOrDeleting(a), true);
      assert.deepEqual(R.rowAnswer(a, none), { ok: false, why: "Vault password" });
    }
    // One approved in Link has no vault card, and one answered reads as any spend does.
    assert.equal(L.isLockedSpendPart(part({ kind: "spend", vendor: "x", amount: 1, currency: "USD" })), false);
    assert.equal(L.isLockedSpendPart(part(SPEND, { answer: { value: { kind: "yes" } } })), false);
  } finally {
    L.vaultLockedBy(() => false);
  }
});

test("with no Vault password on, a purchase on a vault card is answered as it always was", () => {
  const a = ask(part(SPEND));
  assert.equal(L.isLockedSpendPart(a.parts[0]), false);
  assert.equal(O.isOwnPart(a.parts[0]), false);
  assert.equal(Q.reviewFirst(a.parts[0]), false);
  assert.equal(Q.approvablePart(a)?.id, "p1");
  assert.equal(Q.quickPlan(a)?.label, "Approve");
  assert.equal(R.rowAnswer(a, none).ok, true);
});

// ---- This screen's unlock ----

const g = (globalThis.__vl = { sent: [], reads: [], answer: () => ({ ok: true }), list: () => ({ secrets: [] }), features: ["feat:vault_password"], line: "open" });
const SYNC = `const status = () => ({ features: globalThis.__vl.features, line: globalThis.__vl.line, member: "mem_1" });
const send = (name, args) => { globalThis.__vl.sent.push([name, args]); return { answer: Promise.resolve().then(() => globalThis.__vl.answer(name, args)) }; };
const read = (name, args) => { globalThis.__vl.reads.push([name, args]); return Promise.resolve().then(() => globalThis.__vl.list(args)); };`;
// What a page tells of being looked at again, heard by the module as it loads.
globalThis.document = new EventTarget();
globalThis.window = new EventTarget();
const [V, HS, VL] = await loadMany(["settings/vaultLock", "shell/hubSwitch", "asks/vaultLocked"], { "../sync": SYNC, "../features": 'const hasFeature = (id) => (globalThis.__vl.features ?? []).includes("feat:" + id);' });
let closed = 0;
V.onVaultShut(() => closed++);

beforeEach(() => {
  g.answer = () => ({ ok: true });
  g.list = () => ({ secrets: [] });
  g.features = ["feat:vault_password"];
  g.line = "open";
  HS.hubSwitched();
  g.sent.length = 0;
  g.reads.length = 0;
  closed = 0;
  VL.vaultLockedBy(() => true);
});
const unlock = async (token = "vsu_a") => {
  g.answer = (name) => (name === "vault.settings_unlock" ? { ok: true, output: { settings_token: token, expires_at: 1 } } : { ok: true });
  assert.deepEqual(await V.unlockVault({ password: "correct horse" }), { ok: true });
  g.sent.length = 0;
};

test("the workspace's word of the lock: off unless it says on, links allowed unless it says not", () => {
  assert.deepEqual(V.vaultLockOf(undefined), { enabled: false, channels_may_unlock: true });
  assert.deepEqual(V.vaultLockOf({ vault_lock: { enabled: true } }), { enabled: true, channels_may_unlock: true });
  assert.deepEqual(V.vaultLockOf({ vault_lock: { enabled: true, channels_may_unlock: false } }), { enabled: true, channels_may_unlock: false });
});

test("shut until unlocked; every read and change then carries the token, and Lock ends it here and at the hub", async () => {
  assert.equal(V.vaultShut(), true);
  await unlock();
  assert.equal(V.vaultShut(), false);
  await V.vaultRead();
  await V.vaultSend("secret.delete", { name: "X" }).answer;
  assert.deepEqual(g.reads, [["secrets.list", { settings_token: "vsu_a" }]]);
  assert.deepEqual(g.sent, [["secret.delete", { name: "X", settings_token: "vsu_a" }]]);
  g.sent.length = 0;
  closed = 0;
  V.lockVault();
  assert.equal(V.vaultShut(), true);
  assert.equal(closed, 1, "what was read is let go");
  assert.deepEqual(g.sent, [["vault.settings_lock", { settings_token: "vsu_a" }]]);
  await V.vaultRead();
  assert.deepEqual(g.reads.at(-1), ["secrets.list", {}], "the token is gone");
});

test("with the line down, Lock shuts it here and leaves nothing to be sent later", async () => {
  await unlock();
  g.line = "closed";
  V.lockVault();
  assert.equal(V.vaultShut(), true);
  assert.deepEqual(g.sent, []);
});

test("the hub's word that the unlock ended shuts it: on a read, and on a change", async () => {
  await unlock();
  g.list = () => ({ vault_locked: true, secrets: [], items: [], total: 0 });
  assert.deepEqual(await V.vaultRead(), { shut: true, answer: null });
  assert.equal(V.vaultShut(), true);
  await unlock();
  g.answer = () => ({ ok: false, reason: "Settings' Vault is locked: unlock it with the Vault password first" });
  await V.vaultSend("secret.set_policy", {}).answer;
  await new Promise((r) => setTimeout(r));
  assert.equal(V.vaultShut(), true);
  // Any other refusal is its caller's to say, and ends nothing.
  await unlock();
  g.answer = () => ({ ok: false, reason: "only the owner" });
  await V.vaultSend("secret.set_policy", {}).answer;
  await new Promise((r) => setTimeout(r));
  assert.equal(V.vaultShut(), false);
});

test("a read about one item (an earlier version's) carries the token, ends with it, and brings nothing once shut", async () => {
  const list = (fn) => (g.list = fn);
  await unlock();
  g.reads.length = 0;
  list(() => ({ name: "X", versions: [] }));
  assert.deepEqual(await V.vaultReadOne("secret.history", { name: "X" }), { name: "X", versions: [] });
  assert.deepEqual(g.reads, [["secret.history", { name: "X", settings_token: "vsu_a" }]]);
  // Another refusal is its caller's to say; the hub's word that the unlock ended shuts it.
  list(() => Promise.reject(new Error("only the owner")));
  await assert.rejects(V.vaultReadOne("secret.history", { name: "X" }), /only the owner/);
  assert.equal(V.vaultShut(), false);
  list(() => Promise.reject(new Error("Settings' Vault is locked: unlock it with the Vault password first")));
  await assert.rejects(V.vaultReadOne("secret.history", { name: "X" }), /is locked/);
  assert.equal(V.vaultShut(), true);
  // Locked while it was on its way.
  await unlock();
  let release;
  const wait = new Promise((r) => (release = r));
  list(async () => (await wait, { name: "X", versions: [{ version: 1 }] }));
  const going = V.vaultReadOne("secret.history", { name: "X" });
  V.lockVault();
  release();
  await assert.rejects(going, /shut meanwhile/);
});

test("an answer to a read from before an unlock never ends that unlock: it is read again with it", async () => {
  let release;
  const wait = new Promise((r) => (release = r));
  g.list = async (args) => (args.settings_token ? { secrets: [{ name: "X" }], vault_locked: false } : (await wait, { vault_locked: true, secrets: [] }));
  const early = V.vaultRead();
  await unlock();
  release();
  assert.deepEqual(await early, { shut: false, answer: { secrets: [{ name: "X" }], vault_locked: false } });
  assert.equal(V.vaultShut(), false);
});

test("fifteen minutes with nothing read or changed shut it; a use starts them over", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  await unlock();
  t.mock.timers.tick(V.IDLE_MS - 1);
  await V.vaultRead();
  t.mock.timers.tick(V.IDLE_MS - 1);
  assert.equal(V.vaultShut(), false);
  t.mock.timers.tick(1);
  assert.equal(V.vaultShut(), true);
});

test("the clock alone ends it: awake again with the timer stood still, it is shut at once and never read with", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000 });
  for (const [on, event] of [[document, "visibilitychange"], [window, "pageshow"], [window, "focus"]]) {
    await unlock();
    t.mock.timers.setTime(Date.now() + V.IDLE_MS - 1);
    on.dispatchEvent(new Event(event));
    assert.equal(V.vaultShut(), false, `${event}, its time not over`);
    t.mock.timers.setTime(Date.now() + 1);
    assert.equal(V.vaultShut(), true, "nothing is drawn from it, whatever was heard");
    assert.deepEqual(g.sent, []);
    closed = 0;
    on.dispatchEvent(new Event(event));
    assert.equal(closed, 1, `${event}: what was read is let go`);
    assert.deepEqual(g.sent, [["vault.settings_lock", { settings_token: "vsu_a" }]]);
  }
  // Nothing heard: it is ended first, by a read (which asks nothing) as by a change (which goes without it).
  for (const use of [() => V.vaultRead(), () => V.vaultSend("secret.delete", { name: "X" }).answer]) {
    await unlock();
    g.reads.length = 0;
    t.mock.timers.setTime(Date.now() + V.IDLE_MS);
    await use();
    assert.deepEqual(g.sent[0], ["vault.settings_lock", { settings_token: "vsu_a" }]);
    assert.deepEqual(g.reads, []);
    for (const [, args] of g.sent.slice(1)) assert.ok(!("settings_token" in args));
  }
  // Over while a read was on its way: its answer does not start it over.
  await unlock();
  g.list = () => (t.mock.timers.setTime(Date.now() + V.IDLE_MS), { secrets: [{ name: "X" }] });
  assert.deepEqual(await V.vaultRead(), { shut: true, answer: null });
  assert.equal(V.vaultShut(), true);
});

test("a wake that tells the page nothing: looked at every 30 seconds while an unlock lasts, and no longer", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setInterval"], now: 1_000 });
  await unlock();
  t.mock.timers.tick(30_000);
  assert.equal(V.vaultShut(), false, "its time not over");
  assert.equal(closed, 0);
  // Asleep past its time, its own timer (a real one here) stood still, and nothing said on waking.
  t.mock.timers.setTime(Date.now() + V.IDLE_MS);
  t.mock.timers.tick(30_000);
  assert.equal(closed, 1, "what was read is let go");
  assert.deepEqual(g.sent, [["vault.settings_lock", { settings_token: "vsu_a" }]]);
  t.mock.timers.reset();

  // One at a time, and none once it is locked, the hub is another, or the password is turned off.
  const made = new Set();
  const set = globalThis.setInterval;
  const clear = globalThis.clearInterval;
  let unrefs = 0;
  globalThis.setInterval = (fn, ms) => {
    const one = { fn, ms, unref: () => unrefs++ };
    made.add(one);
    return one;
  };
  globalThis.clearInterval = (one) => void made.delete(one);
  try {
    for (const end of [V.lockVault, HS.hubSwitched]) {
      await unlock();
      await unlock("vsu_b");
      assert.deepEqual([...made].map((one) => one.ms), [30_000]);
      end();
      assert.equal(made.size, 0);
    }
    assert.equal(unrefs, 4, "none keeps a process alive");
  } finally {
    globalThis.setInterval = set;
    globalThis.clearInterval = clear;
  }
  assert.match(code("settings/vaultLock.ts"), /function drop\(\): void \{[^}]*clearInterval\(watch\);/, "nor once the password is off");
});

test("a read the app makes by itself never starts the fifteen minutes over, by the timer or by the clock", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 1_000 });
  await unlock();
  for (let i = 0; i < 14; i++) {
    t.mock.timers.tick(60_000);
    assert.equal((await V.vaultRead({ passive: true })).shut, false);
  }
  t.mock.timers.tick(60_000 - 1);
  assert.equal(V.vaultShut(), false);
  t.mock.timers.tick(1);
  assert.equal(V.vaultShut(), true);
  // Its time over already, it locks and reads nothing with the unlock.
  t.mock.timers.reset();
  t.mock.timers.enable({ apis: ["Date"], now: 1_000 });
  await unlock();
  g.reads.length = 0;
  t.mock.timers.setTime(1_000 + V.IDLE_MS);
  assert.deepEqual(await V.vaultRead({ passive: true }), { shut: true, answer: null });
  assert.deepEqual(g.sent, [["vault.settings_lock", { settings_token: "vsu_a" }]]);
  assert.deepEqual(g.reads, []);
});

test("what the app reads by itself says so: a source synced, a line that came back, an ask's card", () => {
  assert.match(code("settings/VaultSection.tsx"), /createEffect\(pulled, \(\) => \{[^}]*refreshVault\(true, \{ passive: true \}\)/);
  const parts = code("settings/vaultParts.tsx");
  for (const m of parts.matchAll(/refreshVault\((?!force)[^\n]*/g)) assert.match(m[0], /passive: true/, m[0]);
});

/** An answer held back until `release()`, whatever else is asked meanwhile. */
function held(name, output) {
  let release;
  const wait = new Promise((r) => (release = r));
  g.answer = async (n) => (n === name ? (await wait, { ok: true, output }) : { ok: true, output: { settings_token: "vsu_later" } });
  return () => release();
}
const cameBack = () => new Promise((r) => setTimeout(r));

test("another hub while an unlock was on its way: its answer opens nothing, and nothing of it is said there", async () => {
  const release = held("vault.settings_unlock", { settings_token: "vsu_a" });
  const going = V.unlockVault({ password: "correct horse" });
  HS.hubSwitched();
  release();
  assert.deepEqual(await going, { ok: false, why: "", wrong: false });
  assert.equal(V.vaultShut(), true);
  await V.vaultRead();
  assert.deepEqual(g.reads, [["secrets.list", {}]], "hub B never gets hub A's token");
  assert.deepEqual(g.sent.map(([n]) => n), ["vault.settings_unlock"]);
});

test("Lock while an unlock was on its way: it stays locked, and the hub is told to end it", async () => {
  const release = held("vault.settings_unlock", { settings_token: "vsu_a" });
  const going = V.unlockVault({ password: "correct horse" });
  V.lockVault();
  release();
  assert.equal((await going).ok, false);
  assert.equal(V.vaultShut(), true);
  assert.deepEqual(g.sent.at(-1), ["vault.settings_lock", { settings_token: "vsu_a" }]);
});

test("another hub while the password was being changed: the new one is never sent to it", async () => {
  await unlock();
  const release = held("vault.password_change", { recovery_key: "PRK1-WXYZ" });
  const going = V.changeVaultPassword({ password: "correct horse" }, "battery staple", true);
  await cameBack();
  assert.equal(V.vaultShut(), false, "open as it started, it stays drawn");
  HS.hubSwitched();
  release();
  assert.deepEqual(await going, { ok: false, why: "", wrong: false }, "nor is the first one's recovery key told over it");
  assert.deepEqual(g.sent.map(([n]) => n), ["vault.password_change"]);
  assert.equal(V.vaultShut(), true);
});

test("another hub while the new password was unlocking it: the token is not taken", async () => {
  await unlock();
  let release;
  const wait = new Promise((r) => (release = r));
  g.answer = async (n) => (n === "vault.settings_unlock" ? (await wait, { ok: true, output: { settings_token: "vsu_new" } }) : { ok: true, output: { recovery_key: "PRK1-WXYZ" } });
  const going = V.changeVaultPassword({ password: "correct horse" }, "battery staple", true);
  await cameBack();
  assert.equal(g.sent.at(-1)[0], "vault.settings_unlock");
  HS.hubSwitched();
  release();
  assert.deepEqual(await going, { ok: false, why: "", wrong: false });
  await V.vaultRead();
  assert.deepEqual(g.reads.at(-1), ["secrets.list", {}]);
});

test("Lock while the password was being changed: not unlocked again, and the new recovery key is told all the same", async () => {
  await unlock();
  const release = held("vault.password_change", { recovery_key: "PRK1-WXYZ" });
  const going = V.changeVaultPassword({ password: "correct horse" }, "battery staple", true);
  await cameBack();
  V.lockVault();
  assert.equal(V.vaultShut(), true, "at once, with the change still on its way");
  release();
  assert.equal((await going).recoveryKey, "PRK1-WXYZ");
  assert.equal(V.vaultShut(), true);
  assert.deepEqual(g.sent.map(([n]) => n), ["vault.password_change", "vault.settings_lock"]);
});

test("Lock or another hub while it was being set: no unlock is taken; the key is told on its own hub alone", async () => {
  for (const [end, did] of [
    [V.lockVault, { ok: true, recoveryKey: "PRK1-ABCD" }],
    [HS.hubSwitched, { ok: false, why: "", wrong: false }],
  ]) {
    const release = held("vault.password_enable", { recovery_key: "PRK1-ABCD", settings_token: "vsu_set" });
    const going = V.setVaultPassword("correct horse");
    end();
    release();
    assert.deepEqual(await going, did);
    assert.equal(V.vaultShut(), true);
    await V.vaultRead();
    assert.deepEqual(g.reads.at(-1), ["secrets.list", {}]);
  }
});

test("a change given up on lets the vault go at once, and nothing it brings late is taken", async () => {
  // A new password with its answer on its way: the old unlock ends with it, and the new password is never sent again.
  await unlock();
  let release = held("vault.password_change", { recovery_key: "PRK1-WXYZ" });
  let stop = new AbortController();
  let going = V.changeVaultPassword({ password: "correct horse" }, "battery staple", true, stop.signal);
  await cameBack();
  stop.abort();
  g.list = () => ({ vault_locked: true, secrets: [] });
  assert.equal((await V.vaultRead({ passive: true })).shut, true);
  assert.equal(V.vaultShut(), true, "the hub's word is taken, with the answer still out");
  release();
  await going;
  assert.deepEqual(g.sent.map(([n]) => n), ["vault.password_change"], "not unlocked with it");
  assert.equal(V.vaultShut(), true);

  // Nothing read meanwhile: the answer itself says the old unlock is over.
  g.list = () => ({ secrets: [] });
  await unlock();
  release = held("vault.password_change", {});
  stop = new AbortController();
  going = V.changeVaultPassword({ password: "correct horse" }, "battery staple", true, stop.signal);
  await cameBack();
  stop.abort();
  assert.equal(V.vaultShut(), false, "it may never have been made: the unlock there is stands");
  release();
  await going;
  assert.equal(V.vaultShut(), true);
  assert.deepEqual(g.sent.map(([n]) => n), ["vault.password_change"]);

  // Refused, it stands still.
  await unlock();
  stop = new AbortController();
  g.answer = async () => (await cameBack(), { ok: false, reason: "that is not the Vault password" });
  going = V.changeVaultPassword({ password: "x" }, "battery staple", true, stop.signal);
  stop.abort();
  await going;
  assert.equal(V.vaultShut(), false);

  // Given up on while it was unlocking again: that unlock is given back.
  let open;
  const wait = new Promise((r) => (open = r));
  g.sent.length = 0;
  g.answer = async (n) => (n === "vault.settings_unlock" ? (await wait, { ok: true, output: { settings_token: "vsu_late" } }) : { ok: true, output: { recovery_key: "PRK1-WXYZ" } });
  stop = new AbortController();
  going = V.changeVaultPassword({ password: "correct horse" }, "battery staple", true, stop.signal);
  await cameBack();
  stop.abort();
  open();
  await going;
  assert.equal(V.vaultShut(), true);
  assert.deepEqual(g.sent.at(-1), ["vault.settings_lock", { settings_token: "vsu_late" }]);
});

test("a first password given up on: its late unlock is given back, and the vault it locked is shut", async () => {
  VL.vaultLockedBy(() => false);
  const release = held("vault.password_enable", { recovery_key: "PRK1-ABCD", settings_token: "vsu_set" });
  const stop = new AbortController();
  const going = V.setVaultPassword("correct horse", stop.signal);
  await cameBack();
  stop.abort();
  // The hub set it all the same, and the workspace's row says so.
  VL.vaultLockedBy(() => true);
  await cameBack();
  assert.equal(V.vaultShut(), true, "not held open by what was given up on");
  release();
  await going;
  assert.equal(V.vaultShut(), true);
  assert.deepEqual(g.sent.at(-1), ["vault.settings_lock", { settings_token: "vsu_set" }]);
  await V.vaultRead();
  assert.deepEqual(g.reads.at(-1), ["secrets.list", {}]);
});

test("the next try is never ended by the one given up on, whichever way that one ends", async () => {
  for (const [ok, first] of [[true, "it was made"], [false, "it was refused"]]) {
    await unlock();
    const outs = [];
    g.answer = (n) => (n === "vault.password_change" ? new Promise((r) => outs.push(r)) : { ok: true, output: { settings_token: "vsu_new" } });
    const stop = new AbortController();
    const one = V.changeVaultPassword({ password: "correct horse" }, "battery staple", true, stop.signal);
    await cameBack();
    stop.abort();
    const two = V.changeVaultPassword({ password: "battery staple" }, "a third one", true, new AbortController().signal);
    await cameBack();
    closed = 0;
    outs[0](ok ? { ok: true, output: { recovery_key: "PRK1-LOST" } } : { ok: false, reason: "that is not the Vault password" });
    await one;
    // What the hub ended with either is not said over a change still on its way.
    g.list = () => ({ vault_locked: true, secrets: [] });
    await V.vaultRead({ passive: true });
    assert.deepEqual([V.vaultShut(), closed], [false, 0], `${first}: the next one still holds the vault as it was`);
    assert.ok(!g.sent.some(([n]) => n === "vault.settings_unlock"), first);
    outs[1]({ ok: true, output: { recovery_key: "PRK1-TOLD" } });
    assert.equal((await two).recoveryKey, "PRK1-TOLD");
    assert.deepEqual(g.sent.filter(([n]) => n === "vault.settings_unlock"), [["vault.settings_unlock", { password: "a third one" }]], first);
    assert.equal(V.vaultShut(), false);
    V.lockVault();
    g.list = () => ({ secrets: [] });
  }
});

test("what the hub before said, come late, shuts and opens nothing here", async () => {
  VL.vaultLockedBy(() => false);
  let release;
  const wait = new Promise((r) => (release = r));
  g.list = async () => (await wait, { vault_locked: true, secrets: [] });
  g.answer = async () => (await wait, { ok: false, reason: "Settings' Vault is locked: unlock it with the Vault password first" });
  const read = V.vaultRead();
  const sent = V.vaultSend("secret.set_policy", {}).answer;
  HS.hubSwitched();
  release();
  assert.deepEqual(await read, { shut: true, answer: null });
  await sent;
  await cameBack();
  assert.equal(V.vaultShut(), false);
});

test("the password changed from a sheet over a shut vault: nothing is drawn behind it till it is unlocked", async () => {
  assert.equal(V.vaultShut(), true);
  const release = held("vault.password_change", {});
  const going = V.changeVaultPassword({ password: "correct horse" }, "battery staple", false);
  await cameBack();
  assert.equal(V.vaultShut(), true, "its entries and the sources the workspace's row names stay shut");
  release();
  assert.equal((await going).ok, true);
  assert.equal(V.vaultShut(), false, "proved, and unlocked with the new one");
  // Refused, it was never open.
  V.lockVault();
  g.answer = () => ({ ok: false, reason: "that is not the Vault password" });
  const no = V.changeVaultPassword({ password: "x" }, "battery staple", false);
  assert.equal(V.vaultShut(), true);
  assert.equal((await no).wrong, true);
  assert.equal(V.vaultShut(), true);
});

test("the hub ending the old unlock as the password changes does not end the change", async () => {
  await unlock();
  g.list = () => ({ vault_locked: true, secrets: [] });
  const release = held("vault.password_change", {});
  const going = V.changeVaultPassword({ password: "correct horse" }, "battery staple", false);
  await cameBack();
  assert.equal((await V.vaultRead({ passive: true })).shut, true);
  release();
  await going;
  assert.equal(V.vaultShut(), false);
});

test("another hub never gets this one's token", async () => {
  await unlock();
  HS.hubSwitched();
  await V.vaultRead();
  assert.deepEqual(g.reads.at(-1), ["secrets.list", {}]);
});

test("a hub that does not say feat:vault_password is asked exactly as before, and nothing is shut", async () => {
  g.features = ["feat:vault_sync_ui"];
  VL.vaultLockedBy(() => false);
  assert.equal(V.vaultPasswordOffered(), false);
  assert.equal(V.vaultShut(), false);
  await V.vaultRead();
  await V.vaultSend("secret.set_policy", { secret: "X" }).answer;
  assert.deepEqual(g.reads, [["secrets.list", {}]]);
  assert.deepEqual(g.sent, [["secret.set_policy", { secret: "X" }]]);
});

test("setting it gives the recovery key and leaves this screen unlocked; changing it unlocks again with the new one", async () => {
  g.answer = (name) => (name === "vault.password_enable" ? { ok: true, output: { recovery_key: "PRK1-ABCD", settings_token: "vsu_set" } } : { ok: true });
  assert.deepEqual(await V.setVaultPassword("correct horse"), { ok: true, recoveryKey: "PRK1-ABCD" }, "the token is never handed on");
  assert.equal(V.vaultShut(), false);
  g.sent.length = 0;
  g.answer = (name) => (name === "vault.password_change" ? { ok: true, output: { recovery_key: "PRK1-WXYZ" } } : { ok: true, output: { settings_token: "vsu_new" } });
  const did = await V.changeVaultPassword({ recovery_key: "PRK1-ABCD" }, "battery staple", true);
  assert.equal(did.recoveryKey, "PRK1-WXYZ");
  assert.deepEqual(g.sent, [
    ["vault.password_change", { recovery_key: "PRK1-ABCD", new_password: "battery staple", rotate_recovery_key: true }],
    ["vault.settings_unlock", { password: "battery staple" }],
  ]);
  await V.vaultRead();
  assert.equal(g.reads.at(-1)[1].settings_token, "vsu_new");
});

test("an ask's part is answered in one command: the password, the recovery key, or a no with neither", async () => {
  await V.unlockForAsk("ask_1", "p1", { password: "correct horse" }, { expect_rev: 7 });
  await V.unlockForAsk("ask_1", "p1", { recovery_key: "PRK1-ABCD" }, {});
  await V.unlockForAsk("ask_1", "p1", { deny: true }, {});
  assert.deepEqual(g.sent, [
    ["vault.unlock_for_ask", { ask: "ask_1", part: "p1", password: "correct horse", expect_rev: 7 }],
    ["vault.unlock_for_ask", { ask: "ask_1", part: "p1", recovery_key: "PRK1-ABCD" }],
    ["vault.unlock_for_ask", { ask: "ask_1", part: "p1", deny: true }],
  ]);
  g.answer = () => ({ ok: false, reason: "that is not the Vault password" });
  assert.deepEqual(await V.unlockForAsk("ask_1", "p1", { password: "x" }, {}), { ok: false, why: "Wrong password", wrong: true, changed: false });
});

// ---- The source ----

const FILES = ["settings/vaultLock.ts", "settings/VaultLockParts.tsx", "secret-form/VaultPassword.tsx", "secret-form/VaultUnlockForm.tsx", "secret-form/VaultPasswordSetupForm.tsx", "secret-form/vaultWords.ts", "asks/VaultUnlockPart.tsx", "asks/vaultUnlock.ts", "asks/vaultLocked.ts"];

test("no password, recovery key or token is stored, logged or put in a signal as typed", () => {
  for (const f of FILES) {
    const text = code(f);
    for (const bad of ["localStorage", "sessionStorage", "indexedDB", "console.", "document.cookie", "history."]) assert.ok(!text.includes(bad), `${f} names ${bad}`);
    assert.ok(!text.includes("·"), `${f}: no mid-dot`);
    assert.ok(!/type="password"/.test(text), `${f}: no field a browser offers to keep`);
  }
  const fields = code("secret-form/VaultPassword.tsx");
  assert.ok(!/set[A-Z]\w*\([^)]*\.value\b/.test(fields.replace(/set\w+Why\((new|confirm)\w*Problem\([^;]*/g, "")), "what is typed is never put in a signal");
  assert.match(fields, /onCleanup\(\(\) => \{[^}]*if \(el\) el\.value = "";/, "a field gone from the page is emptied");
  // Emptied as the press is taken, before anything is awaited.
  for (const [f, wipe, sent] of [
    ["settings/VaultLockParts.tsx", "proof?.wipe();", "await unlockVault("],
    ["asks/VaultUnlockPart.tsx", "proof?.wipe();\n    setWhy", "await unlockForAsk("],
    ["secret-form/VaultUnlockForm.tsx", "proof?.wipe();\n    setWhy", "await props.send("],
    ["secret-form/VaultPasswordSetupForm.tsx", "fields?.wipe();\n    setWhy", "await props.send("],
  ]) {
    const text = code(f);
    const at = text.indexOf(sent);
    assert.ok(at > 0 && text.lastIndexOf(wipe, at) > 0, `${f}: wiped before it is sent`);
  }
});

test("every read and change of the vault in Settings goes with this screen's unlock", () => {
  for (const f of ["VaultAdd.tsx", "VaultEntry.tsx", "VaultConflictSheet.tsx", "VaultSources.tsx", "VaultSourceWizard.tsx", "vaultWrites.ts", "vaultParts.tsx"]) {
    const text = code(`settings/${f}`);
    // Finding where a manager can sync tells nothing of the vault, and takes no token.
    for (const m of text.matchAll(/(?<![A-Za-z])send\("([^"]+)"/g)) assert.equal(m[1], "vault.source_probe", `${f} sends ${m[1]} without it`);
    assert.ok(!/read\("secrets\.list"/.test(text), `${f} reads the vault without it`);
  }
});

test("an answer here never closes the ask over what was typed in its other questions: they go first, on the page and on a card", () => {
  assert.match(code("asks/VaultUnlockPart.tsx"), /await props\.ensureActive\?\.\(\{ kind: yes \? "yes" : "no" \}\)/, "told the answer about to go");
  for (const part of ["VaultUnlockPart", "VaultSpendPart"]) {
    assert.match(code("asks/AskCard.tsx"), new RegExp(`<${part} [^\\n]*ensureActive=\\{props\\.ensureActive\\}`), part);
    assert.match(code("asks/AskView.tsx"), new RegExp(`<${part} [^\\n]*ensureActive=\\{\\(value\\) => ensureActive\\(str\\(p\\(\\)\\.id\\), value\\)\\}`), part);
  }
});

test("the workspace row's policies and sources are never read for drawing while the vault is shut", () => {
  assert.match(code("settings/vaultParts.tsx"), /vaultSyncEnabled\(\) && !vaultShut\(\) \? sourcesOf/);
  assert.match(code("settings/vaultParts.tsx"), /vaultEntries = \(\): VaultEntry\[\] \| null => \(vaultShut\(\) \? null : entries\(\)\)/);
  const area = code("settings/VaultSection.tsx");
  assert.match(area, /<Show when=\{!vaultShut\(\)\} fallback=\{<VaultGate \/>\}>/);
  assert.match(area, /if \(!name \|\| vaultShut\(\)\) return "Vault";/);
  // The recovery key's sheet stands outside what the gate shuts.
  assert.ok(area.indexOf("<VaultLockSheets") > area.indexOf("fallback={<VaultGate />}"));
  assert.equal((area.match(/vaultPasswordOffered\(\)/g) ?? []).length, 2, "the rows and the sheets, both behind the hub's word");
});

test("where a browser cannot cover the letters, a covered field draws none of them", () => {
  const css = code("design/vault-password.css");
  const none = /@supports not \(-webkit-text-security: disc\) \{([\s\S]*?)\n\}/.exec(css)?.[1] ?? "";
  assert.match(none, /input\.vpf-in\[data-covered\],\s*\.vpf-box > input\.vpf-in\[data-covered\]::selection \{\s*color: transparent;/);
});

test("the recovery key's sheet holds the screen till the key is saved, and goes with its hub", () => {
  const sheets = code("settings/VaultLockParts.tsx");
  assert.match(sheets, /onCleanup\(\s*beforeLeave\(\(\) => \{[^}]*return !telling && !untrack\(held\);/);
  // The line gone while a key is on its way: said, and only then may the sheet be left, its answer no longer waited for.
  assert.match(sheets, /const keyDue = \(\) => busy\(\) && \(what\(\) === "set" \|\| \(what\(\) === "change" && rotate\(\)\)\);\s*const cut = \(\) => keyDue\(\) && away\(\);/);
  assert.match(sheets, /if \(busy\(\)\) \{\s*if \(!cut\(\)\) return;\s*session\+\+;\s*going\?\.abort\(\);\s*telling = false;\s*setBusy\(false\);\s*\} else if \(held\(\)\)/);
  assert.match(sheets, /if \(gone \|\| mine !== session\) return;\s*telling = false;/);
  assert.match(sheets, /onHubSwitch\(\(\) => \{\s*session\+\+;[^}]*reset\(\);\s*props\.onClose\(\);/);
});
