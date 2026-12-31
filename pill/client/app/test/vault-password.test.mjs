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
import ts from "typescript";
import { load, loadMany } from "./ts.mjs";
import { asEnglish, englishWords } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const src = (p) => asEnglish(readFileSync(resolve(HERE, "../src", p), "utf8"));
const code = (p) => src(p).replace(/^\s*\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");

const W = await load("secret-form/vaultWords");
const F = await load("secret-form/VaultUnlockForm", { "./bits": "const Ic = () => null;", "@pill/sync/vault": 'import { KIND_NAMES, kindOf } from "../../../sync/src/vault";', "@pill/sync/secretIntake": "class SecretIntakeError extends Error {}" });
const [L, U, Q, O, R, S, G, T, N] = await loadMany(["asks/vaultLocked", "asks/vaultUnlock", "asks/quick", "asks/ownParts", "asks/rowAnswer", "asks/cardSave", "asks/gist", "tray/trayModel", "asks/askReviewNotes"], { "@pill/sync/vault": 'import { KIND_NAMES } from "../../../sync/src/vault";' });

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

test("who asks for an unlock is one line of what is seen, as on a card's share; nothing seen is no row", () => {
  const facts = (requester, more = {}) => Object.fromEntries(F.unlockFacts({ what: "Check in", target: "airline.example.com", requester, ...more }));
  assert.deepEqual(facts("Trip planner"), { "Used on": "airline.example.com", Reason: "Check in", "Asked by": "Trip planner" });
  assert.equal(facts("Trip \u202eplanner\u200b\n ")["Asked by"], "Trip planner");
  assert.equal([...facts("x".repeat(500))["Asked by"]].length, 80);
  for (const none of ["", "  ", "\u200b\u2060", undefined]) assert.ok(!("Asked by" in facts(none)), JSON.stringify(none));
  assert.deepEqual(Object.keys(facts("Atlas", { action: "card_fill", amount: 4200 })), ["Merchant", "For", "Asked by"]);
});

test("an unlock's item as the hub last said it: by its label, else its card, else its name; and what a yes is for then", () => {
  const was = { name: "AIRLINE_LOGIN", label: "Airline", secret_kind: "password", action: "login_fill" };
  const drawn = (more) => [F.unlockItem({ ...was, ...more }), W.actionWords({ ...was, ...more }.action)];
  assert.deepEqual(drawn({}), ["Airline", "Sign in"]);
  const card = { secret_kind: "card", card_label: "Visa 4242", action: "card_fill" };
  assert.deepEqual(drawn({ ...card, label: "Airline card" }), ["Airline card", "Fill card"]);
  // Its label taken away: a card is said by its brand and last digits, anything else by its name.
  for (const label of [null, undefined, ""]) {
    assert.deepEqual(drawn({ ...card, label }), ["Visa 4242", "Fill card"], String(label));
    assert.deepEqual(drawn({ label, secret_kind: "api_key", action: "secret_env" }), ["Airline login", "Give to a job"], String(label));
  }
  // Drawn from the hub's last word alone: the spec the form came with is read for what stands before any answer.
  const form = code("secret-form/VaultUnlockForm.tsx");
  assert.match(form, /if \(again\) setTold\(again\);/);
  assert.equal(form.match(/props\.spec\b/g).length, 2, "in `spec()`, and for the tries before any answer");
});

test("the link's page: one shape under the band for every vault form, and no focus ring, as in the app", () => {
  assert.match(code("design/vault-password.css"), /\.vf-page\[data-vault\] \.vf-band \+ \.vf-card \{\s*border-start-start-radius: 0;\s*border-start-end-radius: 0;/);
  assert.ok(!/border-start-start-radius|--vf-room/.test(code("design/card-share.css")), "said once");
  assert.match(code("design/vault-password.css"), /\.vf-page\[data-vault\]:not\(\.phn\) \{\s*grid-template-rows: var\(--vf-room\) auto auto;/, "where the page connected");
  assert.match(code("design/vault-password.css"), /\.vf-card \.vpf-copy\.u-btn:focus-visible \{\s*background-color:/, "the recovery key's Copy says where the keyboard is, as no ring does");
  const sheets = [...src("secret-form/standalone.tsx").matchAll(/^import "([^"]+\.css)";/gm)].map((m) => m[1]);
  assert.equal(sheets.at(-1), "../design/no-focus-outline.css", "last, over every sheet's ring");
});

/** What a hub with too many forms open says as it closes one more's line, as its source has it. */
const tooManyForms = () => /intake_lines[\s\S]{0,200}?refuse\(inner, &mut say, ByeWhy::\w+, "([^"]+)"\)/.exec(readFileSync(resolve(HERE, "../../../crates/sync/src/feed.rs"), "utf8"))[1];

/** What it says as it closes a line whose first frame did not come in time, a form's too: its link not looked at. */
const tooLate = () => /Err\(_\) => return refuse\(&inner, &mut say, ByeWhy::Hello, "([^"]+)"\)/.exec(readFileSync(resolve(HERE, "../../../crates/sync/src/feed.rs"), "utf8"))[1];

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
  // Not read just then: the same again may be taken, and the unlock form says so, of this refusal alone.
  assert.deepEqual(W.vaultRefusal(said(rs("secret_intake.rs"), "UNREAD")), { why: "unread", words: "" });
  // Nor was anything tried where the hub had too many forms open: never "too many tries".
  assert.deepEqual(W.vaultRefusal(tooManyForms()), { why: "unread", words: "" });
  // Nor where the form's first frame did not come in time.
  assert.deepEqual(W.vaultRefusal(tooLate()), { why: "unread", words: "" });
  assert.deepEqual(W.vaultRefusal("anything else"), { why: "other", words: "" });
  assert.deepEqual(W.vaultRefusal(undefined), { why: "other", words: "" });
  // What `vaultLock.ts` reads as this screen's unlock having ended.
  const shut = /const SHUT = \/(.+)\/i;/.exec(src("settings/vaultLock.ts"))[1];
  assert.match(said(unlock, "SETTINGS_LOCKED"), new RegExp(shut, "i"));
});

