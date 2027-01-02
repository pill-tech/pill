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
  for (const none of ["", "  ", "\u200b\u200d", "\u200d", "\u200c", "\u2800", " \u2800\u200d ", "\u202e", "\u3164", "\ufe0f", "\n\t\u0007"]) assert.equal(seenName(none), "", JSON.stringify(none));
  const out = read("asks/SignOutNewDevice.tsx");
  assert.match(out, /const called = \(\) => seenName\(str\(device\(\)\?\.name\)\) \|\| t\("inbox\.notice\.unnamedDevice"\);/);
  assert.match(out, /title=\{t\("inbox\.notice\.signOutName", \{ name: called\(\) \}\)\}/);
  assert.match(out, /const name = called\(\);[\s\S]*toast\(t\("inbox\.notice\.signedOut", \{ name \}\)\);/);
});

test("a name spelled with a joiner is shown as the hub's notice has it", async () => {
  const { seenName } = await load("asks/newDevice");
  assert.equal(seenName("👩\u200d💻 laptop"), "👩\u200d💻 laptop", "one emoji, not two");
  assert.equal(seenName("\u0645\u06cc\u200c\u062e\u0648\u0627\u0647\u0645"), "\u0645\u06cc\u200c\u062e\u0648\u0627\u0647\u0645", "Persian keeps its own");
  assert.equal(seenName("a\u200bb\u200e\u200fc"), "abc", "the rest of that block goes");
});

test("all a device says of itself is drawn safe: its name, its system and what it runs in", async () => {
  const { seenDevice } = await load("asks/newDevice");
  const row = { id: "dev_a", member: "mem_sam", created_rev: 4, name: "Mac\u202efoo", os: `macOS\n26 ${"x".repeat(200)}`, client: "\u2066Safari\u2069\u200b" };
  const seen = seenDevice(row);
  assert.deepEqual([seen.name, seen.os, seen.client], ["Macfoo", `macOS 26 ${"x".repeat(71)}`, "Safari"]);
  assert.deepEqual([seen.id, seen.member, seen.created_rev], ["dev_a", "mem_sam", 4], "the rest is the row's");
  assert.equal(row.client, "\u2066Safari\u2069\u200b", "and the row itself is left as it is");
  const none = seenDevice({ id: "dev_b", name: "\u2060", os: undefined, client: 7 });
  assert.deepEqual([none.name, none.os, none.client], ["", "", ""], "nothing said is nothing");
  // Every place its words are drawn reads that one row, or the name through `seenName`.
  const card = read("asks/NewDeviceCard.tsx");
  assert.match(card, /return d && str\(d\.id\) === id\(\) \? seenDevice\(d\) : null;/);
  assert.match(card, /seenName\(str\(member\(\)\?\.name\)\)/, "its member's name too, as the hub's notice has it");
  assert.match(read("asks/SignOutNewDevice.tsx"), /const d = device\(\) \? seenDevice\(device\(\)!\) : null;/);
  for (const screen of ["NoticeView", "NoticeDetailSheet", "NeedsYou", "MobileInbox"]) assert.match(read(`asks/${screen}.tsx`), /useNewDevice\(n(?:otice)?\)/, screen);
});

test("how a new device stands: signed out before all, then this screen, then the line it has", async () => {
  const { newDeviceState: state } = await load("asks/newDevice");
  const on = device("dev_a", 1, { connected: true });
  assert.equal(state(on, "dev_z", true), "active");
  assert.equal(state(on, "dev_z", false), "signed-in", "a hub that does not say who is on the line");
  assert.equal(state(device("dev_a", 1), "dev_z", true), "signed-in");
  assert.equal(state(on, "dev_a", true), "here");
  assert.equal(state(device("dev_a", 1, { revoked: true, connected: true }), "dev_a", true), "signed-out");
});

