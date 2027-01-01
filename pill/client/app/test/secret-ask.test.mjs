// The secret ask (Track 5, SECRET_ASK_UNIFIED_SPEC.md): the sealed secret field's cleaning, count and size; the rule
// for words that look like a secret (`looksSecret`, the lab's 43 cases); the words a secret part says (facts, who can
// use it, how it was kept, the primary by case); the hub's secret refusals in plain words; the saved ones a part may
// offer (never the hub's own, only what the asking work reaches); the Inbox row (no tick, ever); and guards on the
// source that keep a value out of every place it must never reach. Sample values are put together when the test runs,
// so no file here holds a string a scanner for leaked keys would match.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const src = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
const j = (...bits) => bits.join("");

const G = await load("asks/secretGuard");
const K = await load("kit/sealedSecret");
const W = await load("asks/secretWords");
const R = await load("asks/refusal");
// `secrets.list` as a test answers it (`globalThis.__secretsRead`), else an empty list.
const N = await load("asks/secretNames", { "../sync": "const read = (...a) => (globalThis.__secretsRead ?? (async () => ({ secrets: [] })))(...a);" });
const RA = await load("asks/rowAnswer");
const SW = await load("asks/sweepApprove");
const F = await load("secret-form/TypedSecretFields", { "./bits": "const Ic = () => null;" });

// ---- looksSecret: the lab's 43 cases, 25 to hold and 18 to pass, and the starts added since ----

const HOLD = [
  ["a key file's first line", j("-----BEGIN ", "OPENSSH PRIVATE KEY-----\n", "b3BlbnNzaC1rZXktdjEAAAAA\n")],
  ["an RSA key's first line", j("-----BEGIN ", "RSA PRIVATE KEY-----")],
  ["a GitHub token", j("ghp", "_", "SAMPLEnotAreal1234token")],
  ["a GitHub fine-grained token", j("github", "_pat_", "11SAMPLE0123456789abc")],
  ["a GitHub OAuth token", j("gho", "_", "16C7e42F292c6912E7710c8")],
  ["a Stripe secret key", ["sk", "live", "SAMPLEnot1real"].join("_")],
  ["an OpenAI project key", j("sk", "-proj-", "Abc123def456ghi")],
  ["a Stripe restricted key", ["rk", "live", "51Habcdefghij"].join("_")],
  ["a Stripe publishable key", ["pk", "test", "SAMPLEauvdEDq54Ni"].join("_")],
  ["a Slack bot token", j("xox", "b-", "1234567890-abcdef")],
  ["a GitLab token", j("glpat", "-", "xY12abCD34efGH56")],
  ["an npm token", j("npm", "_", "aB3dE5fG7hI9jK1l")],
  ["an AWS access key", j("AK", "IA", "SAMPLE7890123456")],
  ["an AWS session key", j("AS", "IA", "QWERTYUIOP123456")],
  ["a Google API key", j("AI", "za", "SyA1234567890abcdefghijklmnopqrs")],
  ["a Google OAuth token", j("ya", "29.", "a0AfH6SMBxyz123")],
  ["a JWT", j("eyJ", "hbGciOiJIUzI1NiJ9", ".", "eyJzdWIiOiIxIn0", ".", "sig")],
  ["a UUID", "123e4567-e89b-12d3-a456-426614174000"],
  ["a token in a sentence", j("Here it is: ", "aB3dE5fG7hI9jK1lM3nO5pQ7")],
  ["a full commit hash (known, accepted)", "3f4692721bca039735dfa38ac758fca8be7ad260"],
  ["a base-36 seed, small letters", "k3j4h5g6f7d8s9a0q1w2e3r4t5"],
  ["a base-36 seed, capitals", "K3J4H5G6F7D8S9A0Q1W2E3R4"],
  ["a path in mixed case with a digit (known, accepted)", "src/Components/AuthProvider2Settings.tsx"],
  ["base64", j("dGhpcyBpcyBhIHNlY3Jl", "dCB2YWx1ZTEyMw==")],
  ["a token after its name", j("token: ", "ghp", "_", "ABCDEFGHIJKLMNOP12")],
];
const PASS = [
  ["a saved secret's name", "npm-publish-token"],
  ["an environment name", "GITHUB_TOKEN"],
  ["a branch's name", "feat/b28-native-secret-ask"],
  ["an address", "https://github.com/settings/personal-access-tokens/new"],
  ["a thread's id", "thr_01M9PCM2Y83AWY603NJBRJARVX"],
  ["an ask's id", "ask_01M9Q9Q7SJHEJFQ5XBWCV4C0RD"],
  ["a short hash", "fixed in 392f10bd7"],
  ["a no", "Not today"],
  ["another name", "Use the one named STRIPE_SECRET_KEY"],
  ["where it is", "Ask Sam for it"],
  ["a short password (known, accepted)", "hunter2"],
  ["a seed of 16 (known, accepted)", "a1b2c3d4e5f6g7h8"],
  ["a file's path", "pill/client/app/src/asks/SecretPart.tsx"],
  ["a library", "sk-learn is a library"],
  ["a place to look", "The deploy key is in 1Password under Atlas"],
  ["an address with an id", "http://localhost:8790/#/needs/ask_01M9Q9Q7SJHEJFQ5XBWCV4C0RD"],
  ["a start alone", j("ghp", "_ tokens start like this")],
  ["a version and a date", "version 1.2.3, build 2026-12-15"],
];

test("looksSecret holds the lab's 25 secrets and passes its 18 words about one", () => {
  assert.equal(HOLD.length + PASS.length, 43);
  assert.equal(HOLD.length, 25);
  for (const [what, words] of HOLD) assert.equal(G.looksSecret(words), true, `held: ${what}`);
  for (const [what, words] of PASS) assert.equal(G.looksSecret(words), false, `passed: ${what}`);
  assert.equal(G.looksSecret(""), false);
  assert.equal(G.looksSecret(null), false);
});

test("looksSecret holds a GitLab deploy token as it does a personal one, and passes its start in words", () => {
  for (const start of ["glpat", "gldt"]) {
    assert.equal(G.looksSecret(j(start, "-", "xY12abCD34efGH56")), true, start);
    assert.equal(G.looksSecret(j("Use ", start, "-", "aB3_dE5-gH7_jK9-mN1p", " for it")), true, start);
    assert.equal(G.looksSecret(`${start}-rotation-runbook`), false, start);
    assert.equal(G.looksSecret(`${start}- tokens start like this`), false, start);
  }
});

// ---- The field: cleaning, the count, the size ----

test("a value is cleaned: one kind of line break, one line trimmed, a key file kept whole", () => {
  assert.equal(K.cleanSecretValue("  tok-en  \r\n"), "tok-en");
  assert.equal(K.cleanSecretValue("\tone\n"), "one");
  const key = j("-----BEGIN ", "KEY-----\r\nAAAA\rBBBB\r\n-----END ", "KEY-----\r\n");
  assert.equal(K.cleanSecretValue(key), j("-----BEGIN ", "KEY-----\nAAAA\nBBBB\n-----END ", "KEY-----\n"), "line breaks made one, the last kept");
  assert.equal(K.cleanSecretValue("   "), "");
  // A password counts to the letter: its own spaces at both ends stay, and line breaks alone go, wherever they are.
  assert.equal(K.exactSecretValue("  my pass  \n"), "  my pass  ");
  assert.equal(K.exactSecretValue("\r\n  my\r pass \t\n"), "  my pass \t");
  assert.equal(K.exactSecretValue(undefined), "");
  assert.equal(K.cleanSecretValue(undefined), "");
});

test("the count says how much arrived, never what", () => {
  assert.equal(K.countSecret(""), "");
  assert.equal(K.countSecret("x".repeat(32)), "32 characters");
  assert.equal(K.countSecret("a"), "1 character");
  const pem = ["-----BEGIN K-----", ...Array(5).fill("A".repeat(70)), "-----END K-----"].join("\n") + "\n";
  assert.equal(K.countSecret(pem), `7 lines, ${[...pem].length} characters`, "a last line break is not a line");
  const m = K.measureSecret("ab\ncd");
  assert.deepEqual(m, { empty: false, bytes: 5, lines: 2, chars: 5 });
  assert.deepEqual(K.measureSecret(""), { empty: true, bytes: 0, lines: 0, chars: 0 });
});

test("the size is 64 KiB, counted in bytes", () => {
  assert.equal(K.MAX_SECRET_BYTES, 65536);
  assert.equal(K.tooBigSecret("x".repeat(65536)), false);
  assert.equal(K.tooBigSecret("x".repeat(65537)), true);
  assert.equal(K.tooBigSecret("é".repeat(32769)), true, "two bytes a letter");
});