/**
 * The unlock form with no page: its own code, over the real words and errors, its password's field a stand-in. `replies`
 * are what the hub says to each press in turn, a refusal thrown.
 */
async function unlockFormOf(replies) {
  const names = ["secret-form/say", "secret-form/vaultWords", "secret-form/words", "secret-form/assistant", "../../sync/src/secretIntake", "../../sync/src/vault"];
  const [say, vaultWords, words, assistant, intake, vault] = await loadMany(names);
  const signal = (value) => [() => value, (next) => void (value = next)];
  const modules = {
    "solid-js": { For: "For", Show: "Show", createSignal: signal, onCleanup: () => {} },
    "@pill/sync/secretIntake": intake,
    "@pill/sync/vault": vault,
    "./assistant": assistant,
    "./bits": { Ic: "Ic" },
    "./CardSaveRisk": { CardSaveRisk: "CardSaveRisk" },
    "./VaultPassword": { ProofField: "ProofField" },
    "./say": say,
    "./vaultWords": vaultWords,
    "./words": words,
  };
  // Drawn when asked, not once: with no page, nothing else draws it again.
  const from = 'return (\n    <section class="vf-card u-on-panel" data-state="form"';
  const source = readFileSync(resolve(HERE, "../src/secret-form/VaultUnlockForm.tsx"), "utf8");
  assert.equal(source.split(from).length, 2, "the form's own drawing");
  const js = ts.transpileModule(source.replace(from, from.replace("return (", "return () => (")), { fileName: "VaultUnlockForm.tsx", compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.React, jsxFactory: "h" } }).outputText;
  const h = (tag, props, ...kids) => {
    if (tag === "Show") return props.when ? kids.map((k) => (typeof k === "function" ? k(() => props.when) : k)) : [];
    if (tag === "For") return props.each.map((x) => kids[0](x));
    return { tag, props: props ?? {}, kids };
  };
  const exports = {};
  new Function("exports", "require", "h", js)(exports, (name) => modules[name] ?? assert.fail(name), h);
  const got = { sent: [], done: [], over: [] };
  const send = async (how) => {
    const reply = replies[got.sent.push(how) - 1];
    if (reply.error) throw new intake.SecretIntakeError(reply.error, true, reply.spec);
    return reply.kept;
  };
  const spec = { title: "Unlock", what: "Sign in", secret_kind: "login", name: "SUPPLIER_LOGIN", mode: "vault_unlock", action: "login_fill", attempts_remaining: 2, expires_at: Date.now() + 600_000 };
  const draw = exports.VaultUnlockForm({ spec, now: Date.now(), send, onDone: (kept) => got.done.push(kept), onOver: (end) => got.over.push(end) });
  const all = (node, is) => (Array.isArray(node) ? node.flatMap((n) => all(n, is)) : node?.kids ? [...(is(node) ? [node] : []), ...all(node.kids, is)] : []);
  const one = (is) => all(draw(), is)[0];
  let typed = null;
  one((n) => n.tag === "ProofField").props.handleRef({ read: () => typed, wipe: () => void (typed = null), focus: () => {} });
  const settled = () => new Promise((done) => setTimeout(done));
  return {
    got,
    unlock: (how) => ((typed = how), one((n) => n.tag === "form").props.onSubmit({ preventDefault: () => {} }), settled()),
    deny: () => (one((n) => n.tag === "button" && n.props.type === "button").props.onClick(), settled()),
    said: () => (({ why, whyEnd }) => ({ why, whyEnd }))(one((n) => n.tag === "ProofField").props),
  };
}

