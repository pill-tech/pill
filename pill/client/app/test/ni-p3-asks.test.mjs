// NI-P3, Typed Inbox pre-flight and secret lease parts (waves/active #32318, Lane A): the parts' pure rules and their
// wiring. An outward draft's reading, its edit and the `ask.edit` patch it sends (only what changed; attachments taken
// off by their 0-based place, in range, each once); a pre-flight approval's facts, signing order and ledger (balanced,
// or a fault where its debits and credits differ); a secret lease's phase from the hub's fields and the clock (locked
// unless an unlock with an end is still open), and that no secret value is ever read. Then the guards: no row's tick,
// no quick take, no sweep, no recommendation ever answers one of the three; their vault commands never go to the
// outbox; a secret lease's answer is never drawn ahead of the hub. No page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
/** A file's source without its comments. */
const code = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");

const O = await load("asks/outwardDraft");
const OL = await load("asks/outwardDraftLegacy");
const P = await load("asks/preflightApproval");
const PW = await load("asks/preflightRow");
const L = await load("asks/secretLease");
const Q = await load("asks/quick");
const R = await load("asks/rowAnswer");
const D = await load("../../sync/src/disk");
const PR = await load("../../sync/src/predict");

const NOW = 1_800_000_000_000;
const NEVER = "sk_live_NEVER_SHOWN_4242";

const EMAIL = {
  kind: "outward_draft",
  to: ["dana@northfield.example", " ops@northfield.example "],
  cc: [],
  subject: "Q4 renewal",
  body: "Hi Dana,\r\n\r\nAttached.",
  attachments: [
    { name: "Order form.pdf", deliverable: "dlv_1", media_type: "application/pdf", size: 248_120 },
    { name: "usage.csv", attachment: "att_1", size: 18_400 },
    { name: "notes.txt", attachment: "att_2" },
  ],
};
const ask = (spec, extra = {}) => ({ id: "ask_1", state: "open", parts: [{ id: "p1", spec, ...extra }] });

// ── the outward draft ──────────────────────────────────────────────────────────────────────────────────────────

test("an outward draft reads as email by default, its recipients trimmed, its body's line breaks kept", () => {
  const d = O.readOutwardDraft(EMAIL);
  assert.equal(d.channel, "email");
  assert.deepEqual(d.to, ["dana@northfield.example", "ops@northfield.example"]);
  assert.equal(d.body, "Hi Dana,\n\nAttached.");
  assert.equal(d.attachments.length, 3);
  assert.equal(d.attachments[0].deliverable, "dlv_1");
  assert.equal(O.readOutwardDraft({ ...EMAIL, channel: "calendar_invite" }).channel, "calendar_invite");
  assert.equal(O.readOutwardDraft({ ...EMAIL, channel: "fax" }).channel, "email", "an unknown channel is email");
  assert.equal(O.readOutwardDraft(EMAIL, { edited_by_member: true }).editedByMember, true);
  assert.equal(O.sendLabel("calendar_invite"), "Send invite");
  assert.equal(O.draftHeading("message"), "Send this message?");
});

test("an edit's patch carries only what changed, and nothing when nothing did", () => {
  const d = O.readOutwardDraft(EMAIL);
  const e = O.editOf(d);
  assert.equal(O.draftPatch(d, e), null);
  assert.equal(O.editDirty(d, e), false);
  assert.deepEqual(O.draftPatch(d, { ...e, subject: "  Q4 renewal: signed  " }), { kind: "outward_draft", subject: "Q4 renewal: signed" });
  assert.deepEqual(O.draftPatch(d, { ...e, to: [...e.to, "lee@northfield.example"] }), { kind: "outward_draft", to: ["dana@northfield.example", "ops@northfield.example", "lee@northfield.example"] });
  assert.deepEqual(O.draftPatch(d, { ...e, body: "Hi." }), { kind: "outward_draft", body: "Hi." });
  assert.equal(O.draftPatch(d, { ...e, subject: "Q4 renewal " }), null, "trailing space alone is no change");
});

test("attachments are removed by their 0-based place: in range, each once, in order, never an id", () => {
  const d = O.readOutwardDraft(EMAIL);
  const e = O.editOf(d);
  assert.deepEqual(O.draftPatch(d, { ...e, removed: [2, 0, 2, 7, -1, 1.5] }), { kind: "outward_draft", remove_attachments: [0, 2] });
  assert.equal(O.draftPatch(d, { ...e, removed: [9] }), null, "out of range removes nothing");
  const p = O.draftPatch(d, { ...e, removed: [1] });
  assert.ok(!JSON.stringify(p).includes("att_1") && !JSON.stringify(p).includes("dlv_1"), "no attachment or Deliverable id is ever sent");
});

test("recipients typed are split, trimmed and kept once, whatever their case", () => {
  assert.deepEqual(O.splitRecipients("a@x.io, b@x.io;c@x.io\nA@X.io"), ["a@x.io", "b@x.io", "c@x.io"]);
  assert.deepEqual(O.addRecipients(["a@x.io"], "A@x.io, d@x.io"), ["a@x.io", "d@x.io"]);
  assert.equal(O.addRecipients([], Array.from({ length: 40 }, (_, i) => `r${i}@x.io`).join(",")).length, 32);
});

test("an edit says why it cannot go, in a few words, by the record's own bounds", () => {
  const e = O.editOf(O.readOutwardDraft(EMAIL));
  assert.equal(O.editFault(e), "");
  assert.equal(O.editFault({ ...e, to: [] }), "Add a recipient");
  assert.equal(O.editFault({ ...e, subject: "  " }), "Add a subject");
  assert.equal(O.editFault({ ...e, subject: "x".repeat(301) }), "Subject over 300 characters");
  assert.equal(O.editFault({ ...e, subject: "two\nlines" }), "Subject on one line");
  assert.equal(O.editFault({ ...e, body: " " }), "Add a message");
  assert.equal(O.editFault({ ...e, body: "x".repeat(64_001) }), "Message too long");
  assert.equal(O.editFault({ ...e, cc: Array.from({ length: 33 }, (_, i) => `c${i}@x.io`) }), "At most 32 recipients");
});

test("a settled draft reads as its outward action went, never Sent on the yes alone; sizes read short", () => {
  const yes = { value: { kind: "yes" } };
  const used = { ...yes, used: 1_900_000_000_000 };
  const word = (answer, action) => {
    const d = O.draftDone({ answer }, action);
    return [d.word, d.tone, d.logged];
  };
  assert.deepEqual(word(used, { status: "resolved", summary: "Q4" }), ["Sent", "ok", true]);
  assert.deepEqual(word(used, { status: "open", summary: "Q4" }), ["Sending", "wait", false]);
  assert.deepEqual(word(used, { status: "cancelled", summary: "Not sent: 550 mailbox unavailable" }), ["Not sent", "no", false]);
  assert.deepEqual(word(used, { status: "cancelled", summary: "Not confirmed: the server gave no answer" }), ["Not confirmed", "no", false]);
  // The yes unused, or its action not read yet: approved is all that is known. An action marked done by hand is no send.
  for (const [a, act] of [[yes], [yes, { status: "open" }], [yes, { status: "resolved" }], [used], [used, null], [{ ...yes, used: null }]]) assert.deepEqual(word(a, act), ["Approved", "wait", false]);
  assert.deepEqual(word({ value: { kind: "no" } }), ["Not sent", "no", false]);
  assert.deepEqual(word({ ...yes, lapsed: "the thread was removed" }), ["Not sent", "no", false]);
  assert.deepEqual(word({ value: { kind: "text", text: "later" } }), ["Answered in words", "no", false]);
  assert.equal(O.sizeWords(840), "840 B");
  assert.equal(O.sizeWords(18_400), "18 KB");
  assert.equal(O.sizeWords(3_400_000), "3.4 MB");
  assert.equal(O.sizeWords(null), "");
});

// ── the pre-flight approval ────────────────────────────────────────────────────────────────────────────────────

const JOURNAL = (credit) => ({
  kind: "preflight_approval",
  category: "finance",
  action: "Post journal entry",
  target: "JE-1214",
  undo: "Reverse it",
  line_items: [
    { description: "Hosting", account: "6100", debit: 184_250 },
    { description: "Contractors", account: "6200", debit: 420_000 },
    { description: "Accruals", account: "2100", credit },
  ],
  totals: { currency: "eur", debit_total: 604_250, credit_total: credit },
});