test("the field: a covered textarea, never a password field nor in a form, with the attributes that keep managers out", () => {
  const f = asEnglish(src("kit/SealedSecretField.tsx"));
  for (const attr of ['wrap="off"', 'autocomplete="off"', 'autocorrect="off"', 'autocapitalize="off"', "el.setAttribute(\"spellcheck\", \"false\")", 'data-1p-ignore=""', 'data-lpignore="true"', 'data-bwignore=""', 'data-form-type="other"', "rows={1}"])
    assert.ok(f.includes(attr), `the field carries ${attr}`);
  assert.match(f, /<textarea/);
  assert.doesNotMatch(f, /type="password"|<form/);
  assert.match(f, /for \(const ev of \["copy", "cut", "dragstart"\]\)/, "copy, cut and drag are stopped while covered");
  assert.match(f, /visibilitychange/, "covered again when the page is hidden");
  assert.match(f, /aria-describedby=\{`\$\{id\}-sr \$\{id\}-n`\}/);
  assert.match(f, /Covered on screen\. A screen reader still reads it aloud\./);
  assert.doesNotMatch(f, /localStorage|sessionStorage|indexedDB|keepDraft|hold\(/, "nothing is kept as a draft");
  // Its exports, for the channel wizard and Settings too (the cross-track contract).
  const kit = src("kit/index.ts");
  assert.match(kit, /export \{ SealedSecretField, SECRET_TOO_BIG, MAX_SECRET_BYTES, cleanSecretValue, countSecret, tooBigLine \} from "\.\/SealedSecretField";/);
  // An over-limit paste is said by the field itself when its owner gives no handler, from its own limit (P2-6).
  assert.match(f, /if \(props\.onOverLimit\) props\.onOverLimit\(msg\);\s*else setTell\(msg\);/);
  assert.match(f, /const msg = tooBigLine\(max\(\)\);/);
  assert.doesNotMatch(f, /64 KB/, "never a hard-coded size");
  assert.match(f, /--u-step: var\(--u-control\)/, "the panel override is documented for the kit's other users");
  assert.match(kit, /export type \{ SealedSecretFieldHandle, SealedSecretFieldProps \} from "\.\/SealedSecretField";/);
  for (const m of ["read(): string", "clear(focus?: boolean): void", "focus(): void", "cover(): void", "setValueFromMove(raw: string): boolean"]) assert.ok(f.includes(m), `the handle has ${m}`);
  const css = src("design/secret.css");
  assert.match(css, /-webkit-text-security: disc/);
  assert.match(css, /@supports not \(-webkit-text-security: disc\)/);
  assert.match(css, /\.um-secret-in::placeholder \{\s*-webkit-text-security: none;/);
});

// ---- What a secret part says ----

test("the setup link is a plain https address, the host first", () => {
  assert.deepEqual(W.hostPath("https://github.com/settings/tokens?x=1"), { host: "github.com", path: "/settings/tokens?x=1", href: "https://github.com/settings/tokens?x=1" });
  assert.deepEqual(W.hostPath("https://example.com/"), { host: "example.com", path: "", href: "https://example.com/" });
  for (const bad of ["http://github.com/x", "https://github.com@evil.example/", "https://u:p@x.example/", "javascript:alert(1)", "not a url", "", null, "https://a b.example/"]) assert.equal(W.hostPath(bad), null, String(bad));
});

test("who can use it, before and after, as the hub keeps it", () => {
  const at = (owner, own, ownerPending = false, ownPending = ownerPending) => ({ owner, ownerPending, own, ownPending });
  assert.equal(W.whoCanUse(at("Atlas", "Atlas"), false), "Atlas only");
  assert.equal(W.whoCanUse(at(null, "Atlas"), false), "Every project that is not sealed");
  assert.equal(W.whoCanUse(at(null, null), false), "Every project that is not sealed");
  assert.equal(W.whoCanUse(at("Atlas", "Atlas"), true), "Atlas is added. Whatever can use it now still can.");
  assert.equal(W.whoCanUse(at(null, null), true), "Whatever can use it now still can.");
  // One picked from the vault: who gains it, in a word; nothing where no project does.
  assert.deepEqual([W.whoGains(at("Atlas", "Atlas")), W.whoGains(at(null, null)), W.whoGains(at(null, null, false, true))], ["Atlas added", "", "This project added"]);
  assert.equal(W.reachDone("saved", at("Atlas", "Atlas")), "Atlas can use it.");
  assert.equal(W.reachDone("saved", at(null, "Atlas")), "Every project that is not sealed can use it.");
  assert.equal(W.reachDone("replaced", at("Atlas", "Atlas")), "Atlas can use it now.");
  assert.equal(W.reachDone("used_saved", at(null, null)), "Whatever could use it still can.");
  // R2-1: a project owner the copy has no row for yet: "this project", never every project, never its id.
  assert.equal(W.whoCanUse(at(null, null, true), false), "This project only");
  assert.equal(W.reachDone("saved", at(null, null, true)), "This project can use it.");
  // Backlog M2: the work's own project with no row yet: a saved one used or replaced still adds "this project".
  assert.equal(W.whoCanUse(at(null, null, true), true), "This project is added. Whatever can use it now still can.");
  assert.equal(W.reachDone("replaced", at(null, null, true)), "This project can use it now.");
  assert.equal(W.reachDone("used_saved", at(null, null, true)), "This project can use it now.");
  // A workspace owner, the work's own project not synced yet: the new one for every open project, a saved one adds it.
  assert.equal(W.whoCanUse(at(null, null, false, true), false), "Every project that is not sealed");
  assert.equal(W.whoCanUse(at(null, null, false, true), true), "This project is added. Whatever can use it now still can.");
  assert.equal(W.reachDone("used_saved", at(null, null, false, true)), "This project can use it now.");
  for (const line of [W.whoCanUse(at(null, null, true), false), W.reachDone("saved", at(null, null, true)), W.whoCanUse(at(null, null, true), true), W.reachDone("replaced", at(null, null, true))]) assert.doesNotMatch(line, /Every project|prj_/);
});

// P1-2: the work's reach as the hub reads it (way_in.rs 497-533): the asker's chain, the task's side only when it is
// sealed and the asker's own is open; a new secret kept for the workspace only on a workspace scope with no side sealed.
test("the ask's reach mirrors the hub: the asker's chain, the task's project only behind its own wall", () => {
  const SEALED = new Set(["vault"]);
  const sealed = (p) => SEALED.has(p);
  const r = (chain, askProject, taskProject, scope = "") => N.askReach({ chain, askProject, taskProject, scope, sealed });
  // (a) Asker in open Atlas, the task in open Beta (the ask filed under Beta): kept for Atlas, never Beta.
  let x = r(["atlas"], "beta", "beta");
  assert.equal(x.own, "atlas");
  assert.deepEqual(x.newOwner, { kind: "project", project: "atlas" });
  assert.equal(x.sides.length, 2);
  // (b) A helper outside projects under Atlas's thread: Atlas's work, kept for Atlas.
  x = r([null, "atlas"], null, null);
  assert.equal(x.own, "atlas");
  assert.deepEqual(x.newOwner, { kind: "project", project: "atlas" });
  // (c) The same helper under a sealed parent: inside the wall.
  x = r([null, "vault"], null, null, "workspace");
  assert.equal(x.sealed, true);
  assert.deepEqual(x.newOwner, { kind: "project", project: "vault" }, "never the workspace from behind a wall");
  // The task's project when it is sealed and the asker's side is open.
  x = r(["atlas"], "vault", "vault");
  assert.equal(x.own, "vault");
  assert.equal(x.sealed, true);
  // A workspace scope with no side sealed: the workspace.
  assert.deepEqual(r(["atlas"], "atlas", null, "workspace").newOwner, { kind: "workspace" });
  // Work of no project: the workspace; an ask no thread raised: its own project's work.
  assert.deepEqual(r([null], null, null).newOwner, { kind: "workspace" });
  assert.equal(r([], "atlas", null).own, "atlas");
  // R2-P2-2: the project the ask is filed under is a side too, the workspace's work when it is filed outside projects
  // (way_in.rs secret_ask_reach): a helper of Atlas's thread whose ask is filed outside projects never lends
  // Atlas's credentials to all work.
  x = r([null, "atlas"], null, null);
  assert.deepEqual(x.sides, [{ project: "atlas", sealed: false }, { project: null, sealed: false }]);
  // Whether Atlas's credential is lent is the hub's to say now (`reachable`, `target.name_blocked`): never offered
  // without its word.
  assert.deepEqual(N.offeredSaved([{ name: "ATLAS_KEY", reachable: false }, { name: "shared", reachable: true }], N.NONE_REFUSED, "q"), ["shared"], "never offered");
  // Filed under a sealed project with the asker's own side open: kept for that project, inside its wall.
  x = r(["atlas"], "vault", null);
  assert.equal(x.own, "vault");
  assert.equal(x.sealed, true);
  // The task's sealed side comes first, before the one the ask is filed under.
  assert.equal(r(["atlas"], "vault2", "vault").own, "vault");
  // The asker's own project sealed: its own, whatever the other sides.
  assert.equal(r(["vault"], "vault2", null).own, "vault");
});

test("how it was kept reads how_kept on every screen, after a reload too", () => {
  const part = (value) => ({ spec: { kind: "secret", name: "github-token" }, answer: { value } });
  assert.equal(W.secretDoneWords(part({ kind: "given", kept: "github-token", how_kept: "saved", fresh: true })), "Saved as github-token");
  assert.equal(W.secretDoneWords(part({ kind: "given", kept: "github-token", how_kept: "replaced" })), "Replaced github-token");
  assert.equal(W.secretDoneWords(part({ kind: "given", kept: "deploy-key", how_kept: "used_saved" })), "Using saved deploy-key", "the name picked, not the asked one");
  // A row kept before how_kept: fresh says Saved, else Using saved (true of a replaced one too).
  assert.equal(W.secretDoneWords(part({ kind: "given", kept: "github-token", fresh: true })), "Saved as github-token");
  assert.equal(W.secretDoneWords(part({ kind: "given", kept: "github-token" })), "Using saved github-token");
  assert.equal(W.secretDoneWords(part({ kind: "text", text: "Not today" })), "Answered in words");
  assert.equal(W.howKeptOf({ kind: "text", text: "x" }), null);
  // The answered card's line comes from the same words (AskCard's decision).
  assert.match(src("asks/AskCard.tsx"), /if \(s === "secret"\) return \{ line: secretDoneWords\(p\), rest: \[\] \};/);
});

test("the primary says what a press will do, and why it cannot be pressed", () => {
  assert.equal(W.primaryWords("paste", false, "github-token", ""), "Save secret");
  assert.equal(W.primaryWords("paste", true, "STRIPE_SECRET_KEY", ""), "Replace STRIPE_SECRET_KEY");
  assert.equal(W.primaryWords("saved", true, "STRIPE_SECRET_KEY", "STRIPE_SECRET_KEY"), "Use STRIPE_SECRET_KEY");
  assert.equal(W.primaryWords("saved", false, "x", ""), "Choose");
  assert.equal(W.sendingWords("paste", false), "Saving");
  assert.equal(W.sendingWords("paste", true), "Replacing");
  assert.equal(W.sendingWords("saved", true), "Sending");
  assert.equal(W.whyNot("paste", false), "Paste the value to save it.");
  assert.equal(W.whyNot("paste", true), "Paste the new value to replace the saved one.");
  assert.equal(W.whyNot("saved", false), "Pick a saved secret to use it.");
  assert.equal(W.trustLine("Workhorse", false), "Kept encrypted on your hub. Workhorse is told its name, never the value, and only the name is written in the thread.");
  assert.equal(W.trustLine("Workhorse", true), "Workhorse is told its name, never the value, and only the name is written in the thread.");
  assert.equal(W.deniedLine(false, true), "Pasting needs your permission. Press ⌘V in the field instead.");
  assert.equal(W.deniedLine(false, false), "Pasting needs your permission. Press Ctrl+V in the field instead.");
  assert.equal(W.deniedLine(true, true), "Pasting needs your permission. Press and hold the field, then Paste.");
  assert.equal(W.secretQuestion({ what: "", name: "github-token" }), "Add the secret github-token");
  // The asker in the middle of a sentence: "the assistant", a role's own name as it is.
  assert.equal(W.aliasHelp("The assistant"), "The environment variable the assistant means to use it as. It is saved under the name above.");
  assert.equal(W.looksLine("Workhorse"), "This looks like a secret. Words are kept with the ask, and Workhorse reads them.");
  assert.equal(W.looksLine("The assistant"), "This looks like a secret. Words are kept with the ask, and the assistant reads them.");
  assert.equal(W.trustLine("The assistant", true), "The assistant is told its name, never the value, and only the name is written in the thread.", "a sentence's start keeps its capital");
  // The vault is named where the member picks from it, and nowhere else (owner, VUX-1: "From vault"): the two ways to
  // answer, and that this screen has it locked. What an ask says of itself never names a store.
  assert.equal(W.SAY.useSaved, "From vault");
  assert.equal(W.SAY.pasteOne, "New value");
  assert.equal(W.SAY.locked, "Vault locked");
  const SAID = new Set([W.SAY.useSaved, W.SAY.locked]);
  // Never a key store, and the Inbox by its name.
  for (const file of ["asks/secretWords.ts", "asks/SecretPart.tsx", "kit/SealedSecretField.tsx", "thread/SecretComposerGuard.tsx"]) {
    // Words alone: where a module is read from, and the hub's own names in code, are nothing a person sees.
    const words = [...src(file).replace(/^import [^;]*;$/gm, "").matchAll(/"([^"\n]*)"|`([^`\n]*)`/g)].map((m) => m[1] ?? m[2]).filter((w) => !SAID.has(w)).join("\n");
    assert.doesNotMatch(words, /keychain|vault|key store|overwrite|rotate|reveal|\bmask\b/i, `${file}: no store named, the spec's words`);
    assert.doesNotMatch(words, /\bNeeds you\b/, `${file}: the Inbox by its name`);
  }
});

// ---- The hub's secret refusals, in plain words ----

test("a part rewritten while it was answered is the shipped line", () => {
  assert.equal(R.isRewrittenRefusal("the ask changed while it was being answered: answer it again"), true);
  assert.equal(R.isRewrittenRefusal("this part was updated while you were answering: review"), true);
  assert.equal(R.refusalWords("the ask changed while it was being answered: answer it again"), R.REWRITTEN());
});

test("every secret refusal says what happened and what becomes of the value", () => {
  const ctx = { name: "github-token", who: "Workhorse", exists: false };
  const at = (reason, rejected = null, c = ctx) => R.secretRefusal(reason, rejected, c);
  let r = at("a secret is kept under `github-token` already: pick it as saved, or say `replace` to write over it", { why: "secret_exists", name: "github-token" });
  assert.equal(r.replace, true, "SecretExists opens Replace");
  assert.equal(r.keep, true, "the pasted value is kept for it");
  assert.equal(r.refresh, true, "the saved names are read again");
  r = at("the store failed: the secret could not be kept: disk full");
  assert.equal(r.words, "Your hub could not save the secret. Nothing was kept. Try again.");
  assert.equal(r.keep, true);
  assert.equal(at("the secret could not be kept: x", null, { ...ctx, exists: true }).words, "Your hub could not save the secret. The one saved before is untouched. Try again.");
  r = at("no secret is kept under `deploy-key`: paste it instead", null, { ...ctx, name: "deploy-key" });
  assert.equal(r.words, "deploy-key is no longer saved. Pick another, or paste a new one.");
  assert.ok(r.refresh && r.unpick);
  r = at("`signin:x` is a secret the hub keeps for itself: it is never handed to an ask", null, { ...ctx, name: "signin:x" });
  assert.equal(r.words, "Your hub keeps signin:x for itself, so an ask cannot save or use it. Workhorse has to ask for another name.");
  assert.equal(r.keep, false, "emptied: it would be refused the same again");
  assert.equal(at("`github-token` holds a sign-in: it is never handed to an ask").keep, false);
  r = at("the ask is answered already");
  assert.ok(/This value was not saved\.$/.test(at("this was already answered").words));
  assert.equal(at("this was already answered").keep, false);
  assert.equal(at("the ask is withdrawn").keep, false);
  assert.equal(at("this ask is for another member").words, "This ask is for someone else.");
  // P2-1: kept for work this ask does not share. A pick drops the name from this part's choices; a paste empties the
  // field and says the asker has to ask for another name (a second paste would be refused the same).
  const share = "`deploy-key` is kept for work this ask's project does not share (another project's, or across a compartment's wall): it is never picked or written over from here; keep this one under a new name";
  r = at(share, null, { ...ctx, name: "deploy-key", picked: true });
  assert.equal(r.words, "deploy-key is kept for work this ask cannot reach. Pick another, or paste a new one.");
  assert.ok(r.block && r.unpick && r.keep && !r.missing);
  r = at(share, null, { ...ctx, name: "deploy-key", picked: false });
  assert.equal(r.words, "Your hub keeps deploy-key for other work, so this ask cannot save it. Workhorse has to ask for another name.");
  assert.ok(r.block && !r.keep, "emptied: it would be refused the same again");
  // R2-P2-1: "no longer saved" drops the pick only; it never blocks pasting a fresh value under the name.
  const gone = at("no secret is kept under `x`: paste it instead");
  assert.equal(gone.missing, true);
  assert.equal(gone.block, false);
  // A login the Vault password locks, in the hub's own words (`unshown_kept_by_answer`, crates/hub/src/vault.rs): emptied,
  // as it would be refused the same again, and never blocked, as it is still there to pick.
  const lockedLogin = "`BANK` is a login locked by the Vault password: its notes and TOTP key cannot be opened while locked, so it is not written over here; change it in Settings, Vault, then pick it as saved";
  const hubSays = readFileSync(new URL("../../../crates/hub/src/vault.rs", import.meta.url), "utf8");
  assert.ok(hubSays.includes(lockedLogin.replace("`BANK`", "`{name}`")), "the hub still says it so");
  r = at(lockedLogin, { why: "not_allowed" }, { ...ctx, name: "BANK", exists: true });
  assert.equal(r.words, "BANK is locked by the Vault password, so an ask cannot replace it. Change it in Settings, Vault, then pick it here.");
  assert.ok(!r.keep && !r.block && !r.missing && !r.replace);
  // So are a locked card, and a locked custom secret with fields the ask does not fill.
  for (const locked of [
    "`BANK` is a card locked by the Vault password: its billing details and notes cannot be opened while locked, so it is not written over here; change it in Settings, Vault, then pick it as saved",
    "`BANK` is locked by the Vault password and has fields this ask does not fill: they cannot be opened while locked, so it is not written over here; change it in Settings, Vault, then pick it as saved",
  ]) {
    assert.ok(hubSays.includes(locked.replace("`BANK`", "`{name}`")), "the hub still says it so");
    assert.deepEqual(at(locked, { why: "not_allowed" }, { ...ctx, name: "BANK", exists: true }), r);
  }
  // With what is kept under the name, past what one secret holds, in the hub's own words (`answered_over`): never "Try
  // again", as the same again never fits. What less of the answer would settle stays to be changed.
  const over = (reason, hub) => {
    assert.ok(hubSays.includes(hub), "the hub still says it so");
    const r = at(reason, null, { ...ctx, name: "BANK", exists: true });
    assert.ok(!r.block && !r.missing && !r.replace && !r.unpick && !/try again/i.test(r.words));
    return [r.words, r.keep];
  };
  const fields = ["With what BANK already holds, this is over 16 fields. Workhorse has to ask for another name.", false];
  assert.deepEqual(over("a custom secret has at most 16 fields, and with those kept already this one has more: keep it under a new name", "a custom secret has at most {} fields, and with those kept already this one has more: keep it under a new name"), fields);
  assert.deepEqual(over("a custom secret has 1 to 16 fields", "a custom secret has 1 to {} fields"), fields, "an older hub's words");
  // The same words with nothing kept under the name: no field was filled, and nothing "already" is held.
  assert.doesNotMatch(at("a custom secret has 1 to 16 fields", null, { ...ctx, name: "BANK" }).words, /already holds|another name/);
  assert.deepEqual(over("a secret is at most 64 KiB, and with what is kept already this one is more", "a secret is at most {} KiB, and with what is kept already this one is more"), ["With what BANK already holds, this is over 64 KB. Use a shorter value.", true]);
  // One that could not be read keeps its own words.
  r = at("the secret kept under `BANK` could not be read, so it is never written over or handed to an ask: keep this one under a new name", null, { ...ctx, name: "BANK" });
  assert.equal(r.keep, false);
  assert.notEqual(r.words, at(lockedLogin, null, { ...ctx, name: "BANK" }).words);
  // A login with every website it can hold, in the hub's own words (`answered_over`): never "Try again", and what was
  // typed stays, for its website to be emptied.
  const full = "a login keeps at most 32 urls, and this one has them already: leave its website blank";
  assert.ok(hubSays.includes(full.replace("32", "{LOGIN_URLS_MOST}")), "the hub still says it so");
  r = at(full, { why: "invalid" }, { ...ctx, name: "BANK", exists: true });
  assert.equal(r.words, "BANK already has 32 websites, the most a login can hold. Leave the website blank, or remove one in Settings, Vault.");
  assert.ok(r.keep && !r.block && !r.missing && !r.replace && !r.unpick);
  // One the hub keeps for itself blocks the name for this part.
  assert.equal(at("`signin:x` is a secret the hub keeps for itself: it is never handed to an ask").block, true);
  // Read aloud's keys as dictation's: the hub says which names are its own, and the app holds no list of them.
  for (const name of ["dictation:openai", "tts:openai"]) {
    r = at(`\`${name}\` is a secret the hub keeps for itself: it is never handed to an ask`, null, { ...ctx, name });
    assert.ok(r.block && !r.keep && r.words.startsWith(`Your hub keeps ${name} for itself`), name);
  }
  for (const file of ["asks/SecretPart.tsx", "asks/secretNames.ts", "asks/refusal.ts"]) assert.doesNotMatch(src(file), /["'`](dictation|tts):/, `${file} names no reserved prefix`);
  assert.equal(at("connection lost").words, "Not sent: no connection to the hub. Try again.");
  assert.equal(at("connection lost").keep, true);
  assert.equal(at("a secret is at most 64 KiB").words, W.SAY.tooBig);
  assert.equal(at("something new").words, "Your answer was not sent. Try again.");
  assert.equal(at("the ask changed while it was being answered: answer it again").rewritten, true);
  r = at("a `secret` part is never asked from a messaging channel's conversation (iMessage, WhatsApp, Telegram): its value is not for chat.");
  assert.equal(r.words, "A secret is never asked for in a chat app. Workhorse has to ask in a Pill thread.");
  // No refusal word ever holds a value.
  for (const v of Object.values(r)) assert.ok(typeof v !== "string" || !v.includes("SAMPLE"));
});

// ---- The saved ones: names alone, never the hub's own, only what the asking work reaches ----

test("a custom secret whose fields are all optional is never sent blank", () => {
  const optional = F.fieldsOf("custom", [{ key: "id", label: "ID", input: "text", required: false }, { key: "hash", label: "Hash", input: "secret", required: false }]);
  assert.equal(F.filledEnough("custom", optional, {}), false, "nothing typed, or emptied by `wipe()`");
  assert.equal(F.filledEnough("custom", optional, { id: true }), true, "one is enough");
  assert.equal(F.filledEnough("custom", optional, { id: false, hash: false }), false, "typed, then cleared");
  const mixed = F.fieldsOf("custom", [{ key: "id", label: "ID", input: "text" }, { key: "hash", label: "Hash", input: "secret", required: false }]);
  assert.equal(F.filledEnough("custom", mixed, { hash: true }), false, "a required one is still asked for");
  assert.equal(F.filledEnough("custom", mixed, { id: true }), true);
  assert.equal(F.filledEnough("password", F.fieldsOf("password"), { username: true, url: true }), false, "any other kind: its required ones");
  assert.equal(F.filledEnough("password", F.fieldsOf("password"), { password: true }), true);
  // Said so by both: an edit by hand, and `wipe()`.
  const text = src("secret-form/TypedSecretFields.tsx");
  assert.deepEqual([...text.matchAll(/props\.onFilled\?\.\((.*)\);/g)].map((m) => m[1]), Array(2).fill("filledEnough(props.kind, list(), full)"));
});

test("savedOf leaves the hub's own out and keeps names alone", () => {
  const got = N.savedOf({ secrets: [{ name: "b", version: 2 }, { name: "channel:tg:bot", version: 1, hub_owned: true }, { name: "a", version: 1 }, { name: "a", version: 3 }, { name: "" }, null], values: "never given" });
  assert.deepEqual(got.map((s) => s.name), ["b", "a"]);
  assert.deepEqual(N.savedOf(null), []);
  assert.equal(N.savedHas(got, "a"), true);
});

test("savedOf keeps what a person knows a secret by, and nothing else an answer holds", () => {
  const [login, plain] = N.savedOf({ secrets: [{ name: "l", kind: "password", label: "GitHub", meta: { username: "a-member" }, source_id: "vs_1", provider: "onepassword", origin: "agent", created_by_project: "prj_1", policy: { mode: "blanket" }, value: "never", secret: "never" }, { name: "p", label: null }] });
  assert.deepEqual(login.told, { label: "GitHub", meta: { username: "a-member" }, source_id: "vs_1", provider: "onepassword", origin: "agent" });
  assert.equal(JSON.stringify(login).includes("never"), false);
  assert.equal("told" in plain, false);
});

test("nothing is picked for the member but the very name asked for", () => {
  const part = src("asks/SecretPart.tsx");
  const opens = part.slice(part.indexOf("createEffect(names, (n) => {"), part.indexOf("const answerMode"));
  assert.equal([...opens.matchAll(/setPicked\(/g)].length, 1, "one pick, of one name");
  assert.match(part, /createEffect\(names, \(now\) => \{\s*if \(pickedNow && !now\.includes\(pickedNow\)\) setPicked\(""\);/, "and one offered no more is let go");
  assert.match(opens, /if \(n\.includes\(s\(\)\.name\) && modeNow === "paste"\) \{[\s\S]*?setPicked\(s\(\)\.name\);\s*\} else if \(modeNow === "paste" && suggest\(/, "what is only likely opens the vault, and is left to them");
  // The line that says where a new value is saved is never said of one that is saved already.
  assert.match(part, /help: inWords\(\) \|\| \(open && mode\(\) === "saved"\) \? undefined : aliasHelp\(who\(\)\)/);
});

test("savedOf keeps the hub's word of each name's reach, and partSecretsOf where an answer goes", () => {
  const listed = {
    secrets: [{ name: "b", version: 2, reachable: true }, { name: "a", version: 1, reachable: false }, { name: "c", version: 1 }, { name: "d", reachable: "yes" }, { name: "x", hub_owned: true, reachable: true }],
    values: "never given",
    target: { name: "b", owner: { kind: "project", project: "prj_vault" }, sealed: true, name_blocked: false },
  };
  assert.deepEqual(N.savedOf(listed), [
    { name: "b", version: 2, reachable: true },
    { name: "a", version: 1, reachable: false },
    { name: "c", version: 1, reachable: undefined },
    { name: "d", version: undefined, reachable: undefined },
  ]);
  const got = N.partSecretsOf(listed);
  assert.deepEqual(got.secrets.map((s) => s.name), ["b", "a", "c", "d"], "never the hub's own");
  assert.deepEqual(got.target, { name: "b", owner: { kind: "project", project: "prj_vault" }, sealed: true, name_blocked: false });
  const target = (t) => N.partSecretsOf({ secrets: [], target: t }).target;
  assert.deepEqual(target({ name: " w ", owner: { kind: "workspace" }, sealed: false, name_blocked: true }), { name: "w", owner: { kind: "workspace" }, sealed: false, name_blocked: true });
  // Missing or not as the hub writes it: none.
  assert.equal(N.partSecretsOf({ secrets: [] }).target, null);
  assert.equal(N.partSecretsOf(null).target, null);
  assert.deepEqual(N.partSecretsOf(null).secrets, []);
  // Locked is the hub's own word, and no other's: names alone to a paired screen, nothing at all to its own bare key.
  assert.equal(got.locked, false);
  assert.equal(N.partSecretsOf(null).locked, false);
  assert.deepEqual(N.partSecretsOf({ vault_locked: true, secrets: [], items: [], total: 0 }), { secrets: [], target: null, locked: true });
  assert.equal(N.partSecretsOf({ vault_locked: "yes", secrets: [] }).locked, false);
  for (const bad of [
    { name: "", owner: { kind: "workspace" }, sealed: false, name_blocked: false },
    { name: "n", owner: { kind: "project" }, sealed: false, name_blocked: false },
    { name: "n", owner: { kind: "team" }, sealed: false, name_blocked: false },
    { name: "n", owner: { kind: "workspace" }, sealed: "no", name_blocked: false },
    { name: "n", owner: { kind: "workspace" }, sealed: false },
    "n",
  ])
    assert.equal(target(bad), null, JSON.stringify(bad));
});

test("the saved ones a part offers: what the hub says it may pick, never what it refused since", () => {
  const saved = [
    { name: "zeta", reachable: true },
    { name: "alpha", reachable: true },
    { name: "ATLAS_KEY", reachable: false },
    { name: "VAULT_OWN", reachable: true },
    { name: "github-token", reachable: true },
    { name: "unsaid" },
  ];
  const none = N.NONE_REFUSED;
  // Reachable alone; the asked one first, the rest by the alphabet.
  assert.deepEqual(N.offeredSaved(saved, none, "github-token"), ["github-token", "alpha", "VAULT_OWN", "zeta"]);
  // A sealed project's own ask-saved secret, said reachable by the hub: offered (no longer nothing behind a wall).
  assert.deepEqual(N.offeredSaved([{ name: "VAULT_OWN", reachable: true }, { name: "WS_SECRET", reachable: false }], none, "VAULT_OWN"), ["VAULT_OWN"]);
  // No word of its reach, or false: never offered (erring closed), the asked one included.
  assert.deepEqual(N.offeredSaved([{ name: "a" }, { name: "b", reachable: false }], none, "a"), []);
  // A name the hub refused for this part is dropped at once, and stays dropped after the list is read again.
  assert.deepEqual(N.offeredSaved(saved, { blocked: new Set(["zeta"]), missing: new Set() }, "x"), ["alpha", "github-token", "VAULT_OWN"]);
  // R2-P2-1: a name no longer saved is dropped from the picker.
  assert.deepEqual(N.offeredSaved(saved, { blocked: new Set(), missing: new Set(["github-token"]) }, "github-token"), ["alpha", "VAULT_OWN", "zeta"]);
  assert.deepEqual(N.offeredSaved([], none, "x"), []);
  assert.equal("nameBlocked" in N, false, "the client's own model of reach is gone");
});

// itm_01MA9J256TPRB738FS3BPPDD1K (M4): sealed with no project of its own known, a new one is kept for no one, as the
// hub's `secret_ask_reach` says it (`owner: None`, the name blocked): never the workspace.
test("the owner a new secret is kept for fails closed when sealed with no project of its own", () => {
  // Sealed, no own project: no one, whatever the part's scope.
  assert.equal(N.newOwnerOf({ scope: "", sealed: true, own: null }), null);
  assert.equal(N.newOwnerOf({ scope: "project", sealed: true, own: null }), null);
  assert.equal(N.newOwnerOf({ scope: "workspace", sealed: true, own: null }), null, "a workspace scope never widens a sealed one");
  // Sealed with its own project: that project's.
  assert.deepEqual(N.newOwnerOf({ scope: "", sealed: true, own: "vault" }), { kind: "project", project: "vault" });
  assert.deepEqual(N.newOwnerOf({ scope: "workspace", sealed: true, own: "vault" }), { kind: "project", project: "vault" });
  // Open, no own project: the workspace, as before.
  assert.deepEqual(N.newOwnerOf({ scope: "", sealed: false, own: null }), { kind: "workspace" });
  assert.deepEqual(N.newOwnerOf({ scope: "workspace", sealed: false, own: "atlas" }), { kind: "workspace" });
  assert.deepEqual(N.newOwnerOf({ scope: "", sealed: false, own: "atlas" }), { kind: "project", project: "atlas" });
  // askReach decides by it: sealed with a project keeps it there; open work of no project keeps the workspace.
  const sealed = (p) => p === "vault";
  assert.deepEqual(N.askReach({ chain: [null, "vault"], askProject: null, taskProject: null, scope: "", sealed }).newOwner, { kind: "project", project: "vault" });
  assert.deepEqual(N.askReach({ chain: [null], askProject: null, taskProject: null, scope: "", sealed }).newOwner, { kind: "workspace" });
  assert.match(src("asks/secretNames.ts"), /return \{ own, sealed, sides, newOwner: newOwnerOf\(\{ scope: args\.scope, sealed, own \}\) \};/);
  // Kept for no one, read by the copy (no hub word for the name yet): never "every project that is not sealed".
  const names = { prj_atlas: "Atlas" };
  const nameOf = (id) => (id ? (names[id] ?? null) : null);
  const none = { own: null, sealed: true, sides: [{ project: null, sealed: true }], newOwner: null };
  const ra = N.reachAtOf(null, none, nameOf, "TOKEN");
  assert.deepEqual(ra, { owner: null, ownerPending: true, own: null, ownPending: false });
  assert.doesNotMatch(`${W.whoCanUse(ra, false)} ${W.reachDone("saved", ra)}`, /Every project/);
  // The same said by the hub (`reads.rs`: `workspace`, sealed, the name blocked), even where the copy reads the work as
  // open: never the workspace's every project. Open, the workspace is the workspace, blocked or not.
  const open = { own: null, sealed: false, sides: [{ project: null, sealed: false }], newOwner: { kind: "workspace" } };
  const said = (sealed, name_blocked) => N.partSecretsOf({ secrets: [], target: { name: "TOKEN", owner: { kind: "workspace" }, sealed, name_blocked } }).target;
  for (const local of [none, open]) {
    const at = N.reachAtOf(said(true, true), local, nameOf, "TOKEN");
    assert.deepEqual(at, { owner: null, ownerPending: true, own: null, ownPending: false });
    assert.doesNotMatch(`${W.whoCanUse(at, false)} ${W.reachDone("saved", at)}`, /Every project/);
    for (const blocked of [false, true]) assert.deepEqual(N.reachAtOf(said(false, blocked), local, nameOf, "TOKEN"), { owner: null, ownerPending: false, own: null, ownPending: false });
  }
  // The hub's word for the name asked now still wins over the copy's.
  assert.deepEqual(N.reachAtOf({ name: "TOKEN", owner: { kind: "project", project: "prj_atlas" }, sealed: true, name_blocked: false }, none, nameOf, "TOKEN"), { owner: "Atlas", ownerPending: false, own: "Atlas", ownPending: false });
});

test("who can use it: the hub's target for the name asked now, else the copy's reading", () => {
  const names = { prj_atlas: "Atlas", prj_vault: "Vault" };
  const nameOf = (id) => (id ? (names[id] ?? null) : null);
  const local = (own, newOwner) => ({ own, sealed: false, sides: [{ project: own, sealed: false }], newOwner });
  const atlasLocal = local("prj_atlas", { kind: "project", project: "prj_atlas" });
  const t = (name, owner) => ({ name, owner, sealed: owner.kind === "project", name_blocked: false });
  const at = (owner, own, ownerPending = false, ownPending = ownerPending) => ({ owner, ownerPending, own, ownPending });
  // (a) A project owner: that project's, whatever the copy reads (the hub's sealed side the copy could not see).
  assert.deepEqual(N.reachAtOf(t("TOKEN", { kind: "project", project: "prj_vault" }), atlasLocal, nameOf, "TOKEN"), at("Vault", "Vault"));
  assert.equal(W.whoCanUse(N.reachAtOf(t("TOKEN", { kind: "project", project: "prj_vault" }), atlasLocal, nameOf, "TOKEN"), false), "Vault only");
  // (c) The workspace: kept for every open project; the work's own project as the copy reads it.
  assert.deepEqual(N.reachAtOf(t("TOKEN", { kind: "workspace" }), atlasLocal, nameOf, " TOKEN "), at(null, "Atlas"));
  assert.deepEqual(N.reachAtOf(t("TOKEN", { kind: "workspace" }), local(null, { kind: "workspace" }), nameOf, "TOKEN"), at(null, null));
  assert.equal(W.whoCanUse(N.reachAtOf(t("TOKEN", { kind: "workspace" }), atlasLocal, nameOf, "TOKEN"), false), "Every project that is not sealed");
  assert.equal(W.reachDone("saved", N.reachAtOf(t("TOKEN", { kind: "workspace" }), atlasLocal, nameOf, "TOKEN")), "Every project that is not sealed can use it.");
  // A target read for an older name, or none yet: the copy's reading.
  assert.deepEqual(N.reachAtOf(t("OLD", { kind: "project", project: "prj_vault" }), atlasLocal, nameOf, "TOKEN"), at("Atlas", "Atlas"));
  assert.deepEqual(N.reachAtOf(null, atlasLocal, nameOf, "TOKEN"), at("Atlas", "Atlas"));
  assert.deepEqual(N.reachAtOf(null, local("prj_atlas", { kind: "workspace" }), nameOf, "TOKEN"), at(null, "Atlas"));
  // (b) R2-1: a project owner the copy has no row for yet is pending, whatever the copy reads: never "every project
  // that is not sealed" (the copy reading the workspace), never another project's name (the copy reading Atlas), never
  // the id; named once its row is in.
  const unsynced = t("TOKEN", { kind: "project", project: "prj_unsynced" });
  assert.deepEqual(N.reachAtOf(unsynced, atlasLocal, nameOf, "TOKEN"), at(null, null, true));
  assert.deepEqual(N.reachAtOf(unsynced, local(null, { kind: "workspace" }), nameOf, "TOKEN"), at(null, null, true));
  assert.deepEqual(N.reachAtOf(unsynced, local("prj_atlas", { kind: "workspace" }), nameOf, "TOKEN"), at(null, null, true));
  assert.deepEqual(N.reachAtOf(unsynced, atlasLocal, (id) => (id === "prj_unsynced" ? "Vault" : nameOf(id)), "TOKEN"), at("Vault", "Vault"), "named once its row is in");
  // The copy's own reading of a project it has no row for (before the hub's answer, or a part answered already): pending.
  assert.deepEqual(N.reachAtOf(null, local("prj_unsynced", { kind: "project", project: "prj_unsynced" }), nameOf, "TOKEN"), at(null, null, true));
  // Backlog M2: the work's own project with no row, kept for the workspace: the owner known, its own pending.
  assert.deepEqual(N.reachAtOf(t("TOKEN", { kind: "workspace" }), local("prj_unsynced", { kind: "workspace" }), nameOf, "TOKEN"), at(null, null, false, true));
  assert.deepEqual(N.reachAtOf(null, local("prj_unsynced", { kind: "workspace" }), nameOf, "TOKEN"), at(null, null, false, true));
  assert.equal(W.whoCanUse(N.reachAtOf(null, local("prj_unsynced", { kind: "workspace" }), nameOf, "TOKEN"), true), "This project is added. Whatever can use it now still can.");
  for (const ra of [N.reachAtOf(unsynced, local(null, { kind: "workspace" }), nameOf, "TOKEN"), N.reachAtOf(null, local("prj_unsynced", { kind: "project", project: "prj_unsynced" }), nameOf, "TOKEN")]) {
    assert.equal(W.whoCanUse(ra, false), "This project only");
    assert.equal(W.reachDone("saved", ra), "This project can use it.");
    assert.doesNotMatch(`${W.whoCanUse(ra, false)} ${W.reachDone("saved", ra)} ${W.whoCanUse(ra, true)} ${W.reachDone("used_saved", ra)}`, /Every project|prj_/);
    assert.equal(W.whoCanUse(ra, true), "This project is added. Whatever can use it now still can.");
    assert.equal(W.reachDone("used_saved", ra), "This project can use it now.");
  }
});

// Minor 4: a name refused as no longer saved is offered again once any answer the hub gives since lists it again.
test("a name refused as no longer saved is weighed again on every answer taken since", () => {
  const refused = { blocked: new Set(["walled"]), missing: new Set(["gone", "back"]) };
  const said = (...names) => ({ secrets: names.map((name) => ({ name, reachable: true })), target: null, locked: false });
  assert.equal(N.reconcileMissing(refused, null), refused, "no answer: unchanged");
  assert.equal(N.reconcileMissing(refused, said("other")), refused, "nothing listed again: the same, so no write");
  assert.equal(N.reconcileMissing(N.NONE_REFUSED, said("gone")), N.NONE_REFUSED);
  const now = N.reconcileMissing(refused, said("back", "other"));
  assert.notEqual(now, refused);
  assert.deepEqual([...now.missing], ["gone"]);
  assert.equal(now.blocked, refused.blocked, "blocked names are never weighed again");
  assert.deepEqual(N.offeredSaved(said("back", "gone").secrets, now, "back"), ["back"]);
  assert.deepEqual([...N.reconcileMissing(now, said("gone")).missing], []);
  // Backlog M1: a read forced by one refusal weighs that refusal's name alone, never a name refused after it started.
  const two = { blocked: new Set(), missing: new Set(["first", "second"]) };
  const scoped = N.reconcileMissing(two, said("first", "second"), "first");
  assert.deepEqual([...scoped.missing], ["second"], "the first read never clears the second name");
  assert.equal(N.reconcileMissing(two, said("second"), "first"), two, "its own name not listed again: no write");
  assert.equal(N.reconcileMissing(two, said("first"), "elsewhere"), two);
});

// Pre-existing: an ask blocked by one place drawing its secret part stays blocked while any other place still does.
test("an ask's block for the composer is counted per place drawing it", () => {
  const holds = N.keyHolds();
  assert.equal(holds.has("ask_A"), false);
  // Two places draw ask A blocked (its card in a thread, its page): one gone, the other still holds it.
  const card = holds.claim("ask_A");
  const page = holds.claim("ask_A");
  card();
  assert.equal(holds.has("ask_A"), true, "the page still holds it");
  card();
  assert.equal(holds.has("ask_A"), true, "a release twice lets go once");
  page();
  assert.equal(holds.has("ask_A"), false, "both gone: unblocked");
  // A place drawing another ask in place (as `SecretPart` does: its hold let go, the new ask held), the other place
  // drawing A all along.
  const place = () => {
    let unblock;
    const draw = (ask) => {
      unblock?.();
      unblock = undefined;
      if (ask) unblock = holds.claim(ask);
    };
    return { draw, gone: () => draw("") };
  };
  const one = place();
  const two = place();
  one.draw("ask_A");
  two.draw("ask_A");
  one.draw("ask_B");
  assert.equal(holds.has("ask_A"), true, "two still draws A");
  assert.equal(holds.has("ask_B"), true);
  two.gone();
  assert.equal(holds.has("ask_A"), false, "no stale key left for A");
  one.draw("");
  assert.equal(holds.has("ask_B"), false, "no longer blocked: let go");
  one.draw("ask_B");
  one.draw("ask_B");
  one.gone();
  assert.equal(holds.has("ask_B"), false, "drawn again the same: one hold, let go once");
});

// R1 P2-1: one card drawing another ask's part in place (a list's row, given the next ask) never reads what
// the hub said of the last one, open or answered, whatever name the two share.
test("what the hub said of a part is held with its key and never read for another part drawn in its place", () => {
  const key = N.partKeyOf("ask_A", "s");
  assert.equal(key, "ask_A\0s");
  assert.notEqual(N.partKeyOf("ask_B", "s"), key);
  assert.notEqual(N.partKeyOf("ask_A", "t"), key);
  const said = { secrets: [{ name: "DEPLOY_TOKEN", reachable: true }], target: { name: "DEPLOY_TOKEN", owner: { kind: "project", project: "prj_atlas" }, sealed: false, name_blocked: false } };
  const held = { key, data: said };
  // The same part, open or answered just now (no flicker while a press settles): what was said stands.
  assert.equal(N.heldFor(held, N.partKeyOf("ask_A", "s")), said);
  // Live A, then answered B asking for the same name under the same part id: nothing, so B's receipt reads its own copy.
  assert.equal(N.heldFor(held, N.partKeyOf("ask_B", "s")), null);
  assert.equal(N.heldFor(held, N.partKeyOf("ask_A", "t")), null);
  assert.equal(N.heldFor(null, key), null);
  // And so B's "who can use it" is its own: a workspace-scoped ask with nothing said of it yet.
  const bLocal = { own: "prj_atlas", sealed: false, sides: [{ project: "prj_atlas", sealed: false }], newOwner: { kind: "workspace" } };
  const nameOf = (id) => (id === "prj_atlas" ? "Atlas" : null);
  const target = N.heldFor(held, N.partKeyOf("ask_B", "s"))?.target ?? null;
  assert.deepEqual(N.reachAtOf(target, bLocal, nameOf, "DEPLOY_TOKEN"), { owner: null, ownerPending: false, own: "Atlas", ownPending: false }, "never A's \"Atlas\" owner");
  assert.deepEqual(N.reachAtOf(N.heldFor(held, key)?.target ?? null, bLocal, nameOf, "DEPLOY_TOKEN"), { owner: "Atlas", ownerPending: false, own: "Atlas", ownPending: false });
});

test("what the hub said of each part: one read per (ask, part), shared, isolated, newest wins, gone when unwatched", async () => {
  // Each read held until the test answers it: `reads[i].answer(listed)` or `.fail()`.
  const reads = [];
  globalThis.__secretsRead = (name, args) =>
    new Promise((answer, fail) => {
      reads.push({ name, args, answer, fail: () => fail(new Error("connection")) });
    });
  const tick = () => new Promise((r) => setTimeout(r, 0));
  const list = (...names) => ({ secrets: names.map((name) => ({ name, version: 1, reachable: true })), target: { name: names[0] ?? "n", owner: { kind: "workspace" }, sealed: false, name_blocked: false } });
  const seen = (got) => got?.secrets.map((s) => s.name) ?? null;
  try {
    // Two places drawing ask_1's part, one drawing ask_2's.
    const a1 = [];
    const a2 = [];
    const b = [];
    const stopA1 = N.watchPartSecrets("ask_1", "token", (got) => a1.push(seen(got)));
    const stopA2 = N.watchPartSecrets("ask_1", "token", (got) => a2.push(seen(got)));
    const stopB = N.watchPartSecrets("ask_2", "token", (got) => b.push(seen(got)));
    assert.deepEqual([a1, a2, b], [[null], [null], [null]], "told at once: nothing yet");
    assert.equal(reads.length, 0, "watching reads nothing by itself");

    // Shared: a read in flight is joined.
    const first = N.refreshPartSecrets("ask_1", "token");
    const joined = N.refreshPartSecrets("ask_1", "token");
    assert.equal(first, joined);
    void N.refreshPartSecrets("ask_2", "token");
    assert.equal(reads.length, 2);
    assert.deepEqual(reads.map((r) => [r.name, r.args]), [["secrets.list", { ask: "ask_1", part: "token" }], ["secrets.list", { ask: "ask_2", part: "token" }]]);
    reads[0].answer(list("one"));
    reads[1].answer(list("two"));
    assert.deepEqual(seen(await first), ["one"]);
    await tick();
    // Isolated: each part told its own.
    assert.deepEqual(a1, [null, ["one"]]);
    assert.deepEqual(a2, [null, ["one"]]);
    assert.deepEqual(b, [null, ["two"]]);
    assert.deepEqual(seen(N.partSecretsNow("ask_1", "token")), ["one"]);
    // A third place drawing ask_1's part is told the answer at once.
    const a3 = [];
    const stopA3 = N.watchPartSecrets("ask_1", "token", (got) => a3.push(seen(got)));
    assert.deepEqual(a3, [["one"]]);
    stopA3();

    // Newest wins: two forced reads answered out of order; the older one's late answer is not taken.
    reads.length = 0;
    const older = N.refreshPartSecrets("ask_1", "token", { force: true });
    const newer = N.refreshPartSecrets("ask_1", "token", { force: true });
    assert.notEqual(older, newer, "a forced read never joins one in flight");
    assert.equal(reads.length, 2);
    reads[1].answer(list("new"));
    assert.deepEqual(seen(await newer), ["new"]);
    reads[0].answer(list("old"));
    assert.equal(await older, null, "not taken: a newer forced read came after it");
    assert.deepEqual(seen(N.partSecretsNow("ask_1", "token")), ["new"]);
    assert.deepEqual(a1.at(-1), ["new"]);
    assert.equal(a1.filter((x) => x?.[0] === "old").length, 0, "never told the older answer");

    // A refusal's forced read never takes the answer of one started before it, even one answered after it started.
    reads.length = 0;
    const before = N.refreshPartSecrets("ask_1", "token");
    const after = N.refreshPartSecrets("ask_1", "token", { force: true });
    reads[0].answer(list("stale"));
    assert.equal(await before, null);
    assert.deepEqual(seen(N.partSecretsNow("ask_1", "token")), ["new"], "the stale answer is not taken");
    reads[1].answer(list("fresh"));
    assert.deepEqual(seen(await after), ["fresh"]);

    // A read that fails leaves the last answer (never a guess).
    reads.length = 0;
    const failed = N.refreshPartSecrets("ask_1", "token", { force: true });
    reads[0].fail();
    assert.equal(await failed, null);
    assert.deepEqual(seen(N.partSecretsNow("ask_1", "token")), ["fresh"]);

    // Gone once the last place stops watching: a late answer is kept nowhere; ask_2's part is untouched.
    reads.length = 0;
    const late = N.refreshPartSecrets("ask_1", "token");
    stopA1();
    stopA1();
    assert.deepEqual(seen(N.partSecretsNow("ask_1", "token")), ["fresh"], "one place still watches");
    stopA2();
    assert.equal(N.partSecretsNow("ask_1", "token"), null);
    reads[0].answer(list("late"));
    await late;
    assert.equal(N.partSecretsNow("ask_1", "token"), null);
    assert.deepEqual(seen(N.partSecretsNow("ask_2", "token")), ["two"]);
    // Watched again: nothing yet, read afresh.
    const again = [];
    const stopAgain = N.watchPartSecrets("ask_1", "token", (got) => again.push(seen(got)));
    assert.deepEqual(again, [null]);
    stopAgain();
    stopB();
    assert.equal(N.partSecretsNow("ask_2", "token"), null);

    // A part no one watches: read and handed back, kept nowhere.
    reads.length = 0;
    const lone = N.refreshPartSecrets("ask_3", "token");
    reads[0].answer(list("lone"));
    assert.deepEqual(seen(await lone), ["lone"]);
    assert.equal(N.partSecretsNow("ask_3", "token"), null);
  } finally {
    delete globalThis.__secretsRead;
  }
});

test("a secret ask's row says Secret and has no tick; a sweep never sends one", () => {
  const ask = { id: "ask_1", state: "open", parts: [{ id: "token", spec: { kind: "secret", name: "github-token", what: "A token" } }] };
  const r = RA.rowAnswer(ask, () => ({}));
  assert.deepEqual(r, { ok: false, why: "Secret" });
  assert.equal(RA.SECRET_ROW(), "Secret");
  // With an ordinary part beside it, the row still has no tick: nothing that answers by the tick sends a secret.
  const two = { ...ask, parts: [{ id: "ok", spec: { kind: "approve" } }, ...ask.parts] };
  assert.equal(RA.rowAnswer(two, () => ({})).ok, false);
  // The sweep takes only rows a tick answers.
  const ok = (id) => (id === "ask_1" ? RA.rowAnswer(ask, () => ({})).ok : true);
  assert.deepEqual(SW.approvable(["ask_0", "ask_1", "ask_2"], ok), ["ask_0", "ask_2"]);
  assert.match(src("asks/NeedsYou.tsx"), /<Ic i="i-key" class="ic s akr-key" \/>/);
});

// ---- Guards on the source: where a value goes, and where it never does ----

test("a secret is sent in one ask.answer of its own: no note, never in a batch, never drawn ahead", () => {
  const part = `${src("asks/secretFill.ts")}\n${src("asks/SecretPart.tsx")}`;
  // One `ask.answer` of its own, felt as it goes (`answerFelt`, #51394 n4): the value alone, with the revision read.
  assert.match(part, /answerFelt\(askId\(\), pid\(\), v, expectRev\(askId\(\), pid\(\)\)\)/);
  const felt = src("asks/answerFelt.ts");
  assert.match(felt, /send\("ask\.answer", \{ ask, part, value, through: "web", \.\.\.rev \}\)/, "the value alone: no note");
  assert.doesNotMatch(felt, /answer_many|note|joinNotes|hold\(/, "never a batch, never a note, never held");
  assert.doesNotMatch(part, /answer_many|note:|joinNotes|answered\(/, "never a batch, never a note");
  assert.doesNotMatch(part, /hold\(|keepDraft|localStorage|sessionStorage/, "never held, never a draft");
  assert.match(part, /\{ kind: "given", secret: v, replace: true \}/, "Replace says so");
  assert.match(part, /\{ kind: "given", saved: pickedNow \}/);
  assert.match(part, /aria-disabled=\{!ready\(\) \|\| busy\(\) \? "true" : undefined\}/, "never disabled, aria-disabled");
  assert.match(part, /data-hold=""/);
  assert.doesNotMatch(part, /(?<![-\w])disabled=\{!ready/, "the primary is never disabled");
  assert.match(part, /initialFocus=\{asksPassword\(\) \? "\.um-secret-rs \.vpf-in" : "\.um-secret-keep"\}/, "Replace opens on Keep the saved one, or on the Vault password it takes");
  // P2-2: a value in the field is the member's: the part never switches away from it, nor while Replace asks.
  assert.match(part, /if \(!m\.empty\) \{\s*touched = true;/);
  assert.match(part, /if \(touched \|\| sealed\(\) \|\| untrack\(replacing\)\) return;/);
  // P2-3: Undo after words on a one-part ask (answered by its only answer), the words put back once the field is drawn.
  assert.match(part, /str\(props\.ask\.state\) === "open" \|\| str\(props\.ask\.state\) === "answered"/);
  assert.match(part, /if \(wordsBack\) \{\s*el\.value = wordsBack;/);
  // P2-4: the bar sticks only as the page's one bar.
  assert.match(part, /"um-secret-stick": !!props\.stick && !props\.inline && !sealed\(\)/, "an answered part's bar never sticks");
  assert.match(src("asks/AskView.tsx"), /stick=\{soleSecretBar\(\)\}/);
  // P2-1 / R2-P2-1: refused names in two sets, in memory: blocked ones, and ones merely no longer saved.
  assert.match(part, /if \(r\.block\) setRefused\(\(was\) => \(\{ \.\.\.was, blocked: new Set\(\[\.\.\.was\.blocked, name\]\) \}\)\);/);
  assert.match(part, /if \(r\.missing\) \{\s*missingAt\.set\(name, refusal\);\s*saidBefore = [^\n]*\n\s*setRefused\(\(was\) => \(\{ \.\.\.was, missing: new Set\(\[\.\.\.was\.missing, name\]\) \}\)\);/);
  // itm_01M9X40MC31XC15EBZ6F7QMV1V: the hub's word for this part, never the client's guess from projects' credentials.
  assert.doesNotMatch(part, /ownersOf|settings\.sent|credentials|nameBlocked|refreshSavedSecrets|savedSecrets/, "no reach guessed on the client");
  assert.match(src("asks/secretNames.ts"), /read\("secrets\.list", \{ ask, part \}\)/, "secrets.list read for this ask's part");
  assert.doesNotMatch(src("asks/secretNames.ts"), /localStorage|sessionStorage|indexedDB|createSignal/, "in memory alone, one entry per (ask, part)");
  assert.match(part, /unwatch = watchPartSecrets\(askId\(\), pid\(\), /);
  // R1 Minors 1 and 2: the part's own revision (`updated_rev`, as AskCard reads it) and the copy's reading of the work.
  assert.match(part, /\(\) => \(listKey\(\) \? `\$\{listKey\(\)\}\\0\$\{s\(\)\.name\}\\0\$\{s\(\)\.scope\}\\0\$\{Number\(props\.part\.updated_rev \?\? 0\)\}\\0\$\{reachSig\(\)\}` : `off\\0\$\{partKey\(\)\}`\)/, "read again when the part's name, scope, revision or reach changes; its key tracked open or not");
  assert.doesNotMatch(part, /props\.part\.rev\b/, "a part has no `rev`");
  assert.match(part, /return JSON\.stringify\(\[r\.own, r\.sealed, r\.newOwner, r\.sides\]\);/);
  // R1 P2-1: held with its part's key, read only for that part; another part drawn here, open or not, drops it before
  // anything else.
  assert.match(part, /const partData = \(\) => heldFor\(held\(\), partKey\(\)\);/);
  assert.match(part, /\(\) => \{\s*\/\/[^\n]*\n\s*const part = partKey\(\);\s*if \(part !== shownKey\) \{\s*shownKey = part;\s*setHeld\(null\);\s*\}\s*const key = listKey\(\);/, "cleared before `if (!key) return`");
  assert.match(part, /\(got\) => got && setHeld\(\{ key, data: got \}\)/);
  assert.doesNotMatch(part, /setPartData/);
  assert.match(part, /const listKey = \(\) => \(props\.live && !sealed\(\) \? partKey\(\) : ""\);/, "read only while drawn open");
  assert.match(part, /if \(r\.refresh\) \{\s*void refreshPartSecrets\(ask, part, \{ force: true \}\)/, "a refusal's read never joins one from before it");
  // Backlog M4: the part a press is for, taken before the answer is awaited; another drawn in its place is told nothing.
  assert.match(part, /const \[ask, part\] = \[askId\(\), pid\(\)\];\s*const pressed = partKeyOf\(ask, part\);\s*const got = await sendValue\(v, how\);\s*if \(gone\) return;\s*setBusy\(false\);\s*if \(partKey\(\) !== pressed\) \{\s*\/\/[^\n]*\n\s*field\?\.clear\(false\);\s*if \(got\.ok\) release\(ask, part\);\s*\/\/[^\n]*\n\s*else if \(isRewrittenRefusal\(got\.reason\)\) refusedAsRewritten\(ask, part, REWRITTEN\(\)\);\s*return;\s*\}/, "swapped in flight: no refusal written, no read forced, the value cleared; refused as rewritten, the part pressed for counts as looked at");
  assert.match(part, /if \(got\.ok\) \{\s*field\?\.clear\(false\);\s*release\(ask, part\);/);
  // Backlog M1: the forced read's fallback weighs the refusal's own name, and only while no later refusal named it.
  assert.match(part, /partKey\(\) !== pressed \|\| missingAt\.get\(name\) !== refusal\) return;\s*setRefused\(\(was\) => reconcileMissing\(was, got, name\)\);/);
  assert.match(part, /refusedFor = k;\s*missingAt\.clear\(\);\s*setRefused\(NONE_REFUSED\);\s*\/\/[^\n]*\n\s*shutReplace\(\);/, "another part drawn here: no refusal generation carried over, nor the question asked of the last one");
  assert.match(part, /return t && t\.name === s\(\)\.name\.trim\(\) \? t : null;/, "a target read for an older name is not used");
  assert.match(part, /const blocked = \(\) => \{\s*const t = target\(\);\s*return refused\(\)\.blocked\.has\(s\(\)\.name\) \|\| \(t \? t\.name_blocked : reach\(\)\.newOwner === null\);\s*\};/, "blocked by a refusal, the hub's word, or (before it) the copy's reading keeping it for no one");
  assert.match(part, /const exists = \(\) => savedHas\(secrets\(\), s\(\)\.name\) && !refused\(\)\.missing\.has\(s\(\)\.name\);/);
  assert.match(part, /const names = createMemo\(\(\) => offeredSaved\(secrets\(\), refused\(\), s\(\)\.name(, s\(\)\.kind)?\)\);/);
  assert.match(part, /const at = createMemo\(\(\): ReachAt => reachAtOf\(target\(\), reach\(\), nameOf, s\(\)\.name\)\);/);
  // The composer told of a blocked part: each place's hold counted, let go on a swap in place and when gone.
  assert.match(part, /const blockedAsks = keyHolds\(\);/);
  assert.match(part, /export const secretAskBlocked = \(ask: string\): boolean => blockedAsks\.has\(ask\);/);
  assert.match(part, /onCleanup\(letGo\);\s*createEffect\(\s*\(\) => \(blocked\(\) \? askId\(\) : ""\),\s*\(a\) => \{\s*letGo\(\);\s*if \(a\) unblock = blockedAsks\.claim\(a\);/);
  assert.doesNotMatch(part, /blockedAsks\.(add|delete)\(/, "never cleared for another place drawing the same ask");
  // Minor 4: a name refused as no longer saved is weighed again on any answer taken for this part since the refusal.
  assert.match(part, /createEffect\(partData, \(d\) => \{\s*if \(!d \|\| saidBefore\.includes\(d\)\) return;\s*const was = untrack\(refused\);\s*const now = reconcileMissing\(was, d\);\s*if \(now !== was\) setRefused\(now\);/);
  assert.match(part, /saidBefore = \[untrack\(partData\), partSecretsNow\(ask, part\)\];\s*setRefused\(\(was\) => \(\{ \.\.\.was, missing: new Set\(\[\.\.\.was\.missing, name\]\) \}\)\);/, "what was said before the refusal never clears it");
  // Minor 1: the asked name blocked: no second line in the bar.
  assert.match(part, /if \(r\.block && name === s\(\)\.name\) return;\s*(?:\/\/[^\n]*\n\s*)?setErr\(got\.why \? "The login was not replaced\. Try again\." : r\.words\);/);
  // Minor 2: the words held before the answer is taken back, cleared if it is not.
  assert.match(part, /wordsBack = lastWords \|\| str\(value\(\)\.text\);\s*const a = await send\("ask\.take_back"/);
  assert.match(part, /if \(!a\.ok\) \{\s*wordsBack = "";/);
  // Minor 4: the handed-over words are taken off on every look, and never given to a part with no field.
  assert.match(part, /moved\.delete\(askId\(\)\);\s*if \(text === undefined \|\| gone \|\| untrack\(sealed\) \|\| untrack\(blocked\)/);
  assert.match(src("thread/Composer.tsx"), /if \(!a \|\| secretAskBlocked\(str\(a\.id\)\)\) return;\s*handOverToAsk/);
  // Minors: the name in the code face in "Replace NAME?" and the primary; a value that is not "given" is not "Using saved".
  assert.match(part, /said=\{`Replace \$\{marked\(0, s\(\)\.name\)\}\?`\} draw=\{\[code\]\}/);
  assert.match(part, /<span class="um-secret-use">\{`Use \$\{titleOf\(picked\(\)\)\}`\}<\/span>/);
  assert.match(part, /<Show when=\{str\(value\(\)\.kind\) === "given"\} fallback=\{doneLine\("Answered"\)\}>/);
  assert.equal(W.secretDoneWords({ spec: { kind: "secret", name: "n" }, answer: { value: { kind: "yes" } } }), "Answered");
  assert.match(part, /if \(n === nameNow\) return;\s*nameNow = n;\s*field\?\.clear\(false\);/, "rewritten under another name, the field is emptied");
  assert.match(src("asks/AskView.tsx"), /focusSecretIn\(/, "A on the ask's page focuses, never sends a secret");
  // The device: kept off it, and not drawn (Open point 20).
  assert.match(asEnglish(readFileSync(resolve(HERE, "../../sync/src/predict.ts"), "utf8")), /if \(keepsSecret\(ask, a\)(?: \|\| leasesSecret\(ask, a(?:, vaultLocked\(ctx\))?\))?\) return \[\];/);
});

// ---- A login the Vault password locks, replaced with it (`vault.replace_secret_for_ask`) ----

test("Replace takes the Vault password for a login over a locked login alone: its owner's, on a hub that takes it", () => {
  const part = src("asks/SecretPart.tsx");
  assert.match(part, /const overLogin = \(\) => s\(\)\.kind === "password" && exists\(\) && secrets\(\)\.some\(\(x\) => x\.name === s\(\)\.name && x\.kind === "password"\);/);
  assert.match(part, /const asksPassword = createMemo\(\(\) => overLogin\(\) && vaultLockOn\(\) && askReplaceUnlockOffered\(\) && owner\(\)\);/);
  assert.match(src("settings/vaultLock.ts"), /export const askReplaceUnlockOffered = \(\): boolean => hasFeature\("vault_ask_replace_unlock"\);/, "never sent to a hub from before it");
  // Drawn as every other place the password is typed, and only then; else Replace is as it was.
  assert.match(part, /<Show when=\{asksPassword\(\)\}>\s*<ProofField id=\{`\$\{id\}-p`\} busy=\{busy\(\)\} why=\{proofWhy\(\)\}/);
  assert.match(part, /when=\{asksPassword\(\)\}\s*fallback=\{\s*<button type="button" class="u-btn danger" aria-busy=\{busy\(\) \? "true" : undefined\} aria-disabled=\{busy\(\) \? "true" : undefined\} onClick=\{replaceNow\}>/);
  assert.match(part, /aria-disabled=\{busy\(\) \|\| !proofFilled\(\) \? "true" : undefined\} onClick=\{replaceNow\}/);
});

test("the password goes with the login once, is emptied as it goes, and never waits for a line", () => {
  const part = src("asks/SecretPart.tsx");
  const now = part.slice(part.indexOf("const replaceNow = () => {"), part.indexOf("const keepSaved = () => {"));
  const at = (what) => {
    const i = now.indexOf(what);
    assert.ok(i >= 0, what);
    return i;
  };
  assert.ok(at("if (locked && !lineUp()) return void setProofWhy(noLine());") < at("proof?.wipe();"), "the line down, what was typed stays and nothing goes");
  assert.ok(at("proof?.wipe();") < at("void keep("), "emptied before it is sent");
  assert.match(part, /const shutReplace = \(\) => \{\s*proof\?\.wipe\(\);\s*proof = undefined;/, "emptied as the question closes, however it does");
  assert.match(part, /onClose=\{leave\}\s*onAway=\{away\}\s*canDrag=\{\(\) => !waits\(\)\}\s*canClose=\{\(\) => !waits\(\)\}/, "no Close is drawn while it would do nothing");
  assert.match(part, /const away = \(\) => \{\s*if \(!waits\(\)\) left = true;\s*shutReplace\(\);\s*\};/);
  assert.match(part, /onPark\(useParked\(\), \(\) => away\(\)\);/, "and as its thread goes out of sight");
  // Not it, too many, or the line lost: said under the field, the question up and the login as typed. It is emptied after.
  const keep = part.slice(part.indexOf("const keep = async"), part.indexOf("const sayWhy = "));
  assert.match(keep, /if \(!got\.ok && got\.why && untrack\(replacing\)\) \{[^{}]*if \(!untrack\(asksPassword\)\) \{\s*shutReplace\(\);\s*return void setErr\("The login was not replaced\. Try again\."\);\s*\}\s*setProofWhy\(got\.why\);\s*return void proof\?\.focus\(\);\s*\}\s*shutReplace\(\);\s*if \(got\.ok\) \{\s*field\?\.clear\(false\);/, "and on the part, the question closed, where its field went meanwhile");
  assert.doesNotMatch(keep, /setErr\(got\.why(?: \|\||\))/, "why the Vault password was refused is said under its own field alone, never beside the login's");
  // What cannot be undone is read out as the question opens, though the focus starts past it.
  assert.match(part, /describedBy=\{`\$\{id\}-rl`\}/);
  assert.match(part, /<p id=\{`\$\{id\}-rl`\}>\{SAY\.replaceLead\}<\/p>/);
  assert.match(src("kit/Sheet.tsx"), /aria-describedby=\{props\.describedBy\}\s*ref=/);
  // Turned off meanwhile, there is nothing to type: the same answer goes as any other.
  assert.match(keep, /if \(!got\.ok && got\.off && untrack\(replacing\)\) return keep\(v\);/, "never once the question was left");
  // The line is looked at again once what comes before it is answered.
  assert.match(keep, /if \(!\(await readied\(GIVEN\)\)\) return;[^;]*if \(how && \(left \|\| !lineUp\(\)\)\) \{\s*setBusy\(false\);/);
  assert.match(keep, /if \(!untrack\(replacing\) \|\| !untrack\(asksPassword\)\) \{\s*shutReplace\(\);\s*return void setErr\(no\);\s*\}\s*setProofWhy\(no\);/, "with no field to say it under, it is said on the part");
  // While the hub has it, the question waits; the line gone, it can be left, and is never said to have kept the saved one.
  assert.match(part, /const waits = \(\) => busy\(\) && status\(\)\?\.line === "open";/);
  assert.match(part, /const leave = \(\) => \{\s*if \(waits\(\)\) return;\s*away\(\);/);
  assert.match(part, /const keepSaved = \(\) => \{\s*if \(!busy\(\)\) leave\(\);\s*\};/);
  assert.match(part, /um-secret-keep" aria-disabled=\{busy\(\) \? "true" : undefined\} onClick=\{keepSaved\}/);
  // Never put in a signal, nor logged.
  assert.doesNotMatch(part, /set[A-Z]\w*\(how\b|console\./);
});

test("the words of the Vault password's Replace are in every language", () => {
  for (const [lang, words] of [["en", "Unlock & Replace"], ["zh-CN", "解锁并替换"], ["zh-TW", "解鎖並取代"]]) {
    assert.ok(readFileSync(resolve(SRC, `i18n/catalogs/${lang}/asks.ts`), "utf8").includes(`"secret.unlockReplace": "${words}"`), lang);
  }
});

test("the legacy notice is gone, and the part takes its place", () => {
  assert.equal(existsSync(resolve(HERE, "secret-ask-legacy.test.mjs")), false);
  const card = src("asks/AskCard.tsx");
  assert.doesNotMatch(card, /SecretNotice|Secrets can't be added here yet/);
  assert.doesNotMatch(card, /askRow\(\) \?\? \{ id: props\.ask \}/, "no unreachable branch with a hard-coded live");
  assert.match(card, /<SecretPart ask=\{props\.askRow \?\? \{ id: props\.ask \}\} part=\{props\.part\} inline heading="h4"/);
  const comp = src("thread/Composer.tsx");
  // `going`: the words as they would go, each long paste's in place of its chip, so a secret inside one is read too.
  assert.match(comp, /const going = expanded\.text;/);
  assert.match(comp, /guardSecretWords\(props\.thread, going, !!openSecretAsk\(\)\)/);
  // P1-3: words that look like a secret are never kept as a draft while a secret ask is open, and a held send clears it.
  // Read with each long paste's words in place of its chip, and its pastes kept off the device with it.
  assert.match(comp, /const held = secretLooking\(words\);[\s\S]{0,600}?keepDraft\(shownKey, held \? "" : words\);\s*if \(held\) clearPastes\(shownKey\);/);
  assert.match(comp, /const secretLooking = \(words: string\) => !!props\.thread && !!openSecretAsk\(\) && looksSecret\(withoutVaultChips\(wordsExpanded\(words, shownKey\)\)\);/);
  assert.match(comp, /guardSecretWords\(props\.thread, going, !!openSecretAsk\(\)\)\) \{\s*\/\/[^\n]*\n\s*keepDraft\(shownKey, ""\);\s*clearPastes\(shownKey\);/);
  // openSecretAsk is declared before keepTyped reads it (no use before its declaration as the composer starts).
  assert.ok(comp.indexOf("const openSecretAsk") < comp.indexOf("const keepTyped"));
  // P2-7: the composer is emptied only once the words went somewhere: the card's field, or the ask's page in memory.
  assert.match(comp, /if \(props\.thread && fillSecretInThread\(props\.thread, words\)\) return empty\(\);\s*const a = openSecretAsk\(\);\s*\/\/[^\n]*\n\s*if \(!a \|\| secretAskBlocked\(str\(a\.id\)\)\) return;\s*handOverToAsk\(str\(a\.id\), words\);/);
  const cg = src("thread/SecretComposerGuard.tsx");
  assert.match(cg, /onCleanup\(\(\) => calmSecretGuard\(props\.thread\)\)/, "no stale guard after the thread closes");
  assert.equal(W.LOOKS_IN_THREAD(), "This looks like a secret. Words are kept with the thread.");
  assert.match(cg, /<p>\{LOOKS_IN_THREAD\(\)\}<\/p>/);
  assert.match(src("main.tsx"), /import "\.\/design\/secret\.css";/);
});

test("secret.css: tokens alone, nothing animates, targets of 44 for a finger, the field's own type on the phone", () => {
  const css = src("design/secret.css");
  assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|rgb\(|hsl\(/i, "no colour of its own");
  assert.doesNotMatch(css, /transition|animation|@keyframes/, "nothing animates");
  // The kit's tokens, this file's own, the page's gutter (`--phx`, as the page's own bar uses it), an icon's small cut.
  for (const m of css.matchAll(/var\((--[a-z0-9-]+)/g)) assert.ok(m[1].startsWith("--u-") || m[1].startsWith("--um-secret-") || m[1] === "--phx" || m[1] === "--ic-w-s", `token ${m[1]}`);
  assert.match(css, /@media \(pointer: coarse\)[\s\S]*min-height: 44px/);
  assert.doesNotMatch(css, /font-size: 16px/, "the field keeps its own type on the phone");
  // P2-4 + the visual audit: sticky only as the page's one bar, and never on the phone (it would cover the field).
  assert.match(css, /\.bd \.akv \.um-secret-stick > \.um-secret-bar \{\s*position: sticky;/);
  assert.match(css, /\.bd \.phn \.akv \.um-secret-stick > \.um-secret-bar \{\s*position: static;/);
  assert.doesNotMatch(css, /\.bd \.akv \.um-secret-bar \{\s*position: sticky/, "never every bar on the page");
  // Why an answer was not taken, and what a press still needs: over the buttons on the ask's own page, as the page's own
  // bar says it; on a card in a thread they stay under them.
  assert.match(css, /\.bd \.akv \.um-secret-wrap:not\(\.um-secret-inl\) > \.um-secret-bar > :is\(\.um-secret-err, \.um-secret-why\) \{\s*justify-self: center;\s*max-width: 100%;\s*overflow-wrap: anywhere;\s*\}/);
  assert.match(css, /\.bd \.akv \.um-secret-wrap:not\(\.um-secret-inl\) > \.um-secret-bar > \.um-secret-acts:first-child ~ :is\(\.um-secret-err, \.um-secret-why\) \{\s*order: -1;/);
  // Both at once: the refusal first, the hint beside the button. The same weight as the rule above, so it comes after it.
  assert.match(css, /~ :is\(\.um-secret-err, \.um-secret-why\) \{\s*order: -1;\s*\}[\s\S]*\n\.bd \.akv \.um-secret-wrap:not\(\.um-secret-inl\) > \.um-secret-bar > \.um-secret-acts:first-child ~ \.um-secret-err \{\s*order: -2;/);
  // A refusal is drawn as the page's own (`.ask-err`): the same type, its mark on the first line. What a press needs is quiet.
  assert.match(css, /\n\.um-secret-err \{\s*display: flex;\s*align-items: flex-start;[^}]*color: var\(--u-fault\);\s*font: var\(--u-t-ui\);/);
  assert.match(css, /\n\.um-secret-err > \.u-ic \{[^}]*width: 14px;\s*height: 14px;\s*margin-top: 2px;\s*stroke-width: var\(--ic-w-s, 2\.25\);/);
  assert.match(css, /\n\.um-secret-err > span \{[^}]*text-wrap: pretty;/, "no last word of a refusal alone on its line");
  assert.match(css, /\n\.um-secret-wf > textarea\.u-input \{\s*display: block;/, "no line box under the field: one gap down the words bar");
  assert.match(css, /\n\.um-secret-why,[^{}]*\{\s*margin: 0;\s*color: var\(--u-text-2\);\s*font: var\(--u-t-small\);/);
  // One line for every bar, always there for a screen reader, its mark only with its words.
  const part = src("asks/SecretPart.tsx");
  assert.equal(part.match(/class="um-secret-err"/g).length, 1, "one refusal line, shared by the bars");
  assert.match(part, /<p class="um-secret-err" role="alert" hidden=\{!err\(\)\}>\s*<Show when=\{err\(\)\}>\s*<Ic i="i-fault" class="u-ic" \/>\s*<span>\{err\(\)\}<\/span>/);
  const bar = (name) => part.slice(part.indexOf(`const ${name} = () => (`)).split("\n  );\n")[0];
  for (const name of ["openBar", "blockedBar", "wordsBar"]) assert.equal(bar(name).match(/\{errLine\(\)\}/g)?.length, 1, `${name} says why`);
  // In words: after what is kept of them, before the buttons, never between "Send answer" and "Answer with a secret".
  assert.match(bar("wordsBar"), /class="um-secret-alw"[^>]*>[^<{]*<\/p>\s*\{errLine\(\)\}\s*<div class="um-secret-acts"/);
  assert.match(src("asks/SecretPart.tsx"), /onFilled=\{\(full\) => \{\s*(?:\/\/[^\n]*\s*)*setErr\(""\);/, "a typed field edited lets go of what was said of it");
  assert.match(css, /\.um-secret-bar \.um-secret-done:focus-visible \{\s*outline: 0;/, "no ring on the receipt: one class above the kit's ring");
  // The ask page's gutter at tablet widths, centred past 752px: ask-view.css's 752px column 16px in each side, the
  // one rule that holds it (asks-focus.css's end padding under it was dead and is gone; #32068 N4).
  const view = src("asks/ask-view.css");
  assert.match(view, /\.bd \.app\.r27:not\(\.phn\)>\.main\.akv:is\(\[data-ask\],\[data-notice\]\)\{padding-inline:0\}/, "the pane leaves the gutters to its rows");
  assert.match(view, /\.bd \.app\.r27:not\(\.phn\)>\.main\.akv:is\(\[data-ask\],\[data-notice\]\)>:is\(\.akv-nav,\.sy-off,\.akv-ld,\.akv-nf\),[^{}]*>\.akv-a>:not\(:is\(\.akb,\.akn-foot\)\)\{box-sizing:border-box;width:calc\(100% - 32px\);max-width:752px;margin-inline:auto\}/, "its column 752px at most, centred");
  assert.doesNotMatch(src("design/asks-focus.css"), /\.main\.akv\{[^}]*padding-(?:right|inline(?:-end)?)\s*:/, "no end padding for every `.main.akv`: ask-view.css's is the one");
  // A notice's own page is named in the same rule (`data-notice`, NoticeView.tsx): one column for both, none of its own.
  assert.match(src("asks/NoticeView.tsx"), /class="main nar akv akn-focus" data-notice=\{props\.id\}/);
  assert.doesNotMatch(src("design/asks-focus.css"), /\.akn-focus\{[^}]*padding-inline/, "no gutter of the notice page's own");
  for (const f of ["asks/SecretPart.tsx", "kit/SealedSecretField.tsx", "thread/SecretComposerGuard.tsx"]) assert.doesNotMatch(src(f), /style=\{/, `${f}: no inline style`);
});