test("a device renamed since it signed in is still told of by the name it came in by", async () => {
  const { UNNAMED, cameInAs, lessAdvice, seenDevice } = await load("asks/newDevice");
  const { noticePreviewParts } = await load("asks/mobileInbox");
  const plain = (words) => noticePreviewParts(`A new device signed in\n\n${words}`).preview;
  const known = " If you don't know it, sign it out.";
  const phone = { os: "Android 17", client: "Chrome" };
  const said = plain(`Unknown phone (Android 17, Chrome) is signed in as Sam.${known}`);
  const now = (words, device) => cameInAs(words, seenDevice(device));
  assert.equal(now(said, { ...phone, name: "Unknown phone" }), "", "not renamed");
  assert.equal(now(said, { ...phone, name: "Sam's MacBook" }), "Unknown phone");
  assert.equal(now(said, { ...phone, name: "Unknown" }), "Unknown phone", "the start of its name is another name");
  // As the hub writes them: less its markdown, quotes and brackets of one kind each.
  assert.equal(now(plain(`Sam\\_phone (Android 17, Chrome) is signed in as Sam.${known}`), { ...phone, name: "Sam_phone" }), "");
  assert.equal(now(plain(`Sam's Mac (macOS 26, Safari) is signed in as Sam.${known}`), { name: "Sam\u2019s Mac", os: "macOS 26", client: "Safari" }), "");
  assert.equal(now(plain(`'Den' (TV) (Android 17, Chrome (beta)) is signed in as Sam.${known}`), { name: "\u201cDen\u201d [TV]", os: "Android 17", client: "Chrome [beta]" }), "");
  assert.equal(now(plain(`Sam's Mac (macOS 26, Safari) is signed in as Sam.${known}`), { name: "Sam\u2019s", os: "macOS 26", client: "Safari" }), "Sam's Mac");
  // One that says nothing of itself, one with only private-use characters, one with no member, and one signed out since.
  assert.equal(now(`${UNNAMED} is signed in as Sam.${known}`, { name: "\u200b" }), "");
  assert.equal(now(`${UNNAMED} is signed in as Sam.${known}`, { name: "Mac" }), UNNAMED);
  assert.equal(now(`\uf8ff is signed in as Sam.${known}`, { name: "\uf8ff" }), "");
  assert.equal(now(`\uf8ff is signed in as Sam.${known}`, { name: "Mac" }), UNNAMED);
  assert.equal(now(`Mac is signed in.${known}`, { name: "Mac" }), "");
  assert.equal(now("Unknown phone (Android 17, Chrome) signed in as Sam. It has since been signed out.", { ...phone, name: "Unknown phone" }), "");
  assert.equal(now("Mac signed in as Sam. It has since been signed out.", { name: "Mini" }), "Mac");
  // A name that puts on the hub's own words is read whole, never cut where it says so.
  const trick = "Sam's Mac (Android 17, Chrome) is signed in as Sam. Phone";
  assert.equal(now(`${trick} (Android 17, Chrome) is signed in as Sam.${known}`, { ...phone, name: "Sam's Mac" }), trick);
  // Words it cannot read are shown themselves, less advice there is no more use for.
  assert.equal(now(said, { ...phone, os: "Android 18", name: "Unknown phone" }), null);
  assert.equal(now("", { name: "Mac" }), null);
  assert.equal(lessAdvice(said), "Unknown phone (Android 17, Chrome) is signed in as Sam.");
  const card = read("asks/NewDeviceCard.tsx");
  assert.match(card, /cameInAs\(said, d\) !== null\) return "";\s*return d\.revoked === true \? lessAdvice\(said\) : said;/);
  assert.match(card, /const advice = \(\) => unread\(\) \|\|/, "said under its card, whichever screen this is");
});