test("a pre-flight approval reads its category (a change by default), its labels and its bounded lists", () => {
  const p = P.readPreflight({ kind: "preflight_approval", action: "Rotate", target: "db", undo: "Restore", category: "teleport" });
  assert.equal(p.category, "mutation");
  assert.equal(p.approveLabel, "Approve");
  assert.equal(p.declineLabel, "Decline");
  assert.equal(P.categoryWord("pull_request"), "Pull request");
  const many = P.readPreflight({ chips: Array.from({ length: 20 }, (_, i) => ({ label: `c${i}` })), deliverables: [{ deliverable: "dlv_1" }, { deliverable: "bad id!" }] });
  assert.equal(many.chips.length, 12);
  assert.deepEqual(many.deliverables.map((d) => d.deliverable), ["dlv_1"], "a Deliverable id the record never minted is dropped");
  assert.equal(P.readPreflight({ facts: [{ label: "A", value: "ctl\u0007char" }] }).facts[0].value, "ctl char");
});

test("signers read in the order they sign, those with none last as listed", () => {
  const p = P.readPreflight({ signers: [{ name: "C" }, { name: "B", order: 2 }, { name: "A", order: 1 }, { name: "D" }] });
  assert.deepEqual(p.signers.map((s) => s.name), ["A", "B", "C", "D"]);
  assert.deepEqual(P.signerWord("signed"), { word: "Signed", tone: "ok" });
  assert.deepEqual(P.signerWord("declined"), { word: "Declined", tone: "fault" });
});

test("a ledger balances when its debits equal its credits, and says by how much when they do not", () => {
  const ok = P.balanceOf(P.readPreflight(JOURNAL(604_250)));
  assert.deepEqual(ok, { debit: 604_250, credit: 604_250, balanced: true, diff: 0, totalsDiffer: false });
  const off = P.balanceOf(P.readPreflight(JOURNAL(600_000)));
  assert.equal(off.balanced, false);
  assert.equal(off.diff, 4_250);
  // With no totals stated, the lines' own sums.
  const summed = P.balanceOf(P.readPreflight({ ...JOURNAL(600_000), totals: { currency: "EUR" } }));
  assert.deepEqual([summed.debit, summed.credit, summed.balanced], [604_250, 600_000, false]);
  assert.equal(P.balanceFault(off, "EUR").startsWith("Out of balance"), true);
  assert.equal(P.balanceFault(ok, "EUR"), "");
  // An invoice (amounts, no debit or credit) is no ledger at all.
  assert.equal(P.balanceOf(P.readPreflight({ line_items: [{ description: "Server", amount: 21_800 }], totals: { currency: "EUR", total: 21_800 } })), null);
  assert.equal(P.readPreflight(JOURNAL(1)).totals.currency, "EUR");
  assert.match(P.money(604_250, "EUR"), /6.?042.50/);
});

test("a pre-flight row names what is reviewed, and a settled one what was decided", () => {
  assert.equal(PW.preflightRowWords({ category: "signature" }), "Review to sign");
  assert.equal(PW.preflightRowWords({ category: "finance" }), "Review payment");
  assert.equal(PW.preflightRowWords({ category: "deploy" }), "Review deploy");
  assert.equal(PW.preflightRowWords({ category: "pull_request" }), "Review pull request");
  assert.equal(PW.preflightRowWords({}), "Review change");
  assert.deepEqual(P.preflightDone({ answer: { value: { kind: "no" } } }, { category: "finance" }), { word: "Declined", no: true });
  assert.deepEqual(P.preflightDone({ answer: { value: { kind: "yes" } } }, { category: "signature" }), { word: "Approved to sign", no: false });
});

// ── the secret lease ───────────────────────────────────────────────────────────────────────────────────────────

const LEASE = (extra = {}) => ({
  kind: "secret_lease",
  vault_integration: "Bitwarden",
  item_name: "Cloudflare API token",
  target_host: "api.cloudflare.com",
  ttl_secs: 900,
  why: "Rotate DNS",
  env: "CLOUDFLARE_API_TOKEN",
  secret: NEVER,
  value: NEVER,
  password: NEVER,
  ...extra,
});

test("a secret lease reads names, places and times alone: never a value, whatever field carries one", () => {
  const l = L.readSecretLease(LEASE({ item_ref: "Infra/Cloudflare" }));
  assert.ok(!JSON.stringify(l).includes(NEVER));
  assert.equal(l.itemName, "Cloudflare API token");
  assert.equal(l.env, "CLOUDFLARE_API_TOKEN");
  assert.equal(L.readSecretLease(LEASE({ env: "not a name" })).env, "");
  assert.equal(L.readSecretLease(LEASE({ ttl_secs: 999_999 })).ttlSecs, 86_400);
  assert.equal(L.leaseIdOf("slse_01MA7Q2DJ814T25XWYC7C3DDYM"), "slse_01MA7Q2DJ814T25XWYC7C3DDYM");
  assert.equal(L.leaseIdOf("slse_nope"), "");
});

test("a lease stands locked until an unlock with an end is open; approvable only then", () => {
  const phase = (extra, answer, now = NOW) => L.leasePhase(L.readSecretLease(LEASE(extra)), answer, now);
  assert.equal(phase({}), "locked", "no state said yet: locked");
  assert.equal(phase({ vault_state: "locked" }), "locked");
  assert.equal(phase({ vault_state: "unlocked" }), "locked", "an unlock with no end is not trusted");
  assert.equal(phase({ vault_state: "unlocked", vault_unlocked_until: NOW - 1 }), "locked", "an unlock that ran out locks again");
  assert.equal(phase({ vault_state: "unlocked", vault_unlocked_until: NOW + 60_000 }), "unlocked");
  assert.equal(phase({ vault_state: "unlocking" }), "unlocking");
  assert.equal(phase({ vault_state: "error" }), "error");
  // As the record stamps every lease from the start (NI-P3-C): locked, its lease pending. Pending is never issuing
  // until the member said yes: the unlock is still offered.
  assert.equal(phase({ vault_state: "locked", lease_status: "pending" }), "locked");
  assert.equal(phase({ vault_state: "unlocked", vault_unlocked_until: NOW + 60_000, lease_status: "pending" }), "unlocked");
  assert.ok(L.canApprove("unlocked"));
  for (const p of ["locked", "unlocking", "error", "pending", "active", "expired", "denied"]) assert.ok(!L.canApprove(p), p);
});

test("an answered lease reads issuing, active until it runs out, then used, expired, revoked or denied", () => {
  const phase = (extra, answer, now = NOW) => L.leasePhase(L.readSecretLease(LEASE(extra)), answer, now);
  const yes = { value: { kind: "yes" } };
  assert.equal(phase({}, yes), "pending");
  assert.equal(phase({ lease_status: "pending" }, yes), "pending");
  assert.equal(phase({ lease_status: "denied" }, { value: { kind: "no" } }), "denied");
  assert.equal(phase({}, { value: { kind: "no" } }), "denied");
  assert.equal(phase({ lease_status: "active", lease_expires_at: NOW + 60_000 }, yes), "active");
  assert.equal(phase({ lease_status: "active", lease_expires_at: NOW }, yes), "expired");
  for (const s of ["used", "expired", "revoked", "denied"]) assert.equal(phase({ lease_status: s }, yes), s);
  assert.ok(L.settledPhase("revoked") && !L.settledPhase("active"));
  assert.equal(L.leaseDoneLine({ spec: LEASE({ lease_status: "revoked" }), answer: yes }, NOW), "Revoked");
});

test("a lease's length and its unlock read short, naming how this device proves its owner", () => {
  assert.equal(L.ttlWords(45), "45 s");
  assert.equal(L.ttlWords(900), "15 min");
  assert.equal(L.ttlWords(3600), "1 h");
  assert.equal(L.ttlWords(5400), "1 h 30 min");
  // To the nearest minute, never 60 of them (M5).
  assert.equal(L.ttlWords(3599), "1 h");
  assert.equal(L.ttlWords(7199), "2 h");
  assert.equal(L.ttlWords(3570), "1 h");
  assert.equal(L.ttlWords(3540), "59 min");
  assert.equal(L.unlockLabel({ via: "biometric", name: "Face ID" }), "Unlock with Face ID");
  assert.equal(L.unlockLabel({ via: "biometric", name: "Biometrics" }), "Unlock with biometrics");
  assert.equal(L.unlockLabel({ via: "passcode" }), "Unlock with passcode");
  assert.equal(L.unlockLabel({ via: "session" }), "Unlock");
  assert.equal(L.unlockLabel({ via: "checking" }), "Unlock");
  assert.equal(L.leaseHeading({ itemName: "Cloudflare API token" }), "Lease Cloudflare API token?");
  // `verified_via` as the hub takes it (face_id, touch_id, biometrics, passkey, device_passcode, password); none for a
  // browser (Pill keeps no passkey to check, Review 1 P1-A).
  // no way of this device's own.
  assert.equal(L.verifiedVia({ via: "biometric", name: "Face ID" }), "face_id");
  assert.equal(L.verifiedVia({ via: "biometric", name: "Touch ID" }), "touch_id");
  assert.equal(L.verifiedVia({ via: "biometric", name: "Biometrics" }), "biometrics");
  assert.equal(L.verifiedVia({ via: "passcode" }), "device_passcode");
  assert.equal(L.verifiedVia({ via: "session" }), undefined);
  assert.equal(L.verifiedVia({ via: "checking" }), undefined);
});