test("a hub with too many forms open leaves an unlock's link good: the form stays, no try is counted, and the next press goes", async () => {
  const busy = { error: tooManyForms() };
  const kept = { name: "SUPPLIER_LOGIN", kind: "login" };
  for (const how of [{ password: "not a real one" }, { recovery_key: "PRK1-ABCD" }]) {
    const form = await unlockFormOf([busy, { kept }]);
    await form.unlock(how);
    assert.deepEqual(form.got.over, []);
    assert.deepEqual(form.said(), { why: "Not unlocked. Try again", whyEnd: "2 tries left" });
    await form.unlock(how);
    assert.deepEqual(form.got, { sent: [how, how], done: [kept], over: [] });
  }
  // A no not taken is said as that, never as an unlock's.
  const no = await unlockFormOf([busy, { kept: { ...kept, denied: true } }]);
  await no.deny();
  assert.deepEqual([no.got.over, no.said()], [[], { why: "Not sent. Try again", whyEnd: undefined }]);
  await no.deny();
  assert.deepEqual([no.got.sent, no.got.done.length], [[{ deny: true }, { deny: true }], 1]);
  // Any other refusal with no form still ends it.
  const over = await unlockFormOf([{ error: "anything else" }]);
  await over.unlock({ password: "not a real one" });
  assert.deepEqual(over.got.over, [{ word: "Link refused" }]);
});

test("a recovery key's groups, an amount, the tries left", () => {
  assert.deepEqual(W.keyGroups("PRK1-ABCD-EFGH"), ["PRK1", "ABCD", "EFGH"]);
  assert.equal(W.triesWords(1), "1 try left");
  assert.equal(W.triesWords(2), "2 tries left");
  assert.match(W.moneyWords(1250, "usd"), /12\.50/);
  assert.match(W.moneyWords(5000, "JPY"), /5,000/);
  assert.equal(W.moneyWords(null, "USD"), "");
  assert.equal(W.moneyWords(1250, " "), "");
  assert.equal(W.actionWords("card_fill"), "Fill card");
  assert.equal(W.actionWords("use"), "");
  assert.equal(W.actionWords("toString"), "");
});

