// The words of a card's share on its one-use form (PC-2 N3d, `secret-form/cardShareWords.ts`), the line it answers on
// (`@pill/sync/secretIntake`), and guards on the form's source: its password is in no signal, store or log, and no answer
// is drawn that the hub did not offer. The form itself is held in Chrome over a real hub (card-approve-live.test.mjs).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load, loadMany } from "./ts.mjs";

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

test("not read by the hub: the form stays, and names the answer that was not taken", async () => {
  const { say } = await load("secret-form/say");
  const lines = ["Allow once", "Always in project", "Keep in-app", "Decline"].map((label) => say("share.refusal.answerNotSent", { answer: W.optionWord(label) }));
  assert.deepEqual(lines, ["“Allow once” not sent. Try again", "“Always in project” not sent. Try again", "“Keep in-app” not sent. Try again", "“Decline” not sent. Try again"]);
  const form = code("secret-form/CardApproveForm.tsx");
  assert.ok(!form.includes("vf-err"), "no line under the answers, which would move them");
  const unread = form.indexOf('no.why === "unread"');
  assert.ok(unread > 0 && unread < form.indexOf("if (!e.spec?.card)"), "before a reply with no form ends the link");
});

/**
 * The form with no page: its own code, over the real words and errors, its password's field a stand-in. `replies` are what
 * the hub says to each answer in turn, a refusal thrown. `now()` is what it shows at that moment.
 */
async function formOf({ card: first, replies }) {
  const names = ["secret-form/cardShareWords", "secret-form/say", "secret-form/vaultWords", "secret-form/words", "secret-form/assistant", "../../sync/src/secretIntake"];
  const [cardShareWords, say, vaultWords, words, assistant, intake] = await loadMany(names);
  const signal = (value) => [() => value, (next) => void (value = next)];
  const modules = {
    "solid-js": { For: "For", Show: "Show", createSignal: signal, onCleanup: () => {} },
    "@pill/sync/secretIntake": intake,
    "./assistant": assistant,
    "./bits": { Ic: "Ic" },
    "./VaultPassword": { CoveredLine: "CoveredLine", Why: "Why", wipeOf: (el) => void (el.value = "") },
    "./cardShareWords": cardShareWords,
    "./say": say,
    "./vaultWords": vaultWords,
    "./words": words,
  };
  // Drawn when asked, not once: with no page, nothing else draws it again.
  const from = 'return (\n    <section class="vf-card cs u-on-panel" data-state="form"';
  const source = readFileSync(resolve(SRC, "secret-form/CardApproveForm.tsx"), "utf8");
  assert.equal(source.split(from).length, 2, "the form's own drawing");
  const js = ts.transpileModule(source.replace(from, from.replace("return (", "return () => (")), { fileName: "CardApproveForm.tsx", compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.React, jsxFactory: "h" } }).outputText;
  const h = (tag, props, ...kids) => {
    if (tag === "Show") return props.when ? kids.map((k) => (typeof k === "function" ? k(() => props.when) : k)) : [];
    if (tag === "For") return props.each.map((x) => kids[0](() => x));
    return { tag, props: props ?? {}, kids };
  };
  const exports = {};
  new Function("exports", "require", "h", "requestAnimationFrame", js)(exports, (name) => modules[name] ?? assert.fail(name), h, () => {});
  const sent = [];
  const field = { value: "", focused: 0, focus: () => void field.focused++ };
  const send = async (answer) => {
    const reply = replies[sent.push(answer) - 1];
    if (reply.error) throw new intake.SecretIntakeError(reply.error, true, reply.spec);
    return reply.kept;
  };
  const draw = exports.CardApproveForm({ spec: { expires_at: Date.now() + 600_000, requester: "" }, card: first, now: Date.now(), send, onDone: () => {}, onOver: () => assert.fail("the form was shut") });
  const all = (node, is) => (Array.isArray(node) ? node.flatMap((n) => all(n, is)) : node?.kids ? [...(is(node) ? [node] : []), ...all(node.kids, is)] : []);
  const text = (node) => (Array.isArray(node) ? node.map(text).join("") : node?.kids ? text(node.kids) : typeof node === "string" ? node : "");
  const one = (is) => all(draw(), is)[0];
  one((n) => n.tag === "CoveredLine").props.ref(field);
  return {
    sent,
    field,
    press: async (choice) => {
      const button = one((n) => n.props["data-choice"] === choice);
      if (button.props.onClick) button.props.onClick();
      else one((n) => n.tag === "form").props.onSubmit({ preventDefault: () => {} });
      await new Promise((done) => setTimeout(done));
    },
    now: () => ({ title: text(one((n) => n.tag === "h1")), line: one((n) => n.tag === "Why").props.why, red: one((n) => n.tag === "CoveredLine").props.fault }),
  };
}
const ANSWERS = ["allow_once", "always", "in_app_only", "decline"].map((id, i) => ({ id, label: ["Allow once", "Always in project", "Keep in-app", "Decline"][i] }));
const UNREAD = { error: /const UNREAD: &str = "([^"]+)"/.exec(readFileSync(resolve(SRC, "../../../crates/hub/src/secret_intake.rs"), "utf8"))[1] };
/** The hub had too many forms open at once: it closes the line with a `bye`, the link not looked at. */
const BUSY = { error: /intake_lines[\s\S]{0,200}?refuse\(inner, &mut say, ByeWhy::\w+, "([^"]+)"\)/.exec(readFileSync(resolve(SRC, "../../../crates/sync/src/feed.rs"), "utf8"))[1] };

