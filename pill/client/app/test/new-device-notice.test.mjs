// Which notices are about a new device (`asks/newDevice.ts`), and a refused dismissal saying why.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => readFileSync(resolve(SRC, rel), "utf8");

test("only the hub's own notice names a new device", async () => {
  const { newDeviceOf } = await load("asks/newDevice");
  const key = "new-device:dev_01JD0000000000000000000001";
  assert.equal(newDeviceOf({ from: { kind: "hub" }, key }), "dev_01JD0000000000000000000001");
  assert.equal(newDeviceOf({ from: { kind: "thread", thread: "thr_1" }, key }), null);
  assert.equal(newDeviceOf({ from: { kind: "hub" }, key: "vault-password:on:1:1" }), null);
  assert.equal(newDeviceOf({ from: { kind: "hub" } }), null);
  assert.equal(newDeviceOf(null), null);
});

test("a device with no name to be seen is asked about as its notice calls it", async () => {
  const { seenName } = await load("asks/newDevice");
  assert.equal(seenName(" Sam's phone "), "Sam's phone");
  assert.equal(seenName("手机"), "手机");
  for (const none of ["", "  ", "\u200b\u200d", "\u202e", "\u3164", "\ufe0f"]) assert.equal(seenName(none), "", JSON.stringify(none));
  const out = read("asks/SignOutNewDevice.tsx");
  assert.match(out, /const called = \(\) => seenName\(str\(device\(\)\?\.name\)\) \|\| t\("inbox\.notice\.unnamedDevice"\);/);
  assert.match(out, /title=\{t\("inbox\.notice\.signOutName", \{ name: called\(\) \}\)\}/);
});

test("a new device's notice is dismissed on a device paired before it, while one is signed in", async () => {
  const { cannotDismissNewDevice } = await load("asks/newDevice");
  const device = (id, created_rev, revoked = false) => ({ id, created_rev, revoked });
  const [laptop, phone, tablet] = [device("dev_a", 10), device("dev_b", 20), device("dev_c", 30)];
  const all = [tablet, laptop, phone];
  const about = (id) => ({ from: { kind: "hub" }, key: `new-device:${id}` });
  assert.equal(cannotDismissNewDevice(about("dev_b"), "dev_a", all), false, "the one there before");
  assert.equal(cannotDismissNewDevice(about("dev_b"), "dev_b", all), true, "itself");
  assert.equal(cannotDismissNewDevice(about("dev_b"), "dev_c", all), true, "one paired since");
  assert.equal(cannotDismissNewDevice(about("dev_c"), "dev_b", all), false);
  const out = [device("dev_a", 10, true), phone, tablet];
  assert.equal(cannotDismissNewDevice(about("dev_b"), "dev_b", out), false, "none left from before it");
  assert.equal(cannotDismissNewDevice(about("dev_b"), "dev_c", out), false);
  assert.equal(cannotDismissNewDevice(about("dev_c"), "dev_c", out), true, "the phone was there before it");
  assert.equal(cannotDismissNewDevice(about("dev_b"), "dev_c", [laptop, device("dev_b", 20, true), tablet]), false, "signed out already");
  // Any other notice, and what is not known here yet: the hub says.
  assert.equal(cannotDismissNewDevice({ from: { kind: "hub" }, key: "vault-password:on:1:1" }, "dev_b", all), false);
  assert.equal(cannotDismissNewDevice(null, "dev_b", all), false);
  assert.equal(cannotDismissNewDevice(about("dev_b"), "", all), false);
  assert.equal(cannotDismissNewDevice(about("dev_b"), "dev_b", []), false);
});

test("until the devices are in, a list holds a new device's notice back from Dismiss and Clear all", () => {
  assert.match(read("asks/SignOutNewDevice.tsx"), /newDeviceOf\(notice\) !== null && \(known\(\) \? cannotDismissNewDevice\(notice, selfDevice\(\), devices\(\)\) : unknown\)/);
  for (const list of ["asks/NeedsYou.tsx", "asks/MobileInbox.tsx"]) assert.deepEqual([...new Set(read(list).match(/useNotDismissable\([^)]*\)(?=;)/g))], ["useNotDismissable(true)"], list);
});

test("both of a notice's screens offer the sign-out, and only while it is active", () => {
  assert.match(read("asks/NoticeDetailSheet.tsx"), /<Show when=\{!past\(\)\}>\s*<SignOutNewDevice /);
  assert.match(read("asks/NoticeView.tsx"), /<SignOutNewDevice /);
});

test("a dismissal the hub refuses is not blamed on the connection", () => {
  const dismiss = read("asks/noticeDismiss.ts");
  assert.match(dismiss, /res\.rejected\?\.why === "not_allowed"\) refused = true;/);
  assert.match(dismiss, /if \(refused\) toast\(\{ text: NOTICE_FOR_EARLIER_DEVICE\(\),/);
});