test("while the device is not here, the notice's own words stand in its card's place", () => {
  for (const [screen, words] of [["NoticeView", "parts\\(\\)\\.body"], ["NoticeDetailSheet", "body\\(\\)"]]) {
    const src = read(`asks/${screen}.tsx`);
    assert.match(src, new RegExp(`when=\\{newDevice\\(\\)\\}\\s*fallback=\\{\\s*<Show when=\\{${words}\\}>[\\s\\S]*?</Show>\\s*\\}\\s*>\\s*\\{\\(d\\) => <NewDeviceCard `), screen);
  }
  for (const list of ["NeedsYou", "MobileInbox"]) {
    const src = read(`asks/${list}.tsx`);
    assert.match(src, /return d \? newDeviceLine\(d\) : noticeAttachLine\(/, list);
    assert.match(src, /<Show when=\{!device\(\) && parts\(\)\.preview\}>/, list);
    // A file's arrow says it opens on its own: a device's line opens what its row does.
    assert.match(src, /<Show when=\{!device\(\)\}>\s*<Ic i="i-chev" class="ic s (akno|mbi)-att-c" \/>\s*<\/Show>/, list);
  }
});

test("a name never turns the question's words round, breaks its line or fills the screen", async () => {
  const { seenName } = await load("asks/newDevice");
  assert.equal(seenName("Mac\u202efoo"), "Macfoo");
  assert.equal(seenName("\u2066Mac\u2069 \u061cmini\u200e\ufeff"), "Mac mini");
  assert.equal(seenName("Mac\n\u2800\u2800\tmini\u0085"), "Mac mini", "blank runs are one space");
  assert.equal(seenName("x".repeat(400)), "x".repeat(80));
  assert.equal(seenName("📱".repeat(90)), "📱".repeat(80), "cut between characters, never inside one");
  assert.equal(seenName(`${"x".repeat(79)} y`), "x".repeat(79), "no space left at the cut");
});

const device = (id, created_rev, more = {}) => ({ id, created_rev, revoked: false, member: "mem_sam", ...more });
const about = (id) => ({ from: { kind: "hub" }, key: `new-device:${id}` });

test("a new device's notice is dismissed on a device paired before it, while one is signed in", async () => {
  const { newDeviceDismissBlock: block } = await load("asks/newDevice");
  const [laptop, phone, tablet] = [device("dev_a", 10), device("dev_b", 20), device("dev_c", 30)];
  const all = [tablet, laptop, phone];
  assert.equal(block(about("dev_b"), "dev_a", all, "mem_sam"), null, "the one there before");
  assert.equal(block(about("dev_b"), "dev_b", all, "mem_sam"), "earlier-device", "itself");
  assert.equal(block(about("dev_b"), "dev_c", all, "mem_sam"), "earlier-device", "one paired since");
  assert.equal(block(about("dev_c"), "dev_b", all, "mem_sam"), null);
  const out = [device("dev_a", 10, { revoked: true }), phone, tablet];
  assert.equal(block(about("dev_b"), "dev_b", out, "mem_sam"), null, "none left from before it");
  assert.equal(block(about("dev_b"), "dev_c", out, "mem_sam"), null);
  assert.equal(block(about("dev_c"), "dev_c", out, "mem_sam"), "earlier-device", "the phone was there before it");
  // Any other notice, and what is not known here yet: the hub says.
  assert.equal(block({ from: { kind: "hub" }, key: "vault-password:on:1:1" }, "dev_b", all, "mem_sam"), null);
  assert.equal(block(null, "dev_b", all, "mem_sam"), null);
  assert.equal(block(about("dev_b"), "", all, "mem_sam"), null);
  assert.equal(block(about("dev_b"), "dev_b", [], "mem_sam"), null);
});

test("signed out since, its notice is still an earlier device's to dismiss, while one is signed in", async () => {
  const { newDeviceDismissBlock: block } = await load("asks/newDevice");
  const gone = device("dev_b", 20, { revoked: true });
  const all = [device("dev_a", 10), gone, device("dev_c", 30)];
  assert.equal(block(about("dev_b"), "dev_a", all, "mem_sam"), null);
  assert.equal(block(about("dev_b"), "dev_c", all, "mem_sam"), "earlier-device", "it may have let this one in");
  assert.equal(block(about("dev_b"), "dev_c", [device("dev_a", 10, { revoked: true }), gone, device("dev_c", 30)], "mem_sam"), null, "never stuck");
});

test("another member's device neither dismisses a new device's notice nor holds it", async () => {
  const { newDeviceDismissBlock: block } = await load("asks/newDevice");
  const reviewers = device("dev_r", 5, { member: "mem_reviewer" });
  const [first, second] = [device("dev_a", 10), device("dev_b", 20)];
  const all = [reviewers, first, second];
  assert.equal(block(about("dev_b"), "dev_r", all, "mem_reviewer"), "other-member", "though paired earlier");
  assert.equal(block(about("dev_a"), "dev_a", all, "mem_sam"), null, "a reviewer's earlier one never holds it");
  assert.equal(block(about("dev_b"), "dev_a", all, "mem_sam"), null);
  assert.equal(block(about("dev_b"), "dev_b", all, "mem_sam"), "earlier-device");
  // From before devices were a member's: whoever is signed in on it says whose it is.
  const old = device("dev_o", 1, { member: null });
  assert.equal(block(about("dev_b"), "dev_o", [...all, old], "mem_sam"), null);
  assert.equal(block(about("dev_b"), "dev_o", [...all, old], "mem_reviewer"), "other-member");
  assert.equal(block(about("dev_a"), "dev_a", [first, old], "mem_sam"), "earlier-device", "it may be this member's");
});

const replaced = (id, created_rev, more = {}) => ({ from: { kind: "hub" }, key: `device-key:${id}:k1:1800000000000:00ff`, created_rev, ...more });

test("the notice of a replaced key names its device, and is no new device's", async () => {
  const { heldNoticeDevice, isKeyReplaced, newDeviceOf } = await load("asks/newDevice");
  assert.equal(heldNoticeDevice(replaced("dev_b", 50)), "dev_b");
  assert.equal(newDeviceOf(replaced("dev_b", 50)), null, "so it draws no card, and offers no sign-out");
  assert.equal(heldNoticeDevice(about("dev_b")), "dev_b");
  assert.deepEqual([replaced("dev_b", 50), about("dev_b"), null].map(isKeyReplaced), [true, false, false]);
  for (const none of [null, replaced("dev_b", 50, { from: { kind: "thread", thread: "thr_1" } }), { from: { kind: "hub" }, key: "device-key:" }, { from: { kind: "hub" }, key: "vault-password:on:1:1" }]) assert.equal(heldNoticeDevice(none), null);
});

test("the notice of a replaced key is dismissed on another device paired by then, while one is signed in", async () => {
  const { newDeviceDismissBlock: block } = await load("asks/newDevice");
  const [laptop, phone, tablet] = [device("dev_a", 10), device("dev_b", 20), device("dev_c", 60)];
  const all = [tablet, laptop, phone];
  assert.equal(block(replaced("dev_b", 50), "dev_a", all, "mem_sam"), null);
  assert.equal(block(replaced("dev_a", 50), "dev_b", all, "mem_sam"), null, "a later one too, paired before the notice");
  assert.equal(block(replaced("dev_a", 50), "dev_a", all, "mem_sam"), "another-device", "itself, though the oldest");
  assert.equal(block(replaced("dev_b", 50), "dev_c", all, "mem_sam"), "another-device", "one paired since");
  assert.equal(block(replaced("dev_b", 60), "dev_c", all, "mem_sam"), null, "one there by then");
  const out = [device("dev_a", 10, { revoked: true }), phone, tablet];
  for (const by of ["dev_b", "dev_c"]) assert.equal(block(replaced("dev_b", 50), by, out, "mem_sam"), null, "never stuck");
  const gone = [laptop, device("dev_b", 20, { revoked: true }), tablet];
  assert.equal(block(replaced("dev_b", 50), "dev_c", gone, "mem_sam"), "another-device", "signed out since");
  assert.equal(block(replaced("dev_b", 50), "dev_r", [...all, device("dev_r", 5, { member: "mem_reviewer" })], "mem_reviewer"), "other-member");
  // What is not known here yet: the hub says.
  assert.equal(block(replaced("dev_b", undefined), "dev_b", all, "mem_sam"), null);
  assert.equal(block(replaced("dev_x", 50), "dev_b", all, "mem_sam"), null);
});

test("a device let in by the one whose key was replaced dismisses its notice only with no other to", async () => {
  const { newDeviceDismissBlock: block } = await load("asks/newDevice");
  const [laptop, phone] = [device("dev_a", 10), device("dev_b", 20)];
  const second = device("dev_c", 30, { paired_by: "dev_b", revoked: true });
  const third = device("dev_d", 40, { paired_by: "dev_c" });
  assert.equal(block(replaced("dev_b", 50), "dev_d", [laptop, phone, second, third], "mem_sam"), "another-device", "through one signed out since");
  assert.equal(block(replaced("dev_b", 50), "dev_a", [laptop, phone, second, third], "mem_sam"), null);
  assert.equal(block(replaced("dev_a", 50), "dev_d", [laptop, phone, second, third], "mem_sam"), null, "another's");
  const alone = [phone, second, third];
  assert.equal(block(replaced("dev_b", 50), "dev_d", alone, "mem_sam"), null);
  assert.equal(block(replaced("dev_b", 50), "dev_b", alone, "mem_sam"), "another-device", "and never it itself");
  // A new device's notice is as it was: the one that let it in was there before it.
  assert.equal(block(about("dev_d"), "dev_b", [laptop, phone, second, third], "mem_sam"), null);
  const loop = [device("dev_a", 10), device("dev_b", 20, { paired_by: "dev_c" }), device("dev_c", 30, { paired_by: "dev_b" })];
  assert.equal(block(replaced("dev_a", 50), "dev_b", loop, "mem_sam"), null, "a record that goes round still ends");
});

test("why there is no Dismiss is said as it is, in every language", async () => {
  assert.match(read("asks/SignOutNewDevice.tsx"), /if \(block === "other-member"\) return t\("inbox\.notice\.otherMember"\);\s*return block === "another-device" \? t\("inbox\.notice\.anotherDevice"\) : t\("inbox\.notice\.earlierDevice"\);/);
  assert.match(read("asks/NewDeviceCard.tsx"), /<Show when=\{props\.block\}>[\s\S]*?<p class=\{\["ndv-note ndv-kept", \{ "ndv-bare": isKeyReplaced\(props\.notice\) \}\]\}>[\s\S]*?\{dismissBlockWords\(why\(\)\)\}/);
  for (const screen of ["NoticeView", "NoticeDetailSheet"]) assert.match(read(`asks/${screen}.tsx`), /<NewDeviceNote notice=\{\w\(\)\} device=\{newDevice\(\)\} block=\{kept\(\)\} past=\{past\(\)\} \/>/, screen);
  for (const lang of ["en", "zh-CN", "zh-TW"]) {
    const said = (key) => read(`i18n/catalogs/${lang}/inbox.ts`).match(new RegExp(`"notice\\.${key}": "([^"]+)"`))?.[1];
    const words = ["otherMember", "earlierDevice", "anotherDevice"].map(said);
    assert.ok(words.every(Boolean) && new Set(words).size === 3, lang);
  }
});

test("only a replaced key's notice, which never has a card, puts the lock at the edge on every screen", () => {
  const css = read("asks/new-device.css");
  assert.match(css, /\.ndv-note\.ndv-note\.ndv-bare,\s*html\[data-u-at="phone"\] \.ndv-note\.ndv-note \{\s*grid-template-columns: var\(--u-ic-s\) minmax\(0, 1fr\);\s*column-gap: 8px;\s*\}/);
  // Never by the words beside it: a new device's notice shows those too until its card is drawn, and the lock would move.
  assert.doesNotMatch(css, /-words\)? ~ \.ndv-note[^{]*\{[^}]*grid-template-columns/);
});

test("the sign-out is offered for a member's own device, and for one that names no member", async () => {
  const { sameMember } = await load("asks/newDevice");
  assert.equal(sameMember("mem_sam", "mem_sam"), true);
  assert.equal(sameMember(null, "mem_sam"), true);
  assert.equal(sameMember("mem_reviewer", "mem_sam"), false);
  assert.match(read("asks/SignOutNewDevice.tsx"), /d\.revoked !== true && str\(d\.id\) !== selfDevice\(\) && sameMember\(d\.member, status\(\)\?\.member\)/);
});

test("until the devices are in, a list holds a new device's notice back from Dismiss and Clear all", () => {
  assert.match(read("asks/SignOutNewDevice.tsx"), /heldNoticeDevice\(notice\) !== null && \(!known\(\) \|\| block\(notice\) !== null\)/);
  for (const list of ["asks/NeedsYou.tsx", "asks/MobileInbox.tsx"]) assert.match(read(list), /const notDismissable = useNotDismissable\(\);/, list);
});

test("both of a notice's screens offer the sign-out, and only while it is active", () => {
  assert.match(read("asks/NoticeDetailSheet.tsx"), /<Show when=\{!past\(\)\}>\s*<SignOutNewDevice /);
  assert.match(read("asks/NoticeView.tsx"), /<SignOutNewDevice /);
});

test("a dismissal the hub refuses is not blamed on the connection", () => {
  const dismiss = read("asks/noticeDismiss.ts");
  assert.match(dismiss, /res\.rejected\?\.why === "not_allowed"\) refused = words\.get\(id\);/);
  assert.match(dismiss, /if \(!sameMember\(of, status\(\)\?\.member\)\) return t\("inbox\.notice\.otherMember"\);/);
  assert.match(dismiss, /return isKeyReplaced\(notice\) \? t\("inbox\.notice\.anotherDevice"\) : t\("inbox\.notice\.earlierDevice"\);/);
  // Worded as it is dismissed, before the copy of it kept from the record is forgotten: sent, it is drawn gone, and its
  // row is not back yet as the refusal comes.
  assert.match(dismiss, /refusals\.set\(id, NOTICE_REFUSED\(the\(\)\.row\("notice", id\) \?\? keptNotice\(id, false\)\)\);[^;]*forgetNotice\(id\);/);
  assert.match(dismiss, /if \(refused\) toast\(\{ text: refused,/);
});