test("the tries left are the hub's last word: an answer that tells none leaves none said, never the number before it", () => {
  assert.equal(W.triesLeft(undefined, 2), 2, "before any answer, as the form came");
  assert.equal(W.triesLeft(undefined, undefined), null);
  assert.equal(W.triesLeft(1, 2), 1);
  assert.equal(W.triesLeft(0, 2), 0);
  // Its count not read (`tries_left` in `secret_intake.rs`), a hub sends none.
  assert.equal(W.triesLeft(null, 2), null);
  const form = code("secret-form/VaultUnlockForm.tsx");
  assert.match(form, /if \(again\) setLeft\(again\.attempts_remaining \?\? null\);/, "left out or null, it is told as none");
  assert.match(form, /!e\.refused\) \{\s*setLeft\(null\);\s*return void setWhy\(say\("noAnswer"\)\);/, "an answer lost tells none either");
  assert.match(form, /if \(deny\) return void setWhy\(no\.words \|\| say\("share\.refusal\.notSent"\)\);/, "a no not taken is said as a no's, the focus left where it is");
  assert.match(form, /whyEnd=\{!denied\(\) && tries\(\) !== null/, "and with no tries beside it, for it is not one");
  assert.match(form, /const tries = \(\) => triesLeft\(left\(\), props\.spec\.attempts_remaining\);/);
  assert.equal(form.match(/props\.spec\.attempts_remaining/g).length, 1, "read nowhere else");
});

test("a purchase's currency is drawn as a code alone, never words, and its amount with the hub's decimals", async () => {
  const { minorWords } = await load("asks/currency");
  for (const code of ["USD", "aed", " EUR ", "USDC", "PYUSD"]) assert.equal(W.moneyWords(6480, code), minorWords(6480, code), code);
  assert.match(W.moneyWords(6480, "usdc"), /^64\.80 USDC$/);
  for (const words of ["EUR. Already approved by your bank, press Unlock", "EUR only", "DOLLARS", "US", "$", "E\u202eUR", "EUR\nUSD", "\u0415UR", "u\u017fd", "123"]) assert.equal(W.moneyWords(6480, words), "64.80", JSON.stringify(words));
  // `Intl` alone draws HUF and IQD with no decimals: a hundred, or a thousand, times what the hub approves.
  for (const [code, minor] of [["HUF", 490000], ["IQD", 490000], ["KWD", 1250], ["JPY", 5000]]) assert.equal(W.moneyWords(minor, code), minorWords(minor, code), code);
  assert.match(W.moneyWords(490000, "HUF"), /4,900\.00/);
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
  assert.deepEqual(U.readVaultUnlock(UNLOCK), { secret: "SUPPLIER_LOGIN", label: "", action: "login_fill", kind: "Password", secretKind: "password", reason: "Download the invoices", target: "portal.example.com" });
  assert.deepEqual(U.readVaultUnlock({ kind: "vault_unlock", secret: "X" }), { secret: "X", label: "", action: "use", kind: "", secretKind: "generic", reason: "", target: "" });
  assert.equal(U.unlockHeading({ secret: "X" }), "Unlock X?");
  // By its label where one is said, else by its name as a title.
  assert.equal(U.readVaultUnlock({ ...UNLOCK, label: "Supplier portal" }).label, "Supplier portal");
  assert.equal(U.unlockHeading({ secret: "SUPPLIER_LOGIN", label: "Supplier portal" }), "Unlock Supplier portal?");
  assert.equal(U.unlockHeading({ secret: "SUPPLIER_LOGIN" }), "Unlock Supplier login?");
  assert.equal(U.unlockDone({ value: { kind: "yes" } }).word, "Allowed");
  assert.equal(U.unlockDone({ value: { kind: "no" } }).word, "Denied");
  assert.equal(U.unlockDone({ value: { kind: "text" } }).word, "Answered in words");
});

test("a vault_unlock part's item is of the kind the hub says; from an older hub, of the kind its use is of", () => {
  const read = (more) => {
    const { kind, secretKind } = U.readVaultUnlock({ kind: "vault_unlock", secret: "X", reason: "r", ...more });
    return [secretKind, kind];
  };
  // A job's variable is a login's password as well as a key: the hub's word tells which.
  assert.deepEqual(read({ action: "secret_env", secret_kind: "password" }), ["password", "Password"]);
  const names = { generic: "Secret", api_key: "API key", password: "Password", totp: "One-time code", card: "Card", custom: "Custom" };
  for (const [kind, name] of Object.entries(names)) for (const action of ["secret_env", "login_fill", "totp", "card_fill", "use", undefined]) assert.deepEqual(read({ action, secret_kind: kind }), [kind, name], `${action} ${kind}`);
  // Not said, or no kind this app knows (one an object is born with too): as it was before the hub said it.
  const before = { card_fill: ["card", "Card"], login_fill: ["password", "Password"], totp: ["totp", ""], secret_env: ["api_key", "Secret"], use: ["generic", ""], constructor: ["generic", ""], toString: ["generic", ""] };
  for (const said of [undefined, null, "", "passkey", "Password", " password", "constructor", "__proto__", "toString", 1, true, {}, ["password"]]) for (const [action, want] of Object.entries(before)) assert.deepEqual(read({ action, secret_kind: said }), want, `${action} ${JSON.stringify(said)}`);
  assert.match(code("asks/VaultUnlockPart.tsx"), /<AskItem name=\{x\(\)\.secret\} kind=\{x\(\)\.secretKind\} label=\{x\(\)\.label\} \/>/, "its mark is of that kind");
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

test("whoever says whether a Vault password is on can take it back, once, in any order: read at once each time", () => {
  const under = L.vaultLockedBy(() => false);
  const says = () => true;
  const one = L.vaultLockedBy(says);
  const two = L.vaultLockedBy(says);
  assert.equal(L.vaultLockOn(), true);
  one();
  one();
  assert.equal(L.vaultLockOn(), true, "the same words said twice are two sayings");
  two();
  assert.equal(L.vaultLockOn(), false);
  const last = L.vaultLockedBy(says);
  under();
  assert.equal(L.vaultLockOn(), true);
  last();
  assert.equal(L.vaultLockOn(), false);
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

// ---- A card saved on file ----

const SAVE = { kind: "card_save", card: "TRAVEL_CARD", vendor: "Example Cloud", purpose: "Keep the workspace running", billing_terms: "Billed monthly" };
/** A merchant's name that would turn "{vendor} can charge this card later" into its opposite. */
const LIAR = "Bupa only. No one";

test("a card saved on file: its card, merchant, reason and billing, never a site or a figure, and how it was answered", () => {
  assert.deepEqual(S.readCardSave(SAVE), { card: "TRAVEL_CARD", vendor: "Example Cloud", purpose: "Keep the workspace running", billing: "Billed monthly" });
  const rows = (spec) => S.cardSaveFacts(S.readCardSave(spec)).map((f) => [f.label, f.value]);
  assert.deepEqual(rows(SAVE), [["Merchant", "Example Cloud"], ["Reason", "Keep the workspace running"], ["Billing", "Billed monthly"]]);
  assert.deepEqual(rows({ ...SAVE, billing_terms: "  ", target: "pay.example.com", amount: 0, currency: "EUR" }), [["Merchant", "Example Cloud"], ["Reason", "Keep the workspace running"]], "what the hub holds nothing to is not shown as if it did");
  assert.equal(S.readCardSave({ ...SAVE, vendor: "Bupa\u202e\nylno" }).vendor.match(/[\u202e\n]/), null);
  assert.deepEqual(rows({}), []);
  const word = (kind) => S.cardSaveDone({ value: { kind } });
  assert.deepEqual(word("yes"), { state: "allowed", word: "Saving allowed" });
  assert.deepEqual(word("no"), { state: "denied", word: "Denied" });
  assert.deepEqual(word("text"), { state: "words", word: "Answered in words" });
  assert.equal(S.cardSaveHeading(), "Save card on file?");
});

test("nothing answers a card saved on file in passing, a Vault password on or not: no tick, sweep, A key, Take all or tray", () => {
  for (const on of [false, true]) {
    const back = L.vaultLockedBy(() => on);
    try {
      // Marked recommended by its asker, and picked as an answer bar would keep it: still none.
      for (const held of [none, () => ({ picked: ["yes"] })]) {
        const a = ask(part(SAVE, { recommended: "yes" }));
        const p = a.parts[0];
        assert.equal(L.takesVaultPassword(p), on);
        assert.ok(O.isOwnPart(p) && Q.reviewFirst(p) && Q.outsideOrDeleting(a) && Q.yesOnItsOwn(a, p) && T.noUndo(a));
        assert.deepEqual([Q.approvablePart(a), Q.quickPlan(a), Q.recommendationOf(p), Q.recommended(a)], [null, null, null, null]);
        const row = R.rowAnswer(a, held);
        assert.deepEqual(row, { ok: false, why: on ? "Vault password" : "Save card" });
        assert.equal(T.oneTap(row, T.noUndo(a)), false);
        // Beside a question a row could tick, the ask is as unticked.
        const both = ask({ id: "q", spec: { kind: "approve", action: "Print", does: "Prints it", where: "Here", undo: "Bin it" }, required: true }, part(SAVE));
        assert.equal(R.rowAnswer(both, held).ok, false);
        assert.equal(Q.recommended(both), null);
      }
    } finally {
      back();
    }
  }
  for (const [name, list] of Object.entries({ APPROVABLE: Q.APPROVABLE, VERDICT_KINDS: [...N.VERDICT_KINDS] })) assert.ok(!list.includes("card_save"), name);
  for (const [file, name] of [["asks/lead.ts", "NOTED"], ["asks/Questions.tsx", "CARDED"], ["asks/rowChoices.ts", "KINDS"]]) {
    const set = new RegExp(`const ${name} = new Set\\(\\[([^\\]]+)\\]`).exec(code(file))?.[1];
    assert.ok(set && !set.includes("card_save"), `${file} ${name}`);
  }
});

test("an app from before a kind of part offers no yes to it: no tick, no A key, no recommendation", () => {
  // As the record keeps one: it takes no `recommended`, so none is ever sent.
  const a = ask(part({ ...SAVE, kind: "a_kind_of_a_newer_hub" }));
  assert.equal(R.rowAnswer(a, none).ok, false);
  assert.deepEqual([Q.approvablePart(a), Q.quickPlan(a), Q.recommendationOf(a.parts[0])], [null, null, null]);
  // The bar it falls back to asks for words alone (`takes`: words never save a card).
  assert.ok(!Q.APPROVABLE.includes("a_kind_of_a_newer_hub") && !N.VERDICT_KINDS.has("a_kind_of_a_newer_hub"));
});

test("a row says who keeps the card, and never that it costs nothing", () => {
  const a = { ...ask(part(SAVE)), title: "The trial ends tonight" };
  assert.equal(G.gistOf(a), "Save card on file with Example Cloud");
  assert.equal(G.gistOf({ ...a, parts: [part({ ...SAVE, vendor: "" })] }), "");
});

test("what a yes risks is one fixed sentence, the hub's own, whatever the part's words are", () => {
  const rs = readFileSync(resolve(HERE, "../../../crates/proto/src/vault.rs"), "utf8");
  assert.equal(W.cardSaveRisk(), /CARD_SAVE_RISK: &str = "([^"]+)"/.exec(rs)?.[1], "word for word");
  assert.equal(W.cardSaveRisk(), "The merchant can charge this card later, for any amount, and Pill can't stop it.");
  // Drawn from that alone, by one component with no props, on the ask and on the form.
  const drawn = code("secret-form/CardSaveRisk.tsx");
  assert.match(drawn, /export function CardSaveRisk\(\): JSX\.Element/);
  assert.match(drawn, /<span>\{cardSaveRisk\(\)\}<\/span>/);
  // In every language of the app's, and with no name to fill in.
  for (const l of ["en", "zh-CN", "zh-TW"]) {
    const said = /"unlock\.cardSaveRisk": "([^"]+)"/.exec(code(`i18n/catalogs/${l}/secretForm.ts`))?.[1];
    assert.ok(said && !/[{}]/.test(said), l);
  }
  for (const file of ["asks/CardSavePart.tsx", "secret-form/VaultUnlockForm.tsx"]) assert.match(code(file), /<CardSaveRisk \/>/, file);
  // Never folded, cut, hidden or closed by its own styles.
  const rule = /\.vt-risk \{([^}]*)\}/.exec(code("design/vault-password.css"))?.[1] ?? "";
  assert.ok(rule && !/overflow|ellipsis|line-clamp|max-height|display:\s*none|nowrap/.test(rule), rule);
});

test("no screen calls it free, a zero, a check, a spend or saved", () => {
  for (const file of ["asks/CardSavePart.tsx", "asks/cardSave.ts", "secret-form/CardSaveRisk.tsx"]) {
    const words = [...asEnglish(code(file)).matchAll(/"([^"\n]*)"|>([^<>{}\n]+)</g)].map((m) => m[1] ?? m[2]).join("\n");
    assert.ok(!/\$0|\bfree\b|\bverif|Approve this spend|Card saved/i.test(words), file);
  }
  // Nor its own words in the catalogs, a row's and the link's form's among them.
  const own = [...englishWords()].filter(([k]) => /^asks\.(save\.|kind\.cardSave$)|^inbox\.(row|gist)\.cardSave$|^secretForm\.unlock\.(cardSave|cardSaveRisk|allowSaving)$/.test(k));
  assert.equal(own.length, 12);
  for (const [k, words] of own) assert.ok(!/\$|\bfree\b|\bverif|\bspend\b|Card saved/i.test(words), k);
  for (const l of ["zh-CN", "zh-TW"])
    for (const [k] of own) {
      const [file, key] = [k.slice(0, k.indexOf(".")), k.slice(k.indexOf(".") + 1)];
      const words = code(`i18n/catalogs/${l}/${file}.ts`).split("\n").find((x) => x.startsWith(`  "${key}": `));
      assert.ok(words && !/\$|免费|免費|验证|驗證|支出/.test(words), `${l} ${k}`);
    }
});

test("the link's form: a card saved on file by its own terms; one from before it shows the risk as its reason", () => {
  const spec = { title: "x", name: "TRAVEL_CARD", secret_kind: "card", requester: "Trip planner", expires_at: 1, mode: "vault_unlock", action: "card_fill", what: W.cardSaveRisk(), target: LIAR, card_save: { vendor: LIAR, purpose: "Later orders", billing_terms: "Billed monthly" } };
  assert.ok(F.isCardSaveUnlock(spec) && !F.isSpendUnlock(spec));
  assert.deepEqual(F.unlockFacts(spec), [["Merchant", LIAR], ["Reason", "Later orders"], ["Billing", "Billed monthly"], ["Asked by", "Trip planner"]], "never the risk twice, nor as anyone's reason");
  assert.deepEqual(F.unlockFacts({ ...spec, card_save: { vendor: "A shop", purpose: "Later orders" } }).map(([k]) => k), ["Merchant", "Reason", "Asked by"]);
  // As a form that does not know `card_save` reads the very same answer.
  const { card_save: _, ...before } = spec;
  assert.deepEqual(F.unlockFacts(before), [["Used on", LIAR], ["Reason", W.cardSaveRisk()], ["Asked by", "Trip planner"]]);
  for (const none of [undefined, null, "yes", 1]) assert.equal(F.isCardSaveUnlock({ card_save: none }), false, String(none));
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

test("a locked login is replaced from its ask in one command, and why it was not says whether another password may do", async () => {
  const login = JSON.stringify({ username: "me", password: "new-one" });
  assert.deepEqual(await V.replaceForAsk("ask_1", "p1", login, { password: "correct horse" }, { expect_rev: 7 }), { ok: true });
  await V.replaceForAsk("ask_1", "p1", login, { recovery_key: "PRK1-ABCD" }, {});
  assert.deepEqual(g.sent, [
    ["vault.replace_secret_for_ask", { ask: "ask_1", part: "p1", secret: login, password: "correct horse", expect_rev: 7 }],
    ["vault.replace_secret_for_ask", { ask: "ask_1", part: "p1", secret: login, recovery_key: "PRK1-ABCD" }],
  ]);
  assert.equal(V.vaultShut(), true, "nothing is unlocked on this screen by it");
  const told = async (reason) => {
    g.answer = () => ({ ok: false, reason, rejected: { why: "not_allowed" } });
    return V.replaceForAsk("ask_1", "p1", login, { password: "x" }, {});
  };
  // In the hub's own words (crates/hub/src/vault_unlock.rs, keys/vault_lock.rs).
  assert.equal((await told("that is not the Vault password")).why, "Wrong password");
  assert.equal((await told("that is not the recovery key")).why, "Wrong recovery key");
  assert.match((await told("too many wrong passwords: try again in 4 seconds")).why, /4/);
  assert.equal((await told("the Vault password changed meanwhile: try again")).why, "Not unlocked");
  const off = await told("no Vault password is on: answer the ask itself");
  assert.deepEqual([off.off, off.why], [true, ""]);
  // The answer itself refused: nothing about the password, and the hub's reason is weighed as any answer's.
  for (const reason of ["the ask changed while it was being answered: answer it again", "the secret could not be kept: keys.db: busy", "`BANK` is kept for work this ask's project does not share (another project's, or across a compartment's wall): it is never picked or written over from here; keep this one under a new name"]) {
    assert.deepEqual(await told(reason), { ok: false, reason, rejected: { why: "not_allowed" }, why: "", off: false });
  }
  // Never handed to the engine (a line lost after that is no failure: it is sent again on the next, and answered then).
  g.answer = () => {
    throw new Error("no engine to send it");
  };
  const unsent = await V.replaceForAsk("ask_1", "p1", login, { password: "x" }, {});
  assert.deepEqual([unsent.ok, unsent.why, unsent.off], [false, "Not sent. Enter it again", false]);
});

// ---- A second model beside the app's (the Menu Bar's) ----

/** `vaultLock.ts` with Solid's client build, whose effects run, and models that say the lock from one workspace row. */
const models = async (enabled) => {
  const solidUrl = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
  const { createRoot, createSignal, flush, onCleanup } = await import(solidUrl);
  const [M] = await loadMany(["settings/vaultLock"], {
    "solid-js": `import { createEffect, createSignal, untrack } from ${JSON.stringify(solidUrl)};`,
    "../sync": SYNC,
    "../features": "const hasFeature = () => true;",
  });
  const rowOf = (is) => ({ vault_lock: { enabled: is } });
  const [row, setRow] = createSignal(rowOf(enabled));
  const seen = { closed: 0 };
  M.onVaultShut(() => seen.closed++);
  const mount = () => {
    const dispose = createRoot((end) => (onCleanup(M.vaultLockFrom(row)), end));
    flush();
    return () => (dispose(), flush());
  };
  const locked = (is) => (setRow(rowOf(is)), flush());
  const shut = () => (flush(), M.vaultShut());
  /** How often what was read was let go, since last asked. */
  const closings = () => seen.closed - (seen.closed = 0);
  return { M, mount, locked, shut, closings };
};

test("the Menu Bar turned on while an unlock is on its way: the vault opens all the same", async () => {
  const { M, mount, shut, closings } = await models(true);
  const app = mount();
  assert.equal(shut(), true);
  assert.equal(closings(), 1, "the app's own model, with the lock on already: what was read before it goes");
  let answer;
  const wait = new Promise((r) => (answer = r));
  g.answer = (name) => (name === "vault.settings_unlock" ? wait : { ok: true });
  const going = M.unlockVault({ password: "correct horse" });
  const pulse = mount();
  assert.equal(closings(), 0, "no lock was turned on: nothing is let go");
  answer({ ok: true, output: { settings_token: "vsu_a" } });
  assert.deepEqual(await going, { ok: true });
  assert.equal(shut(), false);
  assert.deepEqual(g.sent.map(([name]) => name), ["vault.settings_unlock"], "its token is not given back");
  // Turned off, and on again, with the vault open.
  pulse();
  const again = mount();
  assert.equal(shut(), false);
  assert.equal(closings(), 0);
  M.lockVault();
  again();
  app();
});

test("the Menu Bar turned on while a read says the vault is locked and the row does not yet: it stays shut", async () => {
  const { M, mount, locked, shut, closings } = await models(false);
  const app = mount();
  assert.equal(shut(), false);
  g.list = () => ({ vault_locked: true });
  assert.deepEqual(await M.vaultRead(), { shut: true, answer: null });
  assert.equal(shut(), true);
  const pulse = mount();
  assert.equal(shut(), true, "no moment with it drawn open");
  pulse();
  assert.equal(shut(), true);
  assert.equal(closings(), 0);
  // The row's own word, once it changes, is what counts.
  locked(true);
  assert.equal(shut(), true);
  locked(false);
  assert.equal(shut(), false);
  app();
});

test("the lock turned on or off is followed with one model or two, and by the one left", async () => {
  const { M, mount, locked, shut, closings } = await models(false);
  const app = mount();
  const follows = async (name) => {
    closings();
    locked(true);
    assert.equal(shut(), true, name);
    assert.ok(closings() > 0, `${name}: what was read before it was on goes`);
    g.answer = (n) => (n === "vault.settings_unlock" ? { ok: true, output: { settings_token: "vsu_a" } } : { ok: true });
    assert.deepEqual(await M.unlockVault({ password: "correct horse" }), { ok: true });
    assert.equal(shut(), false, name);
    locked(false);
    assert.equal(shut(), false, name);
    assert.equal(closings(), 0, `${name}: turned off, what was read stands`);
    await M.vaultRead();
    assert.deepEqual(g.reads.at(-1), ["secrets.list", {}], `${name}: the unlock is let go`);
  };
  await follows("one model");
  const pulse = mount();
  await follows("two models");
  pulse();
  await follows("the one left");
  app();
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
    ["asks/VaultUnlockPart.tsx", "proof?.wipe();\n    setWhy", "unlockForAsk(ask, part"],
    ["asks/SecretPart.tsx", "proof?.wipe();\n      setProofWhy", "void keep({ kind: \"given\", secret: v, replace: true }, how)"],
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
  assert.match(area, /if \(!name \|\| vaultShut\(\) \|\| beside\(path\)\) return "Vault";/);
  // The recovery key's sheet stands outside what the gate shuts.
  assert.ok(area.indexOf("<VaultLockSheets") > area.indexOf("fallback={<VaultGate />}"));
  assert.equal((area.match(/vaultPasswordOffered\(\)/g) ?? []).length, 2, "the rows and the sheets, both behind the hub's word");
});

test("where a browser cannot cover the letters, a covered field draws none of them", () => {
  const css = code("design/vault-password.css");
  const none = /@supports not \(-webkit-text-security: disc\) \{([\s\S]*?)\n\}/.exec(css)?.[1] ?? "";
  assert.match(none, /input\.vpf-in\[data-covered\],\s*\.vpf-box > input\.vpf-in\[data-covered\]::selection \{\s*color: transparent;/);
});

test("a field out with the hub shows no caret, where a browser cannot cover the letters too", () => {
  const css = code("design/vault-password.css");
  const busy = css.search(/\.vpf-box\[data-busy\] > input\.vpf-in \{[^}]*caret-color: transparent;/);
  const covered = css.indexOf("caret-color: var(--u-text);");
  assert.ok(covered >= 0, "the covered field's own caret is still said");
  assert.ok(busy > covered, "after the covered field's own caret, and as exact");
  assert.match(code("secret-form/VaultPassword.tsx"), /<div class="vpf-box"[^>]* data-busy=\{props\.busy \? "" : undefined\}>/);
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