test("NI-W4: the vault is unlocked per lease with its own credential, named by the vault, and locks again after", () => {
  assert.equal(L.NOT_OFFERED(), "Cannot unlock yet");
  assert.equal(L.credentialWord("bitwarden"), "Master password");
  assert.deepEqual(["bitwarden", "OPENBAO", "keeper"].map(L.vaultName), ["Bitwarden", "OpenBao", "keeper"], "a vault by its own name");
  assert.equal(L.credentialWord("Bitwarden"), "Master password");
  assert.equal(L.credentialWord("openbao"), "Unlock token");
  assert.equal(L.credentialWord(" OpenBao "), "Unlock token");
  assert.equal(L.credentialWord(""), "Master password");
  // Anything typed goes, spaces and all (never trimmed); nothing typed, or more than the field takes, does not.
  assert.ok(L.credentialReady(" a b "));
  assert.ok(!L.credentialReady(""));
  assert.ok(!L.credentialReady("x".repeat(L.CREDENTIAL_MAX + 1)));
  assert.equal(L.AUTO_LOCK(), "Auto-locks after approval");
  assert.equal(L.verifierChip({ via: "biometric", name: "Face ID" }), "Face ID");
  assert.equal(L.verifierChip({ via: "passcode" }), "Passcode");
  for (const via of ["session", "checking", "none"]) assert.equal(L.verifierChip({ via }), "", via);
  // Approved, the hub locks the vault as soon as the item is fetched: locked unless an unlock is still running.
  const read = (extra) => L.readSecretLease(LEASE(extra));
  assert.ok(L.vaultShut(read({ vault_state: "locked", lease_status: "active", lease_expires_at: NOW + 60_000 }), NOW));
  assert.ok(L.vaultShut(read({ vault_state: "unlocked", vault_unlocked_until: NOW - 1 }), NOW));
  assert.ok(L.vaultShut(read({}), NOW));
  assert.ok(!L.vaultShut(read({ vault_state: "unlocked", vault_unlocked_until: NOW + 1 }), NOW));
  // The phase reads the lease, never the vault, once answered: a locked vault keeps an active lease active.
  assert.equal(L.leasePhase(read({ vault_state: "locked", lease_id: "slse_01MA7Q2DJ814T25XWYC7C3DDYM", lease_status: "active", lease_expires_at: NOW + 60_000 }), { value: { kind: "yes" } }, NOW), "active");
});

