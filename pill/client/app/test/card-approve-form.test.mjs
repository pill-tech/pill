// The words of a card's share on its one-use form (PC-2 N3d, `secret-form/cardShareWords.ts`), the line it answers on
// (`@pill/sync/secretIntake`), and guards on the form's source: its password is in no signal, store or log, and no answer
// is drawn that the hub did not offer. The form itself is held in Chrome over a real hub (card-approve-live.test.mjs).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const code = (p) => readFileSync(resolve(SRC, p), "utf8").replace(/^\s*\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");
const W = await load("secret-form/cardShareWords");

const card = (more = {}) => ({ title: "Payroll", kind: "stat", expires_in_days: 7, expires_label: "In 7 days", password: null, replaces_yours: false, preview_hidden: false, already_public: false, options: [], ...more });
const rows = (more, typed = false) => Object.fromEntries(W.shareRows(card(more), typed));

test("a card's password is held to the card's own rule, in characters: never the Vault's", () => {
  assert.equal(W.passwordTrouble(""), "", "none is fine");
  assert.equal(W.passwordTrouble("12345"), "At least 6 characters");
  assert.equal(W.passwordTrouble("123456"), "", "shorter than any Vault password");
  assert.equal(W.passwordTrouble("       "), "Not only spaces");
  assert.equal(W.passwordTrouble("🔑".repeat(256)), "", "characters, not bytes or halves of them");
  assert.equal(W.passwordTrouble("x".repeat(257)), "At most 256 characters");
});

test("the link's terms are rows, as they stand with what is typed", () => {
  assert.deepEqual(rows(), { Type: "Stat", "Opens for": "Anyone with the link", Encryption: "Not end-to-end", Expires: "In 7 days", Password: "None", "Link preview": "Shown" });
  assert.deepEqual(rows({}, true), { Type: "Stat", "Opens for": "Anyone with the password", Encryption: "Not end-to-end", Expires: "In 7 days", Password: "Set by you", "Link preview": "Hidden" });
  const live = rows({ already_public: true, password: "agent", replaces_yours: true, preview_hidden: true, kind: "interactive_html", expires_label: "Never" });
  assert.deepEqual(live, { Status: "Already public", Type: "Mini-app", "Opens for": "Anyone with the password", Encryption: "Not end-to-end", Expires: "Never", Password: "Set by the agent, in place of yours", "Link preview": "Hidden" });
  assert.equal(rows({ replaces_yours: true }).Password, "None, yours is taken off");
  assert.equal(rows({ password: "member" }).Password, "Set by you");
  assert.equal("Type" in rows({ kind: "constructor" }), false, "a kind it does not know says nothing");
});

test("only the answers the hub offers are drawn, and none this page does not know", () => {
  const o = (id) => ({ id, label: id });
  assert.deepEqual(W.shareOptions({ options: [o("allow_once"), o("in_app_only"), o("decline")] }).map((x) => x.id), ["allow_once", "in_app_only", "decline"], "no Always unless it is there");
  assert.deepEqual(W.shareOptions({ options: [o("always"), o("always"), o("transfer"), null, o("decline")] }).map((x) => x.id), ["always", "decline"]);
  assert.deepEqual(W.shareOptions({}), []);
  assert.deepEqual(["allow_once", "always", "in_app_only", "decline"].map(W.isYes), [true, true, false, false]);
});

test("a live link's two noes are told apart, before and after", () => {
  assert.deepEqual(["in_app_only", "decline"].map((c) => W.optionNote(c, true)), ["Takes down the link", "Leaves the link public"]);
  assert.deepEqual(["in_app_only", "decline"].map((c) => W.optionNote(c, false)), ["No public link", "Nothing is shared"]);
  assert.deepEqual([W.shareDoneRows("in_app_only", false, true), W.shareDoneRows("decline", false, true)], [[["Link", "Taken down"]], [["Link", "Still public"]]]);
  assert.deepEqual([W.shareDoneRows("allow_once", true, false), W.shareDoneRows("allow_once", false, false)], [[["Password", "Set by you"]], []]);
  assert.deepEqual([W.shareDoneWord("always", "Always in project"), W.shareDoneWord("always", "Always in Assistant"), W.shareDoneWord("always")], ["Always allowed in project", "Always allowed in Assistant", "Always allowed"], "with the reach its button named");
  assert.deepEqual(W.shareAnswered({ denied: false, meta: { choice: "always", password_set: true } }), { choice: "always", password: true });
  assert.deepEqual(W.shareAnswered({ denied: true }), { choice: "decline", password: false });
});

test("a refusal is said in the page's words, never the hub's", () => {
  assert.ok(W.shareHandled("This approval request has already been handled or expired."));
  assert.ok(!W.shareHandled("this link has expired or was used: ask for a new one"));
  assert.equal(W.shareRefusal("a card's password is at least 6 characters"), "At least 6 characters");
  assert.equal(W.shareRefusal("this part was updated while you were answering: review the new wording and answer again"), "This request changed. Check it and answer again");
  assert.equal(W.shareRefusal("<b>anything</b>"), "Not sent. Try again");
});

test("the form keeps its password in its field alone, and draws no words of the hub's as markup", () => {
  const form = code("secret-form/CardApproveForm.tsx");
  for (const bad of ["localStorage", "sessionStorage", "indexedDB", "console.", "innerHTML", "createSignal(password", "setPassword"]) assert.ok(!form.includes(bad), bad);
  assert.match(form, /onCleanup\(\(\) => \{\s*gone = true;\s*wipeOf\(field\);/, "emptied as the page goes");
  assert.ok(form.indexOf("wipeOf(field);", form.indexOf("const answer = async")) < form.indexOf("props.send("), "and before it is sent");
  assert.match(code("secret-form/SecretForm.tsx"), /spec\.mode === "card_approve"/);
  const css = code("design/card-share.css");
  assert.ok(!/\bborder(?:-(?:top|bottom|left|right|inline|block)[\w-]*)?\s*:|box-shadow|outline/.test(css), "tone steps alone");
});