test("an answer not read, or not taken by a busy hub, is named on the line over the answers, and its password's field is not marked wrong", async () => {
  for (const reply of [UNREAD, BUSY])
    for (const { id, label } of ANSWERS) {
      const form = await formOf({ card: card({ options: ANSWERS }), replies: [reply] });
      await form.press(id);
      assert.deepEqual(form.now(), { title: "Share “Payroll” as a public link?", line: `“${label}” not sent. Try again`, red: false }, `${id}: ${reply.error}`);
    }
});

test("an answer a busy hub did not take is taken when pressed again, on the same link", async () => {
  const form = await formOf({ card: card({ options: ANSWERS }), replies: [BUSY, { kept: {} }] });
  await form.press("decline");
  await form.press("decline");
  assert.deepEqual(form.sent, [{ choice: "decline" }, { choice: "decline" }]);
});

test("terms that come with an answer not read are the form's from then on", async () => {
  // It takes *Always* no more, which is still what was pressed.
  const now = card({ already_public: true, options: ANSWERS.filter((o) => o.id !== "always") });
  const form = await formOf({ card: card({ options: ANSWERS }), replies: [{ ...UNREAD, spec: { card: now } }] });
  await form.press("always");
  assert.deepEqual(form.now(), { title: "Change the public link of “Payroll”?", line: "“Always in project” not sent. Try again", red: false });
});

test("a password sent and not read is asked for again, in its field", async () => {
  const form = await formOf({ card: card({ options: ANSWERS }), replies: [UNREAD] });
  form.field.value = "not a real one";
  await form.press("allow_once");
  assert.deepEqual(form.sent, [{ choice: "allow_once", password: "not a real one" }]);
  assert.equal(form.field.value, "");
  assert.equal(form.field.focused, 1);
  assert.equal(form.now().line, "Not sent. Enter it again.");
});

test("no yes goes without the password a no emptied, or one before it, until it is pressed again", async () => {
  const again = "Type it again, or press again for no password";
  const form = await formOf({ card: card({ options: ANSWERS }), replies: [UNREAD, { kept: {} }] });
  form.field.value = "not a real one";
  await form.press("decline");
  assert.deepEqual([form.sent, form.field.value, form.now().line], [[{ choice: "decline" }], "", "“Decline” not sent. Try again"], "a no takes no password with it");
  await form.press("allow_once");
  assert.deepEqual([form.sent.length, form.now().line, form.field.focused], [1, again, 1], "asked first");
  await form.press("allow_once");
  assert.deepEqual(form.sent[1], { choice: "allow_once" }, "then as pressed");

  // Sent with a yes, then a no with nothing in the field: still asked for.
  const both = await formOf({ card: card({ options: ANSWERS }), replies: [UNREAD, UNREAD] });
  both.field.value = "not a real one";
  await both.press("allow_once");
  await both.press("decline");
  await both.press("always");
  assert.deepEqual([both.sent.length, both.now().line], [2, again]);

  // Never typed, it is never asked for.
  const none = await formOf({ card: card({ options: ANSWERS }), replies: [UNREAD, { kept: {} }] });
  await none.press("decline");
  await none.press("allow_once");
  assert.deepEqual(none.sent, [{ choice: "decline" }, { choice: "allow_once" }]);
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