test("NI-W4: the credential lives in the part's memory alone and goes in the unlock alone", () => {
  const c = code("asks/SecretLeasePart.tsx");
  assert.ok(!/localStorage|sessionStorage|indexedDB|IDBDatabase|history\.(push|replace)State|location\.(hash|search|href)\s*=|saveDraft|setDraft|console\./.test(c), "never stored, put in the address, a draft or a log");
  assert.match(c, /const \[cred, setCred\] = createSignal\("", \{ ownedWrite: true \}\)/, "in component state");
  assert.match(c, /onCleanup\(forget\)/, "emptied when the part goes");
  // Emptied at the press, before the device's prompt and the hub's answer, so a refusal leaves nothing either.
  const unlock = c.slice(c.indexOf("const unlock = async"), c.indexOf("const lock = async"));
  assert.ok(unlock.indexOf("forget();") > -1 && unlock.indexOf("forget();") < unlock.indexOf("promptOwner(") && unlock.indexOf("forget();") < unlock.indexOf("secretLeaseUnlock("), "emptied before anything is awaited");
  assert.match(unlock, /secretLeaseUnlock\(\{ ask: askId\(\), part: pid\(\), credential,/, "sent in the unlock");
  for (const call of ["secretLeaseLock(", "secretLeaseRevoke(", "answerOnce("]) {
    const at = c.indexOf(call);
    assert.ok(at > 0 && !/credential|cred\(\)/.test(c.slice(at, c.indexOf("\n", at))), `${call} never carries it`);
  }
  // The field: a password, never offered for saving, Enter unlocks, Show and Unlock inside the one container.
  assert.match(c, /type=\{reveal\(\) \? "text" : "password"\}/);
  assert.match(c, /autocomplete="off"/);
  assert.match(c, /if \(e\.key !== "Enter" \|\| isImeComposing\(e\)\) return;/);
  assert.match(c, /disabled=\{[^}]*!credentialReady\(cred\(\)\)\}/, "Unlock waits while the field is empty");
  // The api: the credential beside the ask and part, in the one command, which is never kept in the outbox.
  const api = source("settings/integrations/api.ts");
  assert.match(api, /export const secretLeaseUnlock = \(a: \{ ask: string; part: string; credential: string;/);
  assert.match(api, /"integration\.secret_lease_unlock", \{\s*ask: a\.ask,\s*part: a\.part,\s*credential: a\.credential,/);
  assert.ok(D.keptOffDevice("integration.secret_lease_unlock", { ask: "ask_1", part: "p1", credential: "hunter2" }), "never kept on the device");
  // Nothing of the vault on the session chrome: a vault is never on the chrome pill.
  assert.match(source("thread/liveSession.ts"), /vault_unlock/);
});

test("NI-W4: the credential's field keeps the gate: one tone-stepped container, pill controls, no border, ring or shadow", () => {
  const css = source("design/ni-p3-asks.css").replace(/\/\*[\s\S]*?\*\//g, "");
  const rule = (sel) => {
    const at = css.indexOf(`${sel} {`);
    assert.ok(at >= 0, sel);
    return css.slice(at, css.indexOf("}", at));
  };
  const box = rule(".nip-cred");
  assert.match(box, /border-radius: var\(--u-r-panel\)/);
  assert.match(box, /background: var\(--u-surf\)/);
  assert.match(rule(".nip-inl .nip-cred"), /--u-surf: var\(--u-control\)/, "one step up on a card");
  const field = rule(".nip-cred-in");
  assert.match(field, /border: 0/);
  assert.match(field, /background: transparent/);
  assert.match(field, /border-radius: var\(--u-r-pill\)/);
  for (const sel of [".nip-cred", ".nip-cred-hd", ".nip-cred-r", ".nip-cred-in"]) {
    const r = rule(sel);
    assert.ok(!/border:\s*1px|inset 0 0 0 1px|box-shadow:(?!\s*none\b)/.test(r), `${sel}: no border, ring or shadow`);
  }
  // The focus is one more tone of the text's own colour on the whole container, never a ring.
  const on = rule(".nip-cred:focus-within");
  assert.match(on, /background: color-mix\(in srgb, var\(--u-text\) var\(--nip-on\), var\(--u-surf\)\)/);
  assert.doesNotMatch(on, /outline|border|box-shadow/);
  assert.match(css, /@media \(pointer: coarse\)[\s\S]*\.nip-cred-in,\s*\.nip-cred-r > \.u-btn \{\s*height: 44px;/, "44px under a finger");
});

// ── never answered in passing ──────────────────────────────────────────────────────────────────────────────────

const KINDS = [
  ["outward_draft", EMAIL],
  ["preflight_approval", JOURNAL(604_250)],
  ["secret_lease", LEASE({ vault_state: "unlocked", vault_unlocked_until: NOW + 60_000 })],
];

test("no recommendation, quick take, A key or sweep ever answers one of the three", () => {
  for (const [kind, spec] of KINDS) {
    const a = ask(spec, { recommended: "yes" });
    assert.equal(Q.recommendationOf(a.parts[0]), null, kind);
    assert.equal(Q.quickPlan(a), null, kind);
    assert.equal(Q.approvablePart(a), null, kind);
    assert.equal(Q.recommended(a), null, kind);
    assert.equal(Q.batchAnswers(a, undefined), null, kind);
    assert.ok(Q.outsideOrDeleting(a), `${kind}: passed over by a sweep (One at a time)`);
    assert.deepEqual(Q.choicesOf(a.parts[0]), [], kind);
    assert.ok(Q.reviewFirst(a.parts[0]), kind);
  }
  // Beside an approve the A key would take, the batch is still never taken whole.
  const mixed = { id: "ask_2", state: "open", parts: [{ id: "a", spec: { kind: "approve", action: "Tag" } }, { id: "b", spec: EMAIL }] };
  assert.equal(Q.quickPlan(mixed), null);
});

test("a row never ticks one: it says what is reviewed on the ask instead", () => {
  const none = () => ({});
  const why = (spec) => {
    const r = R.rowAnswer(ask(spec, { recommended: "yes" }), none);
    assert.equal(r.ok, false);
    return r.why;
  };
  assert.equal(why(EMAIL), "Review draft");
  assert.equal(why({ ...JOURNAL(1), category: "signature" }), "Review to sign");
  assert.equal(why(JOURNAL(1)), "Review payment");
  assert.equal(why(LEASE()), "Vault lease");
});

// ── the sync guards ────────────────────────────────────────────────────────────────────────────────────────────

test("a secret lease's vault commands are sent from memory, never kept in the outbox", () => {
  for (const name of ["integration.secret_lease_unlock", "integration.secret_lease_lock", "integration.secret_lease_revoke"]) {
    assert.ok(D.keptOffDevice(name, { ask: "ask_1", part: "p1" }), name);
  }
  assert.ok(!D.keptOffDevice("ask.edit", { ask: "ask_1", part: "p1", patch: { kind: "outward_draft", subject: "x" } }), "a draft's edit is an ordinary command");
});

test("a secret lease's answer is never drawn ahead of the hub; the rest of a batch is", () => {
  const rows = {
    ask_1: ask(LEASE({ vault_state: "unlocked", vault_unlocked_until: NOW + 60_000 })),
    ask_2: ask(EMAIL),
  };
  const ctx = { get: (_k, id) => rows[id], member: "mem_1", now: NOW, id: "cmd_1" };
  assert.ok(PR.leasesSecret(rows.ask_1, { part: "p1" }));
  assert.ok(!PR.leasesSecret(rows.ask_2, { part: "p1" }));
  for (const kind of ["yes", "no"]) assert.deepEqual(PR.PREDICT["ask.answer"]({ ask: "ask_1", part: "p1", value: { kind }, through: "web" }, ctx), [], kind);
  const many = PR.PREDICT["ask.answer_many"]({ answers: [{ ask: "ask_1", part: "p1", value: { kind: "yes" } }, { ask: "ask_2", part: "p1", value: { kind: "no" } }], through: "web" }, ctx);
  assert.deepEqual(many.map((m) => m.key), ["ask_2"], "only the draft is drawn");
  // An outward draft's answer is drawn as any other's.
  assert.equal(PR.PREDICT["ask.answer"]({ ask: "ask_2", part: "p1", value: { kind: "yes" }, through: "web" }, ctx).length, 1);
});

// ── the wiring ─────────────────────────────────────────────────────────────────────────────────────────────────

test("each surface draws the three parts: the ask's page, its card and the bar's own list", () => {
  const view = code("asks/AskView.tsx");
  for (const [is, comp] of [["isOutwardDraftPart", "OutwardDraftPart"], ["isPreflightPart", "PreflightApprovalPart"], ["isSecretLeasePart", "SecretLeasePart"]]) {
    assert.match(view, new RegExp(`when=\\{!${is}\\(p\\(\\)\\)\\}`), `AskView: ${comp}`);
    assert.match(view, new RegExp(`<${comp} ask=\\{ask\\(\\)!\\}`), `AskView: ${comp} drawn`);
    assert.match(code("asks/AskCard.tsx"), new RegExp(`<${comp} ask=\\{props.askRow \\?\\? \\{ id: props.ask \\}\\} part=\\{props.part\\} inline`), `AskCard: ${comp}`);
  }
  assert.match(code("asks/ownParts.ts"), /export const OWN: ReadonlySet<string> = new Set\(\[[^\]]*"outward_draft", "preflight_approval", "secret_lease", "vault_unlock", "card_save"\]\)/, "never answered through the bar");
  assert.match(view, /<RewriteWatch ask=\{props.id\} part=\{p\(\)\} \/>\s*<SecretLeasePart/);
});

test("the parts' styles keep the gate: no table, no subgrid, no orange, spacing on the scale, 44px under a finger", () => {
  const css = source("design/ni-p3-asks.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.ok(!/subgrid/.test(css), "no subgrid");
  assert.ok(!/orange|#f[89a-f][0-9a-f]{1}[0-4][0-9a-f]{2}\b/i.test(css), "no orange");
  for (const m of css.matchAll(/(?:^|[;{\s])(?:gap|row-gap|column-gap|padding(?:-[a-z-]+)?|margin(?:-[a-z-]+)?)\s*:\s*([^;]+);/g)) {
    for (const v of m[1].match(/-?\d+(?:\.\d+)?px/g) ?? []) assert.ok(["0px", "4px", "8px", "12px", "16px", "24px"].includes(v.replace("-", "")), `off the scale: ${m[0].trim()}`);
  }
  assert.match(css, /@media \(pointer: coarse\)[\s\S]*min-height: 44px/);
  for (const f of ["asks/OutwardDraftPart.tsx", "asks/PreflightApprovalPart.tsx", "asks/SecretLeasePart.tsx"]) {
    const c = code(f);
    assert.ok(!/<table|subgrid|\u00b7|Needs you|grant broker|Sidebar page|\bNode\b/.test(c), f);
    assert.ok(!/console\.(log|info|debug|warn)/.test(c), `${f}: nothing logged`);
  }
  assert.ok(!/\.(secret|value|password)\b/.test(code("asks/secretLease.ts").replace(/v\.kind|o\(o\(answer\)\.value\)/g, "")), "the lease reader never reads a value field");
});

// ── Step 4: Review 1 (#33049) and Step 3 (#33022) ─────────────────────────────────────────────────────────────

test("P1-A: the vault unlock fails closed: never while the device is read, never without a native check, never downgraded", () => {
  // A browser: the hub's own owner check, no prompt, no verified_via.
  assert.deepEqual(L.verifierFor({ platform: "web", biometric: "Face ID", deviceSecure: true }), { via: "session" });
  assert.deepEqual(L.unlockPlan({ via: "session" }), { prompt: false, via: undefined });
  // A native shell: its biometric; else its passcode; else it never unlocks.
  assert.deepEqual(L.verifierFor({ platform: "ios", biometric: "Face ID", deviceSecure: true }), { via: "biometric", name: "Face ID" });
  assert.deepEqual(L.verifierFor({ platform: "android", biometric: null, deviceSecure: true }), { via: "passcode" });
  assert.deepEqual(L.verifierFor({ platform: "ios", biometric: null, deviceSecure: false }), { via: "none" });
  assert.deepEqual(L.unlockPlan({ via: "biometric", name: "Touch ID" }), { prompt: true, via: "touch_id" });
  assert.deepEqual(L.unlockPlan({ via: "passcode" }), { prompt: true, via: "device_passcode" });
  assert.ok("refuse" in L.unlockPlan({ via: "none" }), "no way to prove the owner: refused");
  assert.ok("refuse" in L.unlockPlan({ via: "checking" }), "still reading the device: refused, never a session unlock");
  // A refused or cancelled prompt stays refused, and the next press prompts again (the plan is unchanged).
  const plan = L.unlockPlan({ via: "biometric", name: "Face ID" });
  assert.deepEqual(L.afterPrompt(plan, false), { send: false, why: "Not verified" });
  assert.deepEqual(L.afterPrompt(plan, true), { send: true, via: "face_id" });
  assert.deepEqual(L.unlockPlan({ via: "biometric", name: "Face ID" }), plan, "a failure never downgrades the verifier");
  assert.deepEqual(L.afterPrompt(L.unlockPlan({ via: "session" }), false), { send: true, via: undefined }, "a browser never prompts");
  assert.deepEqual(L.afterPrompt(L.unlockPlan({ via: "none" }), true), { send: false, why: "Set a device passcode first" });
  // The part never offers a WebAuthn prompt (Pill enrolls no passkey) nor falls to a session on a native shell.
  const c = code("asks/SecretLeasePart.tsx");
  assert.ok(!/credentials\.get|PublicKeyCredential|passkey/i.test(c), "no WebAuthn");
  assert.match(c, /createSignal<Verifier>\(\{ via: "checking" \}(, \{ ownedWrite: true \})?\)/, "starts checking, never session");
});

test("P1-B: a pinned file opens beside its thread only on that thread; else Expanded under the ask's own project", () => {
  const d = { deliverable: "dlv_1", revision: "drv_1" };
  const at = (screen, extra = {}) => P.pinnedRoute({ thread: "thr_1", screen, phone: false, width: 1440, askProject: "prj_ask", placeProject: "prj_here", ...extra }, d);
  assert.deepEqual(at({ kind: "thread", id: "thr_1" }), { beside: "thr_1" }, "the ask's card in its own thread, roomy");
  assert.deepEqual(at({ kind: "needs", ask: "ask_1" }), { expanded: { project: "prj_ask", id: "dlv_1", rev: "drv_1" } }, "the ask's page in Inbox");
  assert.deepEqual(at({ kind: "thread", id: "thr_other" }), { expanded: { project: "prj_ask", id: "dlv_1", rev: "drv_1" } }, "another thread");
  assert.deepEqual(at({ kind: "thread", id: "thr_1" }, { phone: true }), { expanded: { project: "prj_ask", id: "dlv_1", rev: "drv_1" } }, "a phone");
  assert.deepEqual(at({ kind: "thread", id: "thr_1" }, { width: 834 }), { expanded: { project: "prj_ask", id: "dlv_1", rev: "drv_1" } }, "no room beside");
  assert.deepEqual(at({ kind: "needs" }, { askProject: "" }).expanded.project, "prj_here", "a Home ask: the project on screen");
  assert.ok(!/openDeliverableOverlay/.test(code("asks/PreflightApprovalPart.tsx")), "never a preview modal");
});

test("P2-1: the answer after a save goes with the revision the save was taken at (Answer.rev, top level)", () => {
  assert.equal(O.answeredRev({ id: "c", ok: true, rev: 41, output: { kind: "done" } }), 41);
  assert.equal(O.answeredRev({ id: "c", ok: true, output: { rev: 41 } }), undefined, "never output.rev");
  assert.equal(O.answeredRev({ id: "c", ok: false, reason: "no", rejected: {} }), undefined);
  assert.equal(O.answeredRev({ id: "c", ok: true, rev: 0, output: {} }), undefined);
  assert.match(code("asks/OutwardDraftPart.tsx"), /const at = answeredRev\(r\)/);
});

test("P2-2: removals name the hub's own places, and an edit over a list that moved refuses them", () => {
  // A nameless entry keeps its place: the next one is index 2, not 1.
  const d = O.readOutwardDraft({ ...EMAIL, attachments: [{ name: "a.pdf", deliverable: "dlv_a" }, { attachment: "att_x" }, { name: "c.csv", attachment: "att_c" }] });
  assert.deepEqual(d.attachments.map((a) => a.index), [0, 2]);
  assert.equal(d.attachmentCount, 3);
  assert.deepEqual(O.draftPatch(d, { ...O.editOf(d), removed: [2] }), { kind: "outward_draft", remove_attachments: [2] });
  // The base is the list the edit began on: another device's edit that moved it refuses the removal.
  const base = { attachments: O.attachmentsKey(d) };
  assert.ok(O.baseHolds(base, d, { removed: [2] }));
  const moved = O.readOutwardDraft({ ...EMAIL, attachments: [{ name: "c.csv", attachment: "att_c" }] });
  assert.ok(!O.baseHolds(base, moved, { removed: [2] }), "the list moved: refused");
  assert.ok(O.baseHolds(base, moved, { removed: [] }), "no removal: nothing to refuse");
  assert.equal(O.DRAFT_CHANGED(), "Draft changed");
  // Refused even where the moved list no longer has that place at all (the patch would drop the removal, and the
  // draft would go with the attachment the member took off).
  assert.deepEqual(O.saveStep({ draft: moved, edit: { ...O.editOf(d), removed: [2] }, saved: null, base }), { kind: "refuse", why: "Draft changed" });
  assert.equal(O.draftPatch(moved, { ...O.editOf(d), removed: [2] }), null, "the case the order guards against");
  assert.match(code("asks/OutwardDraftPart.tsx"), /const step = saveStep\(\{ draft: x\(\), edit: e, saved: saved\(\), base: base\(\) \}\)/);
});

test("P2-3 and P2-4: a saved edit stays drawn and held until the part reads it; a settled draft reads the hub's", () => {
  const c = code("asks/OutwardDraftPart.tsx");
  assert.match(c, /const now = \(\): DraftEdit => \(editing\(\) \? \(edit\(\) \?\? editOf\(x\(\)\)\) : editOf\(x\(\)\)\)/, "settled: the hub's draft");
  assert.match(c, /setSaved\(\{ edit: e, rev: at/, "saved: held");
  assert.ok(!/setEdit\(null\);\s*setSaved\(true\)/.test(c), "never dropped on the save's answer");
  // M6: Send and Save take in what is still typed.
  assert.deepEqual(O.withTyped(O.editOf(O.readOutwardDraft(EMAIL)), { to: "lee@x.io", cc: "" }).to, ["dana@northfield.example", "ops@northfield.example", "lee@x.io"]);
});

test("P2-5: a ledger balances on its lines; totals typed to match never pass for lines that do not", () => {
  // Debits 604,250, credit 600,000, but both totals stated 604,250: never balanced, and said so.
  const forged = P.balanceOf(P.readPreflight({ ...JOURNAL(600_000), totals: { currency: "EUR", debit_total: 604_250, credit_total: 604_250 } }));
  assert.equal(forged.balanced, false);
  assert.equal(forged.totalsDiffer, true);
  assert.equal(P.balanceFault(forged, "EUR"), "Totals differ from lines");
  // Lines that balance with a total that says otherwise: still a fault.
  const wrongTotal = P.balanceOf(P.readPreflight({ ...JOURNAL(604_250), totals: { currency: "EUR", debit_total: 1, credit_total: 604_250 } }));
  assert.deepEqual([wrongTotal.balanced, wrongTotal.totalsDiffer], [false, true]);
  // A ledger stated by totals alone (no line carries a debit or credit) reads them.
  const byTotals = P.balanceOf(P.readPreflight({ line_items: [{ description: "x" }], totals: { currency: "EUR", debit_total: 5, credit_total: 5 } }));
  assert.equal(byTotals.balanced, true);
  assert.equal(P.mimeWord("application/pdf"), "PDF");
  assert.equal(P.mimeWord("text/csv"), "CSV");
  assert.equal(P.mimeWord("application/vnd.openxmlformats-officedocument.wordprocessingml.document"), "DOCX");
  assert.equal(P.mimeWord("application/x-something-long"), "");
});

test("M1, M2: a words answer reads Answered in words; an open lease ignores a status left from before", () => {
  const phase = (extra, answer) => L.leasePhase(L.readSecretLease(LEASE(extra)), answer, NOW);
  assert.equal(phase({}, { value: { kind: "text", text: "use the staging token" } }), "words");
  assert.equal(L.phaseWord("words").word, "Answered in words");
  assert.ok(L.settledPhase("words"));
  for (const s of ["denied", "revoked", "used", "expired", "active"]) assert.equal(phase({ lease_status: s, vault_state: "locked" }), "locked", `open, ${s} left over`);
  // P2-9: a clock runs only while its phase lasts.
  assert.equal(L.runningUntil({ vaultUnlockedUntil: 5, leaseExpiresAt: 9 }, "unlocked"), 5);
  assert.equal(L.runningUntil({ vaultUnlockedUntil: 5, leaseExpiresAt: 9 }, "active"), 9);
  assert.equal(L.runningUntil({ vaultUnlockedUntil: 5, leaseExpiresAt: 9 }, "locked"), null);
  assert.match(code("asks/SecretLeasePart.tsx"), /return until !== null && until > now\(\)/);
});

test("M11: the body is compared and sent trimmed, as the hub keeps it; lengths count characters", () => {
  const d = O.readOutwardDraft(EMAIL);
  assert.equal(O.draftPatch(d, { ...O.editOf(d), body: `${d.body}\n\n  ` }), null, "spaces alone: no change");
  assert.equal(O.editDirty(d, { ...O.editOf(d), body: `  ${d.body}` }), false);
  assert.deepEqual(O.draftPatch(d, { ...O.editOf(d), body: "  Hi.  " }), { kind: "outward_draft", body: "Hi." });
  const e = O.editOf(d);
  assert.equal(O.editFault({ ...e, subject: "\u{1F600}".repeat(300) }), "", "300 emoji are 300 characters");
  assert.equal(O.chars("\u{1F600}"), 1);
});

test("P2-7, P2-8, M13: each state said once, no raw id drawn, Lock and Revoke the owner's alone, cards on their panel", () => {
  for (const f of ["asks/OutwardDraftPart.tsx", "asks/PreflightApprovalPart.tsx", "asks/SecretLeasePart.tsx"]) {
    const c = code(f);
    assert.match(c, /"u-on-panel": !!props\.inline/, `${f}: a card's part sits on its panel`);
    // An id the record keeps reads on hover alone (an attribute: `title=`), never as a child of an element.
    assert.ok(!/(?<!=)\{x\(\)\.(outwardActionId|leaseId)( \|\| undefined)?\}/.test(c), `${f}: no raw id as words`);
  }
  const lease = code("asks/SecretLeasePart.tsx");
  assert.match(lease, /const manage = \(\) => \(props\.manage \?\? props\.live\) && owner\(\)/);
  assert.match(lease, /secretLeaseLock\(\{ ask: askId\(\), part: pid\(\) \}\)/, "M3: ask and part only");
  assert.equal(lease.match(/word\(\)\.word/g)?.length, 1, "its state said once, at the head, from locked to settled");
  assert.ok(lease.indexOf("word().word") < lease.indexOf("<Facts "), "before its facts, never under them");
  assert.deepEqual(["locked", "unlocking", "used", "unlocked", "active", "expired", "revoked", "denied"].map(L.phaseIcon), ["i-lock", "i-lock", "i-check", "", "", "", "", ""], "a lock while it is shut alone");
  const draft = code("asks/OutwardDraftPart.tsx");
  assert.match(draft, /<Show when=\{!answer\(\) && !dirty\(\) && \(x\(\)\.editedByMember/, "Edited in the head only while open");
});

// ── Step 4b: Review 2 (#33363) ────────────────────────────────────────────────────────────────────────────────

test("P1-C: only the phone and tablet shells prompt; the desktop app reads as a browser (session, no verified_via)", () => {
  assert.deepEqual({ ...L.NATIVE_SHELLS }, { ios: true, android: true, web: false, desktop: false });
  // The desktop bridge (`platform/native.ts`: kind "desktop", biometrics none, no deviceSecure) is never `none`, which
  // would lock its owner out, nor a prompt it cannot show.
  assert.deepEqual(L.verifierFor({ platform: "desktop", biometric: null, deviceSecure: true }), { via: "session" });
  assert.deepEqual(L.verifierFor({ platform: "desktop", biometric: null, deviceSecure: false }), { via: "session" });
  assert.deepEqual(L.unlockPlan(L.verifierFor({ platform: "desktop", biometric: null, deviceSecure: false })), { prompt: false, via: undefined });
  assert.deepEqual(L.verifierFor({ platform: "web", biometric: null, deviceSecure: false }), { via: "session" });
  // iOS and Android: their own prompts.
  assert.deepEqual(L.unlockPlan(L.verifierFor({ platform: "ios", biometric: "Face ID", deviceSecure: true })), { prompt: true, via: "face_id" });
  assert.deepEqual(L.unlockPlan(L.verifierFor({ platform: "android", biometric: "Biometrics", deviceSecure: true })), { prompt: true, via: "biometrics" });
  assert.deepEqual(L.unlockPlan(L.verifierFor({ platform: "android", biometric: null, deviceSecure: true })), { prompt: true, via: "device_passcode" });
  assert.ok("refuse" in L.unlockPlan(L.verifierFor({ platform: "ios", biometric: null, deviceSecure: false })));
  assert.match(code("asks/SecretLeasePart.tsx"), /if \(!isNativeShell\(p\.kind\)\) return verifierFor/);
});

// ── NI-P3-A follow-up: Review 2b's Minors (#33830) ───────────────────────────────────────────────────────────────

test("Minor 2: every shell says whether it prompts (an exhaustive record over PlatformKind, imported as a type alone)", () => {
  const c = code("asks/secretLease.ts");
  assert.match(c, /^import type \{ PlatformKind \} from "\.\.\/platform\/types";$/m, "a type-only import: the module stays pure at run time");
  assert.doesNotMatch(c, /^import \{[^}]*\} from "\.\.\/platform/m, "nothing of the platform's is loaded");
  assert.match(c, /export const NATIVE_SHELLS: Readonly<Record<PlatformKind, boolean>> = \{/, "a new PlatformKind fails to compile until it is named here");
  // The same at run time: its keys are PlatformKind's, every one.
  const kinds = [...source("platform/types.ts").match(/export type PlatformKind = ([^;]+);/)[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  assert.ok(kinds.length >= 4, `PlatformKind read: ${kinds.join(", ")}`);
  assert.deepEqual(Object.keys(L.NATIVE_SHELLS).sort(), [...kinds].sort());
  for (const k of kinds) assert.equal(L.isNativeShell(k), L.NATIVE_SHELLS[k], k);
  // A kind no shell has, or a name every object answers to, is never a native shell (so never `none`, never a prompt).
  for (const k of ["", "ipados", "toString", "__proto__", "constructor", "hasOwnProperty"]) {
    assert.equal(L.isNativeShell(k), false, k);
    assert.deepEqual(L.verifierFor({ platform: k, biometric: "Face ID", deviceSecure: true }), { via: "session" }, k);
  }
  assert.doesNotMatch(code("asks/SecretLeasePart.tsx"), /NATIVE_SHELLS/, "the part asks isNativeShell, never the record itself");
});

test("Minor 1: data-verifier is drawn only where the part is answerable (never a stale \"checking\" on a part read alone)", () => {
  const c = code("asks/SecretLeasePart.tsx");
  assert.match(c, /data-verifier=\{props\.live \? verifier\(\)\.via : undefined\}/);
  assert.equal(c.match(/data-verifier=/g)?.length, 1, "said once");
  // Driven in a browser too: test/ni-p3-asks-drive.test.mjs (a settled lease and a live one, on the page and the card).
});

test("P2-A: Send right after Save, before the part catches up, sends one ask.edit and answers at that save's revision", () => {
  // The flow as the part runs it: remove an attachment, Save (the hub takes it at rev 42), then Send while the part
  // still draws the draft from before (holding).
  const draft = O.readOutwardDraft(EMAIL);
  const base = { rev: 40, attachments: O.attachmentsKey(draft) };
  const edit = { ...O.editOf(draft), removed: [1] };
  const sent = [];
  let saved = null;
  const press = () => {
    const step = O.saveStep({ draft, edit: { ...edit, removed: [...edit.removed] }, saved, base });
    if (step.kind === "send") {
      sent.push({ patch: step.patch, expect_rev: step.rev });
      saved = { edit, rev: 42 };
      return { expect_rev: 42 };
    }
    return step.kind === "skip" ? step.rev : null;
  };
  assert.deepEqual(press(), { expect_rev: 42 }, "Save");
  assert.deepEqual(press(), { expect_rev: 42 }, "Send, the part not caught up: the answer goes at the save's revision");
  assert.equal(sent.length, 1, "exactly one ask.edit");
  assert.deepEqual(sent[0], { patch: { kind: "outward_draft", remove_attachments: [1] }, expect_rev: 40 });
  // A further change is a new edit: it is sent (not skipped as the one saved).
  assert.equal(O.saveStep({ draft, edit: { ...edit, subject: "Changed" }, saved, base }).kind, "send");
  assert.ok(O.sameEdit({ ...edit, removed: [2, 1] }, { ...edit, removed: [1, 2] }), "by value, removals in any order");
  assert.ok(!O.sameEdit(edit, { ...edit, body: "Other" }));
});

test("N1, N2: Unlock is the owner's alone, and the device is read only where the part is answerable", () => {
  const c = code("asks/SecretLeasePart.tsx");
  // NI-W4: the credential's field (and its Unlock) is drawn for the owner alone, only while the part is answerable.
  assert.match(c, /const asking = \(\) => !parked\(\) && props\.live && unlockable\(\) && !tooLate\(\) && owner\(\) && verifier\(\)\.via !== "none" && offered\(\);/);
  // Sent where the hub offers it alone, asked again at the press and before the device's prompt.
  assert.match(c, /const offered = \(\) => hasFeature\("vault_lease"\);/);
  assert.match(c, /if \(!hasFeatureIn\(untrack\(status\), "vault_lease"\)\) \{\s*forget\(\);\s*return void setWhy\(NOT_OFFERED\(\)\);/);
  assert.ok(c.indexOf("hasFeatureIn(untrack(status)") < c.indexOf("promptOwner((r)") && c.indexOf("hasFeatureIn(untrack(status)") < c.indexOf("await secretLeaseUnlock("), "checked first");
  assert.match(c, /<Show when=\{asking\(\)\}>\s*<div class="nip-cred"/);
  // Too late to unlock (the ask answered already): no field, no Approve, and what was typed goes with the field.
  assert.match(c, /<Show when=\{lends\(\) && !asking\(\) && !tooLate\(\)\}>\s*<Act kind=\{canApprove/);
  assert.match(c, /createEffect\(asking, \(on\) => \{\s*if \(!on\) forget\(\);\s*\}\);/);
  assert.match(c, /\(\) => props\.live,\s*\(live\) => \{\s*if \(!live \|\| asked\) return;/);
  assert.equal(c.match(/verifierHere\(\)\./g)?.length, 1, "called once");
  assert.match(c, /asked = true;\s*void verifierHere\(\)\.then/, "and only inside that effect");
});

// ── NI-W5: Email & Calendar editable outward draft card (waves/active #51909) ───────────────────────────────────

test("NI-W5: the integration that sends reads by its friendly name, never its id", () => {
  assert.equal(O.integrationLabel("emails"), "Email");
  assert.equal(O.integrationLabel("google-workspace"), "Google Workspace");
  assert.equal(O.integrationLabel("Fastmail"), "Fastmail");
  assert.equal(O.integrationLabel("apple-calendar"), "Apple Calendar");
  assert.equal(O.integrationLabel("vdirsyncer"), "Calendar & Contacts");
  assert.equal(O.integrationLabel("zoho-mail"), "Zoho Mail", "any other in words from its id");
  assert.equal(O.integrationLabel(""), "");
});

test("NI-W5: each channel names its fields and its send: an email's To, Cc, Subject, Body; an invite's Attendees, Optional, Event, Notes", () => {
  assert.deepEqual(O.fieldLabels("email"), { to: "To", cc: "Cc", subject: "Subject", body: "Body" });
  assert.deepEqual(O.fieldLabels("calendar_invite"), { to: "Attendees", cc: "Optional", subject: "Event", body: "Notes" });
  assert.equal(O.sendLabel("email"), "Send email");
  assert.equal(O.sendLabel("calendar_invite"), "Send invite");
  const part = code("asks/OutwardDraftPart.tsx");
  assert.match(part, /label=\{labels\(\)\.to\}/, "the To field's label is the channel's");
  assert.match(part, /aria-label=\{labels\(\)\.subject\}/, "the title is named, never labelled");
  assert.match(part, /aria-label=\{labels\(\)\.body\}/, "nor is the message");
  assert.match(part, /integrationLabel\(x\(\)\.integration\)/, "the sender's integration by its friendly name");
  assert.match(part, /<dl class="od-when" aria-label="Schedule">/, "an invite's schedule: each fact named");
});

test("NI-W5: one press sends the member's edit first, then the yes; Reset edits replaces Save and Discard", () => {
  const part = code("asks/OutwardDraftPart.tsx");
  const send = part.slice(part.indexOf("const onSend = async"), part.indexOf("const onNo = async"));
  const saved = send.indexOf("await save(e)");
  const yes = send.indexOf('answerOnce(ask, part, { kind: "yes" }');
  assert.ok(saved > 0 && yes > saved, "the edit is saved before the yes is sent");
  assert.match(send, /const going = s\.why \? null : answerOnce\(/, "a refused edit never sends the yes");
  assert.ok(!/Save edits|>\s*Discard\s*</.test(part), "no separate save: one press sends");
  assert.match(part, /Reset edits/);
  assert.ok(!/Unsaved edits/.test(part));
  // The order as the part runs it: an edit with changes is one `ask.edit` patch at the revision it began on; none
  // without changes, so the yes goes at once.
  const d = O.readOutwardDraft(EMAIL);
  const base = { rev: 40, attachments: O.attachmentsKey(d) };
  assert.deepEqual(O.saveStep({ draft: d, edit: { ...O.editOf(d), removed: [0] }, saved: null, base }), { kind: "send", patch: { kind: "outward_draft", remove_attachments: [0] }, rev: 40 });
  assert.deepEqual(O.saveStep({ draft: d, edit: O.editOf(d), saved: null, base: null }), { kind: "none" });
});

test("NI-W5: settled, the card says Sent, Approved or Not sent, with Edited and Logged as words, never an id", () => {
  const part = code("asks/OutwardDraftPart.tsx");
  assert.ok(!/title=\{x\(\)\.outwardActionId\}/.test(part), "the outward action's id is not even on hover");
  assert.match(part, /\{done\(\)\.word\}/);
  assert.match(part, /<Show when=\{done\(\)\.logged\}>[\s\S]{0,120}Logged/, "Logged only for one that went");
  assert.match(part, /useRow\("outward_action", /, "how it went is the outward action's to say");
});

test("NI-W5: a draft at the record's own bounds is read whole, never cut without a sign", () => {
  const of = (n) => "\u{1F4C5}".repeat(n);
  const d = O.readOutwardDraft({
    ...EMAIL,
    subject: of(300),
    from_label: of(160),
    attachments: Array.from({ length: 16 }, () => ({ name: of(160), attachment: "att_1" })),
    event_meta: Array.from({ length: 8 }, () => ({ label: of(80), value: of(400) })),
  });
  assert.equal(d.subject, of(300));
  assert.equal(d.fromLabel, of(160));
  assert.deepEqual([d.attachments.length, d.attachments[15].name], [16, of(160)]);
  assert.deepEqual([d.eventMeta.length, d.eventMeta[7].label, d.eventMeta[7].value], [8, of(80), of(400)]);
});

test("NI-W5: a recipient's name stays with its address, and one the hub cannot send to is said before the yes", () => {
  assert.deepEqual(O.splitRecipients("Alex Doe <alex@x.example>"), ["Alex Doe <alex@x.example>"]);
  assert.deepEqual(O.splitRecipients('"Doe, Alex" <alex@x.example>; b@x.example,\nc@x.example'), ['"Doe, Alex" <alex@x.example>', "b@x.example", "c@x.example"]);
  assert.deepEqual(O.splitRecipients("a@x.example b@x.example"), ["a@x.example", "b@x.example"]);
  assert.deepEqual(O.splitRecipients("alice"), ["alice"]);
  assert.ok(O.endsRecipient("a@x.example,") && !O.endsRecipient('"Doe, Al') && !O.endsRecipient("Doe <a@x.example"));
  for (const ok of ["a@x.example", "Alex Doe <alex@x.example>", '"Doe, Alex" <alex@x.example>']) assert.ok(O.isAddress(ok), ok);
  for (const bad of ["alice", "a@b", "@x.example", "a@.example", "a@x.", "a b@x.example", "Alex <alex>", "a@x.example\nBcc: b@x.example"]) assert.ok(!O.isAddress(bad), bad);
  const e = O.editOf(O.readOutwardDraft(EMAIL));
  assert.equal(O.editFault({ ...e, cc: ["alice"] }), "Not an address: alice");
  assert.equal(O.editFault({ ...e, to: ["alice"] }, "message"), "", "a message may go to a name");
});

test("NI-W5: a person reads as their name, then the address it goes to; a name that holds an address is never taken apart", () => {
  assert.deepEqual(O.personOf("dana.kim@northfield.example"), { name: "", address: "dana.kim@northfield.example" });
  assert.deepEqual(O.personOf("Sam Rivera <sam@atlas.example>"), { name: "Sam Rivera", address: "sam@atlas.example" });
  assert.deepEqual(O.personOf('"Kim, Dana (Northfield)" <dana@northfield.example>'), { name: "Kim, Dana (Northfield)", address: "dana@northfield.example" });
  assert.deepEqual(O.personOf("<dana@northfield.example>"), { name: "", address: "dana@northfield.example" });
  // From a profile with no address of its own.
  assert.deepEqual(O.personOf("Sam Rivera (Fastmail Work)"), { name: "", address: "Sam Rivera (Fastmail Work)" });
  // One address dressed as another, or words the address would hide: as written, whole.
  for (const raw of ['"dana@northfield.example" <someone@else.example>', "dana@northfield.example <someone@else.example>", "Dana <a@x.example> <b@x.example>", "Dana <a@x.example> and more", "Dana <>"]) assert.deepEqual(O.personOf(raw), { name: "", address: raw }, raw);
});

test("NI-W5: an invite's leaf shows the day it starts only where that day can be read one way", () => {
  const day = (value, label = "Starts", ...more) => O.startDay([{ label: "Location", value: "Room 4" }, { label, value }, ...more]);
  for (const v of ["Fri 8 Jan 2027, 10:00", "Friday, 8 January 2027 10:00", "8 Jan 2027 10:00", "Jan 8, 2027 10:00", "Fri Jan 8 2027 10:00 AM", "2027-01-08 10:00", "2027-01-08T10:00", "2027-01-08T23:30:00", "2027-01-08", "2027-01-08 10:00-10:30", "8 Jan 2027, 10:00-10:30"]) assert.deepEqual(day(v), { month: "Jan", day: "8" }, v);
  assert.deepEqual(day("Mon 31 May 2027, 09:00", "Start"), { month: "May", day: "31" });
  for (const v of ["08/01/2027 10:00", "tomorrow at 10", "31 Feb 2027 10:00", "2027-13-08 10:00", "8 Ja 2027", "Room 8 Mart 2027", ""]) assert.equal(day(v), null, v);
  assert.equal(day("Fri 8 Jan 2027, 10:00", "Ends"), null, "its end is not when it starts");
  assert.equal(O.startDay([]), null);
});

test("NI-W5: a start that says its offset shows the day it is in the invite's own time zone, as the hub sends it", () => {
  const day = (value, ...zone) => O.startDay([{ label: "Starts", value }, ...zone.map((v) => ({ label: "Time zone", value: v }))]);
  const tallinn = "Europe/Tallinn (UTC+02:00)";
  // The days `outward_email_cal::when_of` sends these on.
  for (const [start, d] of [
    ["2027-01-08T23:30:00Z", "9"],
    ["2027-01-08T20:00:00-05:00", "9"],
    ["2027-01-09T00:30:00+05:30", "8"],
    ["2027-01-08T10:00:00+02:00", "8"],
    ["2027-01-08T08:00:00.250Z", "8"],
    ["2027-01-08 23:30:00Z", "9"],
    ["2027-01-08T23:30Z", "9"],
  ]) assert.deepEqual(day(start, tallinn), { month: "Jan", day: d }, start);
  // Over a month's end and a year's, and by the zone's own summer clock.
  assert.deepEqual(day("2026-12-31T23:30:00Z", tallinn), { month: "Jan", day: "1" });
  assert.deepEqual(day("2027-07-31T21:30:00Z", tallinn), { month: "Aug", day: "1" });
  assert.deepEqual(day("2027-01-31T21:30:00Z", tallinn), { month: "Jan", day: "31" });
  assert.deepEqual(day("2027-01-01T02:00:00Z", "America/New_York"), { month: "Dec", day: "31" });
  // A clock's reading is the invite's own already: its zone changes nothing.
  assert.deepEqual(day("2027-01-08T23:30:00", "Asia/Tokyo"), { month: "Jan", day: "8" });
  assert.deepEqual(O.startDay([{ label: "zone", value: "Asia/Tokyo" }, { label: "When", value: "2027-01-08T20:00:00Z" }]), { month: "Jan", day: "9" });
  // No zone, or none of that name: the calendar's icon, never a day that may be wrong.
  assert.equal(day("2027-01-08T10:00:00+02:00"), null, "no zone");
  for (const zone of ["", "Tallinn", "Europe/Nowhere", "+02:00", "(UTC+02:00)"]) assert.equal(day("2027-01-08T10:00:00+02:00", zone), null, zone);
  for (const v of ["2027-02-31T10:00:00Z", "2027-01-08T25:00:00Z", "Fri 8 Jan 2027, 23:30 UTC", "8 Jan 2027 23:30 +00:00", "Jan 8, 2027 8:00 PM -05:00"]) assert.equal(day(v, tallinn), null, v);
});

test("NI-W5: every row of files reaches both edges: two short names share one, a long or a lone one takes it whole", () => {
  const short = "order.pdf";
  const long = "Northfield usage summary for November.csv";
  for (const [names, whole] of [
    [[], []],
    [[short], [true]],
    [[short, short], [false, false]],
    [[short, short, short], [false, false, true]],
    [[short, long], [true, true]],
    [[long, short], [true, true]],
    [[short, long, short, short], [true, true, false, false]],
    [[long, long], [true, true]],
  ]) assert.deepEqual(O.wholeRows(names), whole, names.join(" | "));
  // Read over what is still attached, so one taken off leaves no hole beside the next.
  assert.match(code("asks/OutwardDraftPart.tsx"), /wholeRows\(shown\(\)\.map\(\(a\) => a\.name\)\)/);
});

test("NI-W5: the draft is one flat surface on one edge: nothing pulled out of line, no hairline, ring, shadow or scroller", () => {
  const css = source("design/ni-p3-asks.css").replace(/\/\*[\s\S]*?\*\//g, "");
  // But the message's ring on the card from before (`OutwardDraftPartLegacy.tsx`), as it stood.
  const ring = /textarea\.nip-ta:focus-visible \{[^}]*\}/;
  assert.match(css, ring);
  assert.ok(!/outline:\s*[1-9]/.test(css.replace(ring, "")), "no outline anywhere else in the parts' sheet");
  const od = css.slice(css.indexOf(".nip-od {"));
  const card = od.slice(od.indexOf(".nip-od .od-card {"), od.indexOf("}", od.indexOf(".nip-od .od-card {")));
  assert.match(card, /border-radius: var\(--u-r-window\)/);
  assert.match(card, /background: var\(--u-surf\)/);
  assert.ok(!/1px|solid/.test(od), "no hairline");
  assert.ok(!/box-shadow:(?! none)/.test(od), "no shadow");
  assert.ok(!/margin[a-z-]*:[^;]*-\d/.test(od), "no negative margin");
  assert.ok(!/max-height|overflow(-y)?: (auto|scroll)/.test(od), "no scroller: the message is read to its end");
  assert.match(od, /\.nip-od \.od-in \{[^}]*background: transparent;[^}]*field-sizing: content;/);
  assert.match(od, /\.nip-od \.od-round \{[^}]*border-radius: var\(--u-r-pill\)/);
  // Where the engine does not size a field itself, both are fitted, and again when their words change from anywhere.
  const part = code("asks/OutwardDraftPart.tsx");
  assert.match(part, /const fitSubject = fitted\(\(\) => now\(\)\.subject\);\s*const fitBody = fitted\(\(\) => now\(\)\.body\);/);
  assert.match(part, /createEffect\(words, /);
});

test("NI-W5: the card from before keeps its own rules: recipients parted at spaces, any word taken for one, its answer alone said", () => {
  assert.deepEqual(OL.splitRecipients("a@x.io b@x.io;c@x.io\nA@X.io"), ["a@x.io", "b@x.io", "c@x.io"]);
  assert.deepEqual(OL.withTyped(O.editOf(O.readOutwardDraft(EMAIL)), { to: "d@x.io", cc: "" }).to, ["dana@northfield.example", "ops@northfield.example", "d@x.io"]);
  const e = O.editOf(O.readOutwardDraft(EMAIL));
  assert.equal(OL.editFault({ ...e, to: ["Dana"] }), "");
  assert.equal(OL.editFault({ ...e, to: [] }), "Add a recipient");
  assert.deepEqual(OL.draftDone({ answer: { value: { kind: "yes" }, used: 1 } }), { word: "Approved", no: false });
  assert.deepEqual(OL.draftDone({ answer: { value: { kind: "no" } } }), { word: "Not sent", no: true });
  assert.deepEqual(OL.draftDone({ answer: { value: { kind: "text" } } }), { word: "Answered in words", no: true });
});

test("NI-W5: the two cards share no style of their own: each one's classes are on it alone", () => {
  const classes = (rel) => new Set([...code(rel).matchAll(/\b(?:nip|od)-[a-z0-9-]+\b/g)].map((m) => m[0]));
  const [now, before] = [classes("asks/OutwardDraftPart.tsx"), classes("asks/OutwardDraftPartLegacy.tsx")];
  for (const own of ["nip-odl", "nip-form", "nip-f", "nip-f-k", "nip-f-v", "nip-to", "nip-to-r", "nip-to-n", "nip-to-add", "nip-in", "nip-in-w", "nip-sub", "nip-x", "nip-body", "nip-body-t", "nip-ta", "nip-att", "nip-file", "nip-who"]) {
    assert.ok(before.has(own) && !now.has(own), own);
  }
  assert.ok(now.has("nip-od") && !before.has("nip-od"), "the new card's rules are all under its own class");
  assert.deepEqual([...before].filter((c) => c.startsWith("od-")), []);
});

test("NI-W5: on the ask's page Answer in words ends the draft's own answers; the field it opens stands under the card", () => {
  const view = code("asks/AskView.tsx");
  const button = view.slice(view.indexOf("const inWords = "), view.indexOf("const backing = "));
  assert.match(button, /hold\(props\.id, str\(p\(\)\.id\), \{ open: true \}\)[\s\S]*\.focus\(\)[\s\S]*Answer in words/);
  const at = view.indexOf("<OutwardDraftPart");
  const mount = view.slice(at, at + 2000);
  assert.match(mount, /^<OutwardDraftPart [^\n]*trail=\{outwardDraftsOffered\(\) \? inWords\(p\) : undefined\}/);
  assert.match(mount, /class="ask akv-ctl od-words"[\s\S]*words=\{false\} note beforeSend=\{\(e, value\) => ownSend\(p\(\), e, value\)\}/, "notes on what the ask brings still show there");
});

// ------------------------------------------------------------------ NI-W4 Step 4 (F10): the vault's profile, by its own name

test("a lease's vault is said by its profile's own name in Settings, never by the asking thread's words", () => {
  const rows = [
    { id: "ipr_a", integration_id: "bitwarden", name: "Work" },
    { id: "ipr_b", integration_id: "bitwarden", name: "Personal" },
    { id: "ipr_c", integration_id: "openbao", name: "Infra" },
  ];
  const lease = (over) => L.readSecretLease({ kind: "secret_lease", vault_integration: "Bitwarden", vault_profile: "Work", item_name: "x", target_host: "h", ttl_secs: 60, ...over });
  assert.equal(L.vaultProfileName(lease({ vault_profile_id: "ipr_b" }), rows), "Personal", "the profile unlocked, not the one the thread wrote");
  assert.equal(L.vaultProfileName(lease({}), rows), "", "two profiles and none named: nothing is claimed");
  assert.equal(L.vaultProfileName(lease({ vault_integration: "openbao" }), rows), "Infra", "its only profile");
  assert.equal(L.vaultProfileName(lease({ vault_profile_id: "ipr_c" }), rows), "", "another vault's profile is not this one's");
  assert.equal(L.vaultProfileName(lease({ vault_profile_id: "ipr_gone" }), rows), "");
  const c = code("asks/SecretLeasePart.tsx");
  assert.match(c, /vaultProfileName\(s, profiles\(\)\)/);
  assert.doesNotMatch(c, /s\.vaultProfile\]/, "the thread's own words are not drawn");
});
