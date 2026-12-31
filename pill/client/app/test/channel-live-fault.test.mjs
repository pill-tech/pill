// itm_01MAN7FHVSZR8ANN8127HEAY15: a channel's page that is already open when the hub reports a fault asks which field it
// is, as one opened on the fault does, so its button reads "Change web address" and not "Try again" until it is pressed.
// The page's state (`assistant/channelCheck.ts` over `faultOf` and `faultAction`), with no page; on a real hub it is
// channel-blocked-address-shots.mjs's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
// The browser build of Solid (the package's `node` export is its server build, which tracks nothing).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const { createMemo, createRoot, createSignal, flush } = await import(SOLID);
const [{ liveCheck }] = await loadMany(["assistant/channelCheck"], { "solid-js": `import { createEffect, createSignal } from ${JSON.stringify(SOLID)};` });
const C = await load("settings/channelPlugins", { "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));' });

const FIELDS = { auth: [{ name: "api_key_id", label: "API key ID" }], settings: [{ name: "base_url", label: "Sendblue's address", kind: "url" }, { name: "from_number", label: "From number" }] };
const LINE = { name: "iMessage", plugin: "dev.pill.sendblue" };
// As the hub's Health row has it: what is wrong in words, never the kind or the field.
const GOOD = { state: "good", since: 1, reason: "ok", checked_at: 1 };
const BLOCKED = { state: "signed_out", since: 2, reason: "Pill blocks 127.0.0.1 for this plugin.", checked_at: 2 };
const NUMBER = { ...BLOCKED, reason: "+15550100 is not a line of this account.", checked_at: 3 };
const bad = (...invalid) => ({ ok: false, error_kind: "invalid_settings", invalid });
const PASSED = { ok: true };
// Learned by the plugin that runs (a send refused): a check, which starts it afresh, passes all the same.
const LIMITED = { state: "degraded", since: 4, reason: "Linq restricts this line from sending because of its reputation.", checked_at: 4 };

/** An open page: `hub` moves its channel or its health; each check waits until `answer`ed (null: it could not be made). */
async function open(health, channel = LINE) {
  const settle = async () => (await new Promise((r) => setTimeout(r, 0)), flush());
  const asked = [];
  const told = [];
  const page = {};
  let dispose;
  createRoot((d) => {
    dispose = d;
    const [row, setRow] = createSignal(channel, { ownedWrite: true });
    const [check, setCheck] = createSignal(health, { ownedWrite: true });
    const live = liveCheck({
      fault: createMemo(() => C.faultOf(row(), check())),
      foundAt: createMemo(() => C.faultFoundAt(row(), check())),
      can: () => true,
      // With the hub's words as it was asked, as `ChannelPage` keeps them.
      ask: () => {
        const heard = check()?.reason ?? "";
        return new Promise((done) => asked.push((got) => done(got && { ...got, heard })));
      },
      failed: () => told.push("failed"),
    });
    page.read = () => {
      const got = live.checked();
      if (!(got ? !got.ok : C.channelState(row(), check()).fault)) return "Connected";
      return `${C.faultAction(got?.error_kind, FIELDS, got).label}${live.checking() ? ", checking" : ""}`;
    };
    // The page's head and card: the state word and the reason, as `ChannelPage` has them.
    page.says = () => {
      const got = live.checked();
      if (got?.ok) return "Connected";
      const word = C.pageStateWord(row(), got ? { state: "down" } : check(), live.checking());
      return C.channelState(row(), got ? { state: "down" } : check()).fault ? `${word}: ${C.faultWords(got, check())}` : word;
    };
    page.press = async () => (void live.check(false), settle());
    page.hub = async (h, c) => (h && setCheck(h), c && setRow(c), settle());
  });
  page.answer = async (got) => (asked.shift()(got), settle());
  page.waiting = () => asked.length;
  page.told = told;
  page.close = () => dispose();
  await settle();
  return page;
}

test("a fault that arrives on an open page is asked about, and the button names its field", async () => {
  const p = await open(undefined);
  assert.equal(p.read(), "Connected");
  assert.equal(p.waiting(), 0, "a channel with no fault is not checked");
  await p.hub(GOOD);
  assert.equal(p.waiting(), 0);

  await p.hub(BLOCKED);
  assert.equal(p.read(), "Try again, checking");
  assert.equal(p.waiting(), 1, "asked with nothing pressed");
  await p.answer(bad("base_url"));
  assert.equal(p.read(), "Change web address");

  await p.hub({ ...BLOCKED, checked_at: 9 });
  assert.equal(p.waiting(), 0, "the same fault found again is not asked about again");
  assert.equal(p.read(), "Change web address");
  assert.deepEqual(p.told, [], "no toast: nobody asked");
  p.close();
});

test("a page opened on a fault asks as it opens, once", async () => {
  const p = await open(BLOCKED);
  assert.equal(p.waiting(), 1);
  await p.answer(bad("base_url"));
  assert.equal(p.read(), "Change web address");
  assert.equal(p.waiting(), 0);
  p.close();
});

test("another fault takes the first one's place, and one after a passed check is never hidden by it", async () => {
  const p = await open(BLOCKED);
  await p.answer(bad("base_url"));
  await p.hub(NUMBER);
  assert.equal(p.read(), "Try again, checking", "never the old field while the new one is asked about");
  await p.answer(bad("from_number"));
  assert.equal(p.read(), "Change from number");

  await p.press();
  await p.answer(PASSED);
  assert.equal(p.read(), "Connected", "it passed, though the hub still keeps the fault");
  await p.hub(GOOD);
  assert.equal(p.read(), "Connected");
  await p.hub({ ...BLOCKED, since: 5 });
  assert.equal(p.read(), "Try again, checking");
  await p.answer(bad("base_url"));
  assert.equal(p.read(), "Change web address");
  p.close();
});

test("Try again: names the field when the first check could not be made, and reads Connected once it is mended", async () => {
  const p = await open(GOOD);
  await p.hub(BLOCKED);
  await p.answer(null);
  assert.equal(p.read(), "Try again");
  assert.deepEqual(p.told, []);

  await p.press();
  assert.equal(p.read(), "Try again, checking");
  assert.equal(p.waiting(), 1);
  await p.answer(bad("base_url"));
  assert.equal(p.read(), "Change web address");
  assert.deepEqual(p.told, ["failed"], "the one the member asked for is told");

  await p.press();
  await p.answer(PASSED);
  assert.equal(p.read(), "Connected");
  assert.deepEqual(p.told, ["failed"]);
  p.close();
});

test("an automatic check that passes never clears the hub's fault; one the member asked for does", async () => {
  // It arrives on the open page.
  const p = await open(GOOD);
  await p.hub(LIMITED);
  assert.equal(p.says(), `Checking: ${LIMITED.reason}`);
  await p.answer(PASSED);
  assert.equal(p.says(), `Needs attention: ${LIMITED.reason}`);
  assert.equal(p.read(), "Try again");
  await p.hub({ ...LIMITED, checked_at: 9 });
  assert.equal(p.waiting(), 0, "settled: not asked about again");
  assert.deepEqual(p.told, []);
  await p.press();
  await p.answer(PASSED);
  assert.equal(p.says(), "Connected");
  p.close();

  // The page opens on it.
  const q = await open(LIMITED);
  await q.answer(PASSED);
  assert.equal(q.says(), `Needs attention: ${LIMITED.reason}`);
  assert.equal(q.read(), "Try again");
  q.close();
});

test("a pass the member asked for clears the fault they saw, not one that arrived meanwhile", async () => {
  const p = await open(BLOCKED);
  await p.answer(bad("base_url"));
  await p.press();
  await p.hub(LIMITED);
  await p.answer(PASSED);
  assert.equal(p.waiting(), 1, "asked about the new one");
  await p.answer(PASSED);
  assert.equal(p.says(), `Needs attention: ${LIMITED.reason}`);
  assert.deepEqual(p.told, []);
  p.close();
});

test("a save made while a check is out is checked after it, as it was saved", async () => {
  // The hub keeps the fault through the first good check, so nothing but the save asks again.
  const p = await open(GOOD);
  await p.hub(BLOCKED);
  await p.press(); // `afterSave` asks as Try again does.
  assert.equal(p.waiting(), 1, "one check at a time");
  await p.answer(bad("base_url"));
  assert.equal(p.waiting(), 1, "asked again, with what was saved");
  assert.equal(p.says(), `Checking: ${BLOCKED.reason}`);
  assert.equal(p.read(), "Try again, checking", "never the button the old answer names");
  assert.deepEqual(p.told, []);
  await p.answer(PASSED);
  assert.equal(p.says(), "Connected");
  assert.equal(p.waiting(), 0);
  p.close();

  // What was saved is no better: that is told, as the member asked. The old answer, a pass, is dropped too.
  const q = await open(BLOCKED);
  await q.press();
  await q.answer(PASSED);
  assert.equal(q.says(), `Checking: ${BLOCKED.reason}`);
  await q.answer(bad("base_url"));
  assert.equal(q.read(), "Change web address");
  assert.deepEqual(q.told, ["failed"]);
  q.close();
});

test("the hub's recovery clears a failed check, one still out too", async () => {
  const p = await open(BLOCKED);
  await p.answer(bad("base_url"));
  await p.hub(GOOD);
  assert.equal(p.read(), "Connected");

  await p.hub({ ...BLOCKED, since: 5 });
  await p.hub({ ...GOOD, since: 6 });
  await p.answer(bad("base_url"));
  assert.equal(p.read(), "Connected", "an answer about a fault that is gone");
  assert.equal(p.waiting(), 0);
  p.close();
});

test("a fault that arrives while a check is out is asked about after it", async () => {
  const p = await open(BLOCKED);
  await p.hub(NUMBER);
  assert.equal(p.waiting(), 1);
  await p.answer(bad("base_url"));
  assert.equal(p.read(), "Try again, checking", "the first answer was about another fault");
  assert.equal(p.waiting(), 1);
  await p.answer(bad("from_number"));
  assert.equal(p.read(), "Change from number");
  p.close();
});

// This test and the three after it: itm_01MB2BEYKMZDNSA22JHHR22ZKN.
test("a fault whose words count is one fault as they move, and is asked about once", async () => {
  const waits = (s) => ({ state: "degraded", since: 7, reason: `Linq is rate limiting this account; reads resume in ${s} s`, checked_at: 1000 - s });
  const p = await open(waits(42));
  await p.answer(bad("base_url"));
  await p.hub(waits(7));
  assert.equal(p.waiting(), 0);
  assert.equal(p.read(), "Change web address", "the field it named stays");
  p.close();

  const of = (reason) => C.faultOf(LINE, { ...BLOCKED, reason });
  for (const [a, b] of [
    ["Reading new messages from Linq failed 9 times in a row.", "Reading new messages from Linq failed 17 times in a row."],
    ["Telegram's limit: try again in 90 seconds", "Telegram's limit: try again in 1.5 seconds"],
    ["no answer in 30s", "no answer in 5s"],
  ]) assert.equal(of(a), of(b), a);
  // A number that says which it is, is kept.
  for (const [a, b] of [
    ["+15550100 is not a line of this account.", "+15550199 is not a line of this account."],
    ["Pill blocks 127.0.0.1 for this plugin.", "Pill blocks 10.0.0.1 for this plugin."],
    ["Photon has no project 12 for this secret", "Photon has no project 13 for this secret"],
    ["the plugin stopped (exit 1)", "the plugin stopped (exit 2)"],
  ]) assert.notEqual(of(a), of(b), a);
});

test("the same fault found again after Try again passed is a fault again, asked about", async () => {
  // As a hub that says when it found it (`fault_at`) sends it: the fault kept, its state, since and reason with it.
  const found = (at) => ({ ...BLOCKED, checked_at: at, fault_at: at });
  const p = await open(found(10));
  await p.answer(bad("base_url"));
  await p.hub(found(20));
  assert.equal(p.waiting(), 0, "with no pass over it, finding it again is no news");
  assert.equal(p.read(), "Change web address");

  await p.press();
  await p.answer(PASSED);
  assert.equal(p.says(), "Connected");
  // The hub's first good check keeps the fault until a second, and says it was not found.
  await p.hub({ ...BLOCKED, checked_at: 30 });
  assert.equal(p.says(), "Connected");
  assert.equal(p.waiting(), 0);

  await p.hub(found(40));
  assert.equal(p.says(), `Checking: ${BLOCKED.reason}`);
  assert.equal(p.waiting(), 1);
  await p.answer(bad("base_url"));
  assert.equal(p.read(), "Change web address");
  assert.deepEqual(p.told, []);
  p.close();

  // One a check cannot see: its own pass does not bring Connected back.
  const q = await open({ ...LIMITED, fault_at: 4 });
  await q.answer(PASSED);
  await q.press();
  await q.answer(PASSED);
  assert.equal(q.says(), "Connected");
  await q.hub({ ...LIMITED, checked_at: 9, fault_at: 9 });
  await q.answer(PASSED);
  assert.equal(q.says(), `Needs attention: ${LIMITED.reason}`);
  assert.equal(q.waiting(), 0);
  q.close();

  // A hub from before `fault_at` does not say which it was: the pass stands, as it did.
  const r = await open(BLOCKED);
  await r.answer(bad("base_url"));
  await r.press();
  await r.answer(PASSED);
  await r.hub({ ...BLOCKED, checked_at: 9 });
  assert.equal(r.says(), "Connected");
  assert.equal(r.waiting(), 0);
  r.close();
});

// This test and the two after it: itm_01MB5S98XTHYAE1WHGJPZA31TF.
test("a fault's count reads as it was last said, by the check or the hub, and the field the check named stays", async () => {
  const words = (s) => `Linq is rate limiting this account; reads resume in ${s} s`;
  const waits = (s, at) => ({ state: "degraded", since: 7, reason: words(s), checked_at: at, fault_at: at });
  const p = await open(waits(42, 1));
  await p.answer({ ...bad("base_url"), reason: words(40) });
  assert.equal(p.says(), `Needs attention: ${words(40)}`, "the check's own, said after the hub's");
  for (const [s, at] of [[30, 2], [7, 3]]) {
    await p.hub(waits(s, at));
    assert.equal(p.says(), `Needs attention: ${words(s)}`, "the hub's, once they move");
    assert.equal(p.read(), "Change web address");
    assert.equal(p.waiting(), 0, "with nothing asked");
  }

  await p.press();
  await p.answer({ ...bad("base_url"), reason: words(5) });
  assert.equal(p.says(), `Needs attention: ${words(5)}`, "Try again reads what it just heard");
  await p.hub({ ...waits(7, 3), checked_at: 4, fault_at: undefined });
  assert.equal(p.says(), `Needs attention: ${words(5)}`, "a first good check, which keeps the hub's old words, says nothing new");
  p.close();

  // Words that say more than the hub's are the check's, however the hub's move.
  const q = await open(waits(42, 1));
  await q.answer({ ...bad("base_url"), reason: "That address is not Linq's." });
  await q.hub(waits(7, 2));
  assert.equal(q.says(), "Needs attention: That address is not Linq's.");
  q.close();
});

test("a pass is asked for again when the hub found the fault again since it was asked, and the second counts", async () => {
  const found = (at) => ({ ...BLOCKED, checked_at: at, fault_at: at });
  const p = await open(found(10));
  await p.answer(bad("base_url"));
  await p.press();
  await p.hub(found(20));
  await p.answer(PASSED);
  assert.equal(p.waiting(), 1, "it may have looked before the hub did");
  assert.equal(p.says(), `Checking: ${BLOCKED.reason}`, "never Connected over a fault found since");
  await p.answer(PASSED);
  assert.equal(p.says(), "Connected", "asked after the hub found it, for the member");
  assert.equal(p.waiting(), 0);
  assert.deepEqual(p.told, []);
  p.close();

  // The second does not pass: that is the answer, and is told, as the member asked.
  const q = await open(found(10));
  await q.answer(bad("base_url"));
  await q.press();
  await q.hub(found(20));
  await q.answer(PASSED);
  await q.answer(bad("base_url"));
  assert.equal(q.read(), "Change web address");
  assert.deepEqual(q.told, ["failed"]);
  q.close();

  // One that failed needs no second: it agrees with the hub.
  const r = await open(found(10));
  await r.answer(bad("base_url"));
  await r.press();
  await r.hub(found(20));
  await r.answer(bad("base_url"));
  assert.equal(r.waiting(), 0);
  assert.equal(r.read(), "Change web address");
  r.close();

  // Nor one nobody asked for, whose pass clears nothing; nor one the hub's good check came in on.
  const s = await open(found(10));
  await s.hub(found(20));
  await s.answer(PASSED);
  assert.equal(s.waiting(), 0);
  assert.equal(s.says(), `Needs attention: ${BLOCKED.reason}`);
  await s.press();
  await s.hub({ ...BLOCKED, checked_at: 30 });
  await s.answer(PASSED);
  assert.equal(s.waiting(), 0);
  assert.equal(s.says(), "Connected");
  s.close();
});

test("a fault found again through both checks stands: a plugin that says it every few seconds never holds the page at Checking", async () => {
  const found = (at) => ({ ...BLOCKED, checked_at: at, fault_at: at });
  const p = await open(found(10));
  await p.answer(bad("base_url"));
  await p.press();
  await p.hub(found(20));
  await p.answer(PASSED);
  await p.hub(found(30));
  await p.answer(PASSED);
  assert.equal(p.waiting(), 0, "asked again once");
  assert.equal(p.says(), `Needs attention: ${BLOCKED.reason}`);
  assert.equal(p.read(), "Try again", "not the field of an answer from before both passes");
  assert.deepEqual(p.told, []);

  // The member's next is its own: a pass with nothing found since counts.
  await p.press();
  await p.answer(PASSED);
  assert.equal(p.says(), "Connected");
  p.close();
});

test("a second check that fails once the hub is well again is dropped", async () => {
  const p = await open(BLOCKED);
  await p.press(); // A save, while the page's own check is out.
  await p.hub(GOOD);
  await p.answer(bad("base_url"));
  assert.equal(p.waiting(), 1, "asked again for the save, with no fault left");
  await p.answer(bad("base_url"));
  assert.equal(p.says(), "Connected");
  assert.deepEqual(p.told, []);
  p.close();
});

test("a check the member asked for is over once it answers: the page's own after it are quiet, and clear nothing", async () => {
  const p = await open(BLOCKED);
  await p.answer(bad("base_url"));
  await p.press();
  await p.answer(bad("base_url"));
  assert.deepEqual(p.told, ["failed"]);
  await p.hub(NUMBER);
  await p.answer(bad("from_number"));
  assert.deepEqual(p.told, ["failed"], "nobody asked for that one");
  p.close();

  const q = await open(LIMITED);
  await q.answer(PASSED);
  await q.press();
  await q.answer(PASSED);
  assert.equal(q.says(), "Connected");
  await q.hub(GOOD);
  await q.hub(LIMITED);
  await q.answer(PASSED);
  assert.equal(q.says(), `Needs attention: ${LIMITED.reason}`, "the same fault back, which the member has not asked about since");
  q.close();
});

test("a channel that is off, half made or set to a place has no fault to ask about; switched on, it has", async () => {
  const OFF = { ...LINE, line: { paused: true } };
  for (const c of [OFF, { ...LINE, setting_up: true }, { ...LINE, place: "plc_1" }]) assert.equal(C.faultOf(c, BLOCKED), "", JSON.stringify(c));
  assert.equal(C.faultOf(LINE, null), "");
  const p = await open(BLOCKED, OFF);
  assert.equal(p.waiting(), 0);
  await p.hub(null, LINE);
  assert.equal(p.waiting(), 1);
  p.close();
});

test("the channel page reads its check from there", () => {
  const lines = readFileSync(resolve(SRC, "assistant/Lines.tsx"), "utf8");
  const page = lines.slice(lines.indexOf("\nfunction ChannelPage("), lines.indexOf("\nfunction PluginPage("));
  assert.match(page, /const \{ checked, checking, check \} = liveCheck<PageCheck>\(\{\s*fault: createMemo\(\(\) => faultOf\(props\.c, health\(\)\)\),\s*foundAt: createMemo\(\(\) => faultFoundAt\(props\.c, health\(\)\)\),/);
  assert.match(page, /else void check\(false\);/, "Try again asks");
  assert.match(page, /const heard = str\(health\(\)\?\.reason\);\s*const now = savedHere/);
  assert.match(page, /: faultWords\(checked\(\), health\(\)\)\);/);
  // The hub's yes to a save may come before the row it changed: until then the check is sent what was saved.
  assert.match(page, /const now = savedHere && savedHere\.over === props\.c\.rev \? savedHere\.settings : settings\(\);\s*const out = await act\("channel\.check", resumeCheck\(\{[^}]*\}, now\)\.args\);/);
  assert.match(page, /savedHere = \{ over, settings: now \};\s*afterSave\(\);/);
});
