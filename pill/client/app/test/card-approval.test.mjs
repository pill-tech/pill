// N3b/N3c: a share's approval ask, with the link's password set in the same press, in Inbox, in a thread and in the
// In-app chat. Pure modules are run (which part is one, its terms, where it stands in the chat); the wiring is read as
// source; then the live app on the demo hub: a password too short holds Allow alone, a password the hub refuses answers
// nothing and is kept nowhere, and a plain Allow once from the chat answers the ask.
// The hub's side (the hash, the card, who is told) is `crates/hub/tests/cards_tools.rs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { openApp } from "./browser.mjs";
import { approvalAsk, approvalPart, approvalTerms } from "./card-approval-ask.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const source = (p) => asEnglish(readFileSync(resolve(here, "../src", p), "utf8"));
const J = JSON.stringify;

test("only the gate's own part is a share's approval: its id, its options and no other", async () => {
  const { isCardApprovalPart } = await load("asks/cardApproval");
  assert.equal(isCardApprovalPart(approvalPart()), true);
  assert.equal(isCardApprovalPart(approvalPart({ always: false })), true, "Home work is never offered Always");
  const p = approvalPart();
  assert.equal(isCardApprovalPart({ ...p, id: "p1" }), false);
  assert.equal(isCardApprovalPart({ ...p, spec: { ...p.spec, options: [...p.spec.options, { id: "other", label: "Other" }] } }), false);
  assert.equal(isCardApprovalPart({ ...p, spec: { ...p.spec, options: p.spec.options.slice(0, 1) } }), false);
  assert.equal(isCardApprovalPart({ ...p, spec: { ...p.spec, kind: "pick" } }), false);
  for (const none of [null, undefined, {}, { id: "share" }]) assert.equal(isCardApprovalPart(none), false);
});

test("its terms are the hub's, as rows; typing a password hides the link's preview", async () => {
  const { readTerms, termRows, offersAlways, shareDone, noTerms, maybeYet, TERMS_AGAIN, waitingRows, guarded } = await load("asks/cardApproval");
  const values = (t, typed = "", titled = false) => termRows(readTerms(t), typed, titled).map((r) => `${r.label}: ${r.value}`);
  assert.deepEqual(values(approvalTerms()), ["Card: December payroll", "Type: Stat", "Expires: In 7 days", "Password: None", "Link preview: Shown"]);
  assert.deepEqual(values(approvalTerms({ days: 1 }), "open sesame", true), ["Type: Stat", "Expires: In 1 day", "Password: Set by you", "Link preview: Hidden"]);
  assert.deepEqual(values(approvalTerms(), "   ").slice(3), ["Password: None", "Link preview: Shown"], "spaces are no password");
  const word = (o, typed) => values(approvalTerms(o), typed)[3];
  assert.deepEqual([word({ by: "agent" }), word({ by: "member" }), word({ by: "agent", replaces: true }), word({ replaces: true }), word({ by: "agent", replaces: true }, "open sesame")], ["Password: Set by the agent", "Password: Set by you", "Password: Set by the agent, in place of yours", "Password: None, yours is taken off", "Password: Set by you"]);
  assert.equal(values(approvalTerms({ days: null, kind: "interactive_html" })).slice(1, 3).join(), "Type: Mini-app,Expires: Never");
  assert.equal(readTerms(null), null, "an ask kept before its terms were");
  assert.deepEqual([guarded(null, " "), guarded(null, "x"), guarded(readTerms(approvalTerms({ by: "agent" })), "")], [false, true, true]);
  assert.deepEqual([offersAlways(approvalPart()), offersAlways(approvalPart({ always: false }))], [true, false]);
  assert.deepEqual([shareDone("allow_once", false), shareDone("always", true), shareDone("in_app_only", false), shareDone("decline", false)], ["Allowed once", "Always allowed \u00b7 this card has your password", "Kept in-app", "Declined"]);
  // No terms to have, or none now: only the first draws plain buttons.
  for (const why of ["ask_1 is not an approval this hub asked for a card", "`cards.approval` is not one of the reads", "this ask is for another member"]) assert.equal(noTerms(why), true, why);
  for (const why of ["database is locked", "", "not in time"]) assert.equal(noTerms(why), false, why);
  // Raised a moment before its terms are kept: asked again twice. Nothing else a hub says is.
  assert.deepEqual([...TERMS_AGAIN], [250, 750]);
  assert.equal(maybeYet("ask_1 is not an approval this hub asked for a card"), true);
  for (const why of ["`cards.approval` is not one of the reads", "this ask is for another member", "database is locked"]) assert.equal(maybeYet(why), false, why);
  // While they are read, the same rows stand with their values blank.
  for (const titled of [false, true]) assert.deepEqual(waitingRows(titled).map((r) => r.label), termRows(readTerms(approvalTerms()), "", titled).map((r) => r.label));
});

test("a change to a link that is out already says so, and what each answer does that its button does not", async () => {
  const { readTerms, termRows, shareHeading, answerNotes, shareDone, readsLive, waitingRows, waitingNotes } = await load("asks/cardApproval");
  const [live, fresh] = [readTerms(approvalTerms({ live: true })), readTerms(approvalTerms())];
  assert.deepEqual([live.alreadyPublic, fresh.alreadyPublic, readTerms({ title: "Kept before it was said" }).alreadyPublic], [true, false, false]);
  assert.deepEqual(termRows(live, "")[0], { label: "Status", value: "Already public" });
  assert.deepEqual(termRows(live, "", true)[0], { label: "Status", value: "Already public" }, "in the chat's bubble too");
  assert.ok(!termRows(fresh, "").some((r) => r.label === "Status"));
  assert.deepEqual([shareHeading(live), shareHeading(fresh)], [approvalAsk({ live: true }).title, approvalAsk().title], "as the hub titles each");
  const notes = (...a) => answerNotes(...a).map((n) => `${n.label}: ${n.value}`);
  assert.deepEqual(notes(false, true, true), ["Always in project: Approves future public cards"]);
  assert.deepEqual(notes(false, false, false), [], "never offered Always: nothing to say");
  // The hub takes the link down from the answer itself: no agent is said to.
  assert.deepEqual(notes(true, false, false), ["Keep in-app: Takes down the link", "Decline: Leaves the link public"]);
  assert.deepEqual([shareDone("decline", false, true), shareDone("in_app_only", false, true), shareDone("allow_once", false, true)], ["Declined \u00b7 link still public", "Kept in-app \u00b7 link taken down", "Allowed once"]);
  // Its terms not read: true of a link that is out and of one that is not, never what the ask's own words claim.
  assert.deepEqual(notes("unknown", true, true), ["Always in project: Approves future public cards", "Keep in-app: Takes down any live link", "Decline: Leaves any live link public"]);
  assert.deepEqual([shareDone("decline", false, "unknown"), shareDone("in_app_only", false, "unknown")], ["Declined \u00b7 any live link still public", "Kept in-app \u00b7 any live link taken down"]);
  // The room kept while they are read is what they take, by the question the gate asks; the ask's words are never drawn.
  assert.deepEqual([readsLive(approvalPart({ live: true })), readsLive(approvalPart()), readsLive(null)], [true, false, false]);
  for (const titled of [false, true]) assert.deepEqual(waitingRows(titled, true).map((r) => r.label), termRows(live, "", titled).map((r) => r.label));
  assert.deepEqual(waitingNotes(true, true).map((n) => n.label), answerNotes(true, true, true).map((n) => n.label));
  assert.deepEqual(waitingNotes(true, true).map((n) => n.value.trim()), ["Approves future public cards", "", ""]);
});

test("a link that ends within hours says how many, never 0 days", async () => {
  const { readTerms, termRows } = await load("asks/cardApproval");
  const ends = (days, hours) => termRows(readTerms({ ...approvalTerms({ days }), ...(hours === undefined ? {} : { expires_in_hours: hours }) }), "", true).find((r) => r.label === "Expires").value;
  assert.deepEqual([ends(0, 11), ends(0, 2), ends(0, 1), ends(0, 0), ends(0, -1), ends(-3, -72)], ["In 11 hours", "In 2 hours", "In 1 hour", "In <1 hour", "Already expired", "Already expired"]);
  assert.deepEqual([ends(0), ends(-3), ends(1), ends(2), ends(null)], ["In <12 hours", "Already expired", "In 1 day", "In 2 days", "Never"], "a hub from before it said hours");
});

test("once answered: the card and where its link stands, only where that is certain", async () => {
  const { readTerms, shareChoiceOf, answeredRows, shareSaid } = await load("asks/cardApproval");
  const said = (id, project) => shareSaid({ ...approvalPart(), answer: { value: { kind: "chosen", options: [id] } } }, project);
  assert.deepEqual(["allow_once", "always", "in_app_only", "decline"].map((id) => said(id, true)), ["Allowed once", "Always allowed in project", "Kept in-app", "Declined"]);
  assert.equal(said("always", false), "Always allowed in Assistant");
  assert.equal(shareSaid({ ...approvalPart(), answer: { value: { kind: "text", text: "Later" } } }, true), undefined);
  const answered = (value) => ({ ...approvalPart(), answer: { value } });
  assert.deepEqual([shareChoiceOf(answered({ kind: "chosen", options: ["decline"] })), shareChoiceOf(answered({ kind: "text", text: "Later" })), shareChoiceOf(answered({ kind: "chosen", options: ["other"] })), shareChoiceOf(approvalPart())], ["decline", null, null, null]);
  const link = (opts, choice, settled) => {
    const said = approvalTerms(opts);
    return answeredRows(readTerms(said, said), choice, settled).find((r) => r.label === "Link")?.value;
  };
  const [out, down] = [{ live: true }, { known: true }];
  assert.deepEqual([link(out, "decline"), link(down, "decline"), link(down, "in_app_only"), link(out, "allow_once"), link(out, "always")], ["Public", "Not public", "Not public", "Public", "Public"]);
  assert.deepEqual([link(out, "in_app_only", false), link(out, "in_app_only", true)], [undefined, "Public"], "read a moment before the hub has it down; still out later, it says so");
  assert.deepEqual([link(down, "allow_once"), link({ known: true, used: true }, "allow_once"), link({ known: true, used: true }, "always")], [undefined, "Not public", "Not public"], "its agent has not made it yet; made, then ended or taken down");
  // Of a card the hub does not know by this ask (or a hub that does not say), nothing is said of a link.
  for (const choice of ["allow_once", "always", "in_app_only", "decline"]) assert.deepEqual([link({}, choice), link({ live: true, known: false }, choice)], [undefined, undefined], choice);
  assert.equal(readTerms(approvalTerms({ live: true })).cardKnown, false, "an older hub says nothing beside the terms");
  assert.deepEqual(answeredRows(readTerms(approvalTerms(), { card_known: true }), "decline").map((r) => `${r.label}: ${r.value}`), ["Card: December payroll", "Type: Stat", "Link: Not public"]);
  assert.deepEqual(answeredRows(null, "decline").map((r) => r.label), ["Card", "Type"], "while they are read");
});

test("a share is never answered from a row, a sweep or a key: only on its ask", async () => {
  const Q = await load("asks/quick");
  const { rowAnswer, SHARE_ROW } = await load("asks/rowAnswer");
  const { gistOf } = await load("asks/gist");
  const ask = { id: "ask_1", state: "open", parts: [approvalPart()] };
  assert.equal(Q.quickPlan(ask), null);
  assert.equal(Q.recommended(ask), null);
  assert.equal(Q.recommendationOf(approvalPart()), null);
  assert.equal(Q.outsideOrDeleting(ask), true);
  assert.deepEqual(rowAnswer(ask, () => ({}), () => 0, () => 0), { ok: false, why: SHARE_ROW() });
  assert.equal(gistOf({ ...ask, title: approvalAsk().title, brief: { context: approvalAsk().context } }), "", "its title and its tag say it all");
  // Any other choice is as it was.
  const other = { ...ask, parts: [{ ...approvalPart(), id: "p1" }] };
  assert.equal(Q.recommended(other).label, "Allow once");
  assert.equal(rowAnswer(other, () => ({}), () => 0, () => 0).ok, true);
  assert.equal(gistOf(other), "This card gets a public pill.link anyone with the link can open.");
});

test("the chat takes its own thread's open shares, each where it was asked for, never inside a run", async () => {
  const { chatApprovals, withShares } = await load("chat/approvals");
  const { isCardApprovalPart: draws } = await load("asks/cardApproval");
  const ask = (id, thread, at, part = approvalPart()) => ({ id, thread, raised: { at }, parts: [part] });
  const asks = [ask("ask_b", "thr_1", 30), ask("ask_a", "thr_1", 10), ask("ask_c", "thr_2", 5), ask("ask_d", "thr_1", 7, { ...approvalPart(), answer: {} }), ask("ask_e", "thr_1", 6, { id: "p1", spec: { kind: "approve" } })];
  assert.deepEqual(chatApprovals(asks, "thr_1", draws).map((a) => a.id), ["ask_a", "ask_b"]);
  assert.deepEqual(chatApprovals(asks, null, draws), []);
  assert.deepEqual(chatApprovals(asks, "thr_1", () => false), [], "cards off on the hub: none in the chat");
  const run = (key, at) => ({ kind: "run", key, side: "in", cue: null, bubbles: [{ message: { at } }] });
  const lines = [{ kind: "stamp", key: "s1", text: "" }, run("r1", 10), { kind: "stamp", key: "s2", text: "" }, run("r2", 50), { kind: "typing", key: "typing" }];
  const keys = (shares) => withShares(lines, shares).map((l) => l.key);
  assert.deepEqual(keys([]), ["s1", "r1", "s2", "r2", "typing"]);
  assert.deepEqual(keys([{ id: "b", at: 60, word: "" }, { id: "a", at: 20, word: "" }]), ["s1", "r1", "share-a", "s2", "r2", "share-b", "typing"], "never between a stamp and what it dates; typing stays last");
  assert.deepEqual(keys([{ id: "a", at: 20, word: "" }, { id: "b", at: 21, word: "Declined" }]).slice(1, 4), ["r1", "share-a", "share-b"]);
  assert.deepEqual(withShares([], [{ id: "a", at: 1, word: "" }]).map((l) => l.key), ["share-a"]);
});

test("a typed password is held in the part alone, and goes by cards.approve, never an ask.answer", () => {
  const part = source("asks/CardApprovalPart.tsx");
  assert.doesNotMatch(part, /\bhold\(|localStorage|sessionStorage|deviceDrafts/);
  assert.match(part, /if \(yes && given\) \{\s*try \{\s*await approveShare\(/);
  assert.match(part, /answerOnce\(askId\(\), pid\(\), \{ kind: "chosen", options: \[choice\] \}\)/);
  assert.match(source("chat/cardsData.ts"), /await read\("cards\.approve", args\)/);
  // Another ask drawn in its place starts empty, a rewrite is marked as answerOnce marks one, and typing is not read out.
  assert.match(part, /if \(ask !== read\) \{[^}]*setPassword\(""\);\s*setShown\(false\);/);
  // Asked again for terms not kept yet, never after it is gone or shows another ask.
  assert.match(part, /return \(\) => \{\s*left = true;\s*clearTimeout\(again\);/);
  assert.match(part, /isRewrittenRefusal\(reason\)\) refusedAsRewritten\(/);
  assert.match(part, /aria-live="off"/);
  // The page's own bar never draws a second set of answers for it.
  assert.match(source("asks/AskView.tsx"), /!isOwnPart\(p\) && !drawsCardApproval\(p\)\)\.map/);
  // Drawn only while the hub says its cards are on (the Dark-Merge gate): never by the ask's shape alone.
  assert.match(source("chat/cardsData.ts"), /drawsCardApproval = \(part: unknown\): boolean => isCardApprovalPart\(part\) && cardsOnHub\(\);/);
  assert.match(source("chat/cardsData.ts"), /approveShare\([^)]*\): Promise<void> \{\s*if \(cardsOff\(\)\) return refused\(\);/);
  for (const f of ["asks/AskCard.tsx", "asks/AskView.tsx", "chat/InAppChat.tsx"]) assert.ok(source(f).includes("drawsCardApproval") && !source(f).includes("isCardApprovalPart"), f);
});

const raise = (app, thread, member, opts) => {
  execFileSync(HUB, ["cmd", "ask.raise", J({ thread, to: member, ...approvalAsk(opts) }), "--as-thread-id", thread, "--data", app.hub]);
  return rows(app).filter((a) => a.thread === thread).at(-1).id;
};
/** The hub's own row of a share's approval, as its gate keeps one: the ask is then the gate's, end to end. */
const CARD = "crd_01JD0000000000000000000001";
/** `card`: the hub has that card too, out as a public link, and the ask is about it. */
const own = (app, ask, thread, terms, card = null) => {
  const db = new DatabaseSync(join(app.hub, "cards", "cards.db"));
  try {
    db.exec("PRAGMA busy_timeout = 5000");
    db.prepare("INSERT INTO card_approval (ask, thread, terms_sha256, used_by, created_at, asked, card) VALUES (?, ?, 'digest', NULL, 1, ?, ?)").run(ask, thread, J(terms), card);
    if (!card) return;
    const now = Date.now();
    const body = {
      id: card, token: "AAAAAAAAAAAAAAAAAAAAAA", version: 1, project: null, thread, created_by: { kind: "thread", thread }, created_at: now, updated_at: now,
      payload: { kind: "structured", template: "stat", title: terms.title, subtitle: null, summary: null, data: { value: 81.4 }, accent: null },
      visibility: "public_link", og_mode: "rich", password_hash: null, password_epoch: 0, expires_at: null, revoked_at: null,
    };
    db.prepare("INSERT INTO card (id, token, project, thread, updated_at, body) VALUES (?, ?, NULL, ?, ?, ?)").run(card, body.token, thread, now, J(body));
  } finally {
    db.close();
  }
};
const kept = (app, ask) => {
  const db = new DatabaseSync(join(app.hub, "cards", "cards.db"), { readOnly: true });
  try {
    return db.prepare("SELECT password_hash, password_command FROM card_approval WHERE ask = ?").get(ask);
  } finally {
    db.close();
  }
};
const rows = (app) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "ask" }), "--data", app.hub]).toString()).result.map((x) => x.row);

test("in the live app: a share's own terms and password in Inbox, sent by Enter to the hub, and Allow once in the chat", { timeout: 180_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const member = await app.run(`__pill.the().status.member`);
    const made = await app.run(`__pill.the().send("thread.create", { title: "Assistant", harness: "claude-code" }).answer`);
    const thread = made.output.row.id;
    const ask = raise(app, thread, member, { project: false });
    const button = (root, word) => `[...document.querySelectorAll(${J(root)} + ' .capr .u-btn')].find((b) => b.textContent.trim() === ${J(word)})`;
    const type = (root, words) => app.run(`(() => { const i = document.querySelector(${J(root)} + ' .capr input'); i.focus(); i.value = ${J(words)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    const state = () => rows(app).find((a) => a.id === ask);

    // This demo hub does not say its cards are on: the ask is the plain choice it always was, here and in the chat.
    await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`);
    await app.until(`document.querySelectorAll('.main.akv .aop input').length >= 4`, 30_000);
    assert.equal(await app.run(`!!document.querySelector('.capr')`), false);

    // On, but the hub does not own the ask (it came by ask.raise): its buttons, with no password field.
    await app.run(`__pill.inApp.cards({ cards: [] })`);
    await app.until(`!!document.querySelector('.main.akv .capr[data-terms="none"] .u-btn')`, 10_000);
    assert.equal(await app.run(`!!document.querySelector('.main.akv .capr input')`), false);
    const why = () => app.run(`document.querySelector('.main.akv .akl')?.innerText.includes('An agent wants to share') ?? false`);
    const question = () => app.run(`document.querySelector('.main.akv .akq-h > .akv-q').getBoundingClientRect().width > 1`);
    assert.deepEqual([await why(), await question()], [true, true], "no terms of the hub's to draw: the ask's own words stand");

    // The gate's own ask: its terms and its field, whatever the ask's words say of them.
    own(app, ask, thread, approvalTerms({ title: "January payroll", days: null }));
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`!document.querySelector('.capr')`, 10_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`);
    await app.until(`!!document.querySelector('.main.akv .capr[data-terms="ready"] input[type="password"]')`, 30_000);
    const facts = (root) => app.run(`[...document.querySelectorAll(${J(root)} + ' .capr .nip-kv > div')].map((d) => [...d.children].map((c) => c.textContent.trim()).join(' '))`);
    // Said once: the hub's rows and one line, never its paragraph for the same terms too.
    assert.deepEqual([await why(), await question()], [false, false]);
    const note = () => app.run(`document.querySelector('.main.akv .iac-share-note').textContent.trim()`);
    assert.equal(await note(), "Anyone with the link can open it \u00b7 not end-to-end encrypted");
    assert.deepEqual(await facts(".main.akv"), ["Card January payroll", "Type Stat", "Expires Never", "Password None", "Link preview Shown"]);
    assert.equal(await app.run(`document.querySelectorAll('.main.akv .aop').length`), 0, "no second list of the options");
    const enter = async () => {
      for (const kind of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type: kind, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    };
    await new Promise((r) => setTimeout(r, 900));
    // Enter with no password, or one too short, answers nothing.
    await type(".main.akv", "");
    await enter();
    await type(".main.akv", "abc");
    await app.until(`${button(".main.akv", "Allow once")}.disabled`, 5_000);
    assert.equal(await app.run(`${button(".main.akv", "Decline")}.disabled`), false, "a no needs no password");
    await enter();
    await new Promise((r) => setTimeout(r, 400));
    assert.equal(state().state, "open");
    await type(".main.akv", "open sesame");
    await app.until(`!${button(".main.akv", "Allow once")}.disabled`, 5_000);
    assert.deepEqual((await facts(".main.akv")).slice(3), ["Password Set by you", "Link preview Hidden"]);
    assert.equal(await note(), "Anyone with the link and password can open it \u00b7 not end-to-end encrypted");
    // Show, then Hide: the words stay as typed, and the caret stays in the field.
    // Its name says what a press does; never a pressed state beside it, which would read as the other way round.
    const eye = () => app.run(`(() => { const b = document.querySelector('.main.akv .capr .u-reveal-b'), i = document.querySelector('.main.akv .capr input'); return [b.getAttribute('aria-label'), b.hasAttribute('aria-pressed'), i.type, i.value]; })()`);
    const press = async () => {
      const at = await app.run(`(() => { const r = document.querySelector('.main.akv .capr .u-reveal-b').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
    };
    assert.deepEqual(await eye(), ["Show password", false, "password", "open sesame"]);
    await press();
    await app.until(`document.querySelector('.main.akv .capr input').type === 'text'`, 5_000);
    assert.deepEqual(await eye(), ["Hide password", false, "text", "open sesame"]);
    assert.equal(await app.run(`document.activeElement === document.querySelector('.main.akv .capr input')`), true);
    await press();
    await app.until(`document.querySelector('.main.akv .capr input').type === 'password'`, 5_000);
    assert.deepEqual(await eye(), ["Show password", false, "password", "open sesame"]);
    await enter();
    for (let i = 0; i < 50 && state().state === "open"; i++) await new Promise((r) => setTimeout(r, 200));
    const taken = state();
    assert.deepEqual([taken.state, taken.parts[0].answer.value, taken.parts[0].answer.through], ["answered", { kind: "chosen", options: ["allow_once"] }, "web"]);
    const guard = kept(app, ask);
    assert.match(guard.password_hash, /^\$argon2id\$/);
    assert.match(guard.password_command, /^card-approve:/);
    assert.ok(!J(rows(app)).includes("open sesame"));
    assert.equal(await app.run(`[localStorage, sessionStorage].some((s) => Object.keys(s).some((k) => (s.getItem(k) ?? '').includes('open sesame')))`), false);

    // The In-app chat on that thread: a share's ask in a bubble, named as the hub names its card; answered here it
    // leaves a line in its place.
    const next = raise(app, thread, member, { project: false, title: "Nothing much" });
    const now = Date.now();
    await app.run(`__pill.inApp.standIn(${J({ feed: { rev: 1, thread, typing: false, reactions: {}, messages: [{ message_id: "m1", side: "out", text: "Send Lina the payroll", at: now - 120_000, read_at: now - 110_000 }] } })})`);
    await app.run(`__pill.go({ project: null, screen: { kind: "in-app" } })`);
    // The chat is open as the gate raises it: drawn before the hub keeps its terms, it asks again and has them.
    await app.until(`document.querySelector('.iac-appr .capr')?.dataset.terms === "loading"`, 20_000);
    own(app, next, thread, approvalTerms());
    await app.until(`!!document.querySelector('.iac-appr .capr[data-terms="ready"] input[type="password"]')`, 20_000);
    assert.equal(await app.run(`document.querySelector('.iac-appr .iac-card-t').textContent.trim()`), `Share "December payroll" as a public link?`, "the hub's title, never the ask's");
    assert.deepEqual(await facts(".iac-appr"), ["Type Stat", "Expires In 7 days", "Password None", "Link preview Shown"]);
    await app.until(`!${button(".iac-appr", "Allow once")}.disabled`, 5_000);
    await app.run(`(${button(".iac-appr", "Allow once")}.click(), true)`);
    await app.until(`!document.querySelector('.iac-appr') && [...document.querySelectorAll('.iac-stamp')].some((p) => p.textContent === 'Allowed once')`, 15_000);
    // The line is drawn as it is pressed, before the hub has the answer.
    const inChat = () => rows(app).find((a) => a.id === next);
    for (let i = 0; i < 50 && inChat().state === "open"; i++) await new Promise((r) => setTimeout(r, 200));
    const answered = inChat();
    assert.deepEqual([answered.state, answered.parts[0].answer.value], ["answered", { kind: "chosen", options: ["allow_once"] }]);
    assert.equal(kept(app, next).password_hash, null);
  } finally {
    await app.close();
  }
});

test("in the live app: a change to a link that is out says so in Inbox, in its thread and in the chat, and Decline says it stays out", { timeout: 180_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const member = await app.run(`__pill.the().status.member`);
    const made = await app.run(`__pill.the().send("thread.create", { title: "Assistant", harness: "claude-code" }).answer`);
    const thread = made.output.row.id;
    await app.run(`__pill.inApp.cards({ cards: [] })`);
    // Any read of cards has the hub open its own store of them, which `own` writes into.
    await app.run(`__pill.the().read("cards.list", { assistant: true }).then(() => true)`);
    const ask = raise(app, thread, member, { project: false, live: true });
    // Asked as a new link, its card out since: the hub reads the card as it stands.
    own(app, ask, thread, approvalTerms(), CARD);
    const drawn = (root) =>
      app.run(`(() => {
        const el = document.querySelector(${J(root)} + ' .capr'), pairs = (sel) => [...el.querySelectorAll(sel + ' > div')].map((d) => [...d.children].map((c) => c.textContent.trim()).join(' '));
        const said = [...el.querySelectorAll('.nip-acts .u-btn')].map((b) => [b.textContent.trim(), document.getElementById(b.getAttribute('aria-describedby') ?? '')?.textContent ?? '']);
        return { status: pairs('.nip-kv')[0], does: pairs('.capr-does'), said };
      })()`);
    const want = {
      status: "Status Already public",
      does: ["Always in Assistant Approves future public cards", "Keep in-app Takes down the link", "Decline Leaves the link public"],
      said: [["Allow once", ""], ["Always in Assistant", "Approves future public cards"], ["Keep in-app", "Takes down the link"], ["Decline", "Leaves the link public"]],
    };
    const title = 'Change the public link of "December payroll"?';
    await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`);
    await app.until(`!!document.querySelector('.main.akv .capr[data-terms="ready"]')`, 30_000);
    assert.deepEqual(await drawn(".main.akv"), want);
    assert.ok(await app.run(`document.querySelector('.main.akv').innerText.includes(${J(title)})`), "the page is titled as a change");
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`!!document.querySelector('.th article.ask .capr[data-terms="ready"]')`, 30_000);
    assert.deepEqual(await drawn(".th article.ask"), want);
    assert.ok(await app.run(`document.querySelector('.th article.ask h3').innerText.includes(${J(title)})`));
    const now = Date.now();
    await app.run(`__pill.inApp.standIn(${J({ feed: { rev: 1, thread, typing: false, reactions: {}, messages: [{ message_id: "m1", side: "out", text: "Make the link last longer", at: now - 120_000, read_at: now - 110_000 }] } })})`);
    await app.run(`__pill.go({ project: null, screen: { kind: "in-app" } })`);
    await app.until(`!!document.querySelector('.iac-appr .capr[data-terms="ready"]')`, 20_000);
    assert.deepEqual(await drawn(".iac-appr"), want);
    assert.equal(await app.run(`document.querySelector('.iac-appr .iac-card-t').textContent.trim()`), title);
    // On phones, a narrow one too: every value on one edge, and a note that wraps leaves no word alone on its last line.
    for (const width of [390, 360, 320]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height: 844, deviceScaleFactor: 2, mobile: true });
      // The window has its new width before the app hears of it: until it has the phone's frame, the desk's is what is measured.
      await app.until(`innerWidth === ${width} && !!document.querySelector('.app.phn .iac-appr .capr[data-terms="ready"]')`, 10_000);
      const set = await app.run(`(() => {
        const el = document.querySelector('.iac-appr .capr'), dds = [...el.querySelectorAll('.nip-kv dd, .capr-does dd')];
        const lines = (dd) => { const t = dd.firstChild, tops = []; for (const m of t.data.matchAll(/\\S+/g)) { const r = document.createRange(); r.setStart(t, m.index); r.setEnd(t, m.index + m[0].length); const top = Math.round(r.getBoundingClientRect().top); tops.at(-1)?.top === top ? tops.at(-1).words.push(m[0]) : tops.push({ top, words: [m[0]] }); } return tops.map((l) => l.words.join(' ')); };
        const wide = el.getBoundingClientRect().right;
        return { edges: new Set(dds.map((d) => Math.round(d.getBoundingClientRect().left))).size, notes: [...el.querySelectorAll('.capr-does dd')].map(lines), past: dds.filter((d) => d.getBoundingClientRect().right > wide + 1).length };
      })()`);
      assert.deepEqual([set.edges, set.past], [1, 0], `${width}: ${J(set)}`);
      for (const note of set.notes) assert.ok(note.length === 1 || note.at(-1).includes(" "), `${width}: ${J(note)}`);
      if (width === 390) assert.ok(set.notes.every((n) => n.length === 1), `${width}: each on one line ${J(set.notes)}`);
    }
    await new Promise((r) => setTimeout(r, 900));
    await app.run(`([...document.querySelectorAll('.iac-appr .u-btn')].find((b) => b.textContent.trim() === 'Decline').click(), true)`);
    await app.until(`!document.querySelector('.iac-appr') && [...document.querySelectorAll('.iac-stamp')].some((p) => p.textContent === 'Declined \u00b7 link still public')`, 15_000);
    // Its page in Inbox once answered: the answer and the hub's words for it, never the ask's paragraph and options again.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`);
    await app.until(`!!document.querySelector('.main.akv .capr-done[data-terms="ready"]')`, 30_000);
    const page = await app.run(`(() => { const el = document.querySelector('.main.akv'); return { facts: [...el.querySelectorAll('.capr-done .nip-kv > div')].map((d) => [...d.children].map((c) => c.textContent.trim()).join(' ')), answer: el.querySelector('.capr-done .dec b').textContent, again: el.innerText.includes('An agent wants') || !!el.querySelector('.akv-os') }; })()`);
    assert.deepEqual(page, { facts: ["Card December payroll", "Type Stat", "Link Public"], answer: "Declined", again: false });
  } finally {
    await app.close();
  }
});

test("a press is timed from its own key, never from one let go before it; what moved counts again a moment later", async () => {
  const had = globalThis.window;
  globalThis.window = new EventTarget();
  try {
    const F = await load("asks/focusQueue");
    const key = (type, name = "Enter") => window.dispatchEvent(Object.assign(new Event(type), { key: name }));
    const pause = (ms) => new Promise((r) => setTimeout(r, ms));
    const click = { isTrusted: true, detail: 0, get timeStamp() { return performance.now(); } };
    for (const [name, over] of [["Enter", () => key("keyup")], [" ", () => key("keyup", " ")], ["Enter", () => window.dispatchEvent(new Event("blur"))]]) {
      const before = performance.now();
      key("keydown", name);
      const went = performance.now();
      await pause(30);
      const own = F.clickStart(click);
      assert.ok(own >= before && own <= went, "the key's own click, from when it went down");
      over();
      const space = F.clickStart(click);
      assert.ok(space >= before && space <= went, "and as it lets go");
      await pause(30);
      const now = performance.now();
      assert.ok(F.clickStart(click) >= now, "a screen reader's, with no key: from the click");
    }
    F.moved(["x"]);
    const at = performance.now();
    assert.equal(F.pressCounts("x", at), false);
    await new Promise((done) => F.onceCounts("x", done, () => false));
    assert.ok(performance.now() - at >= F.HOLD - 1 && F.pressCounts("x", performance.now()));
    let told = false;
    F.moved(["x"]);
    F.onceCounts("x", () => (told = true), () => true);
    await pause(F.HOLD + 100);
    assert.equal(told, false, "gone from the page: told nothing");
  } finally {
    if (had === undefined) delete globalThis.window;
    else globalThis.window = had;
  }
});

test("where the answers stand is where they are laid out: down to the box round them, whatever box each is placed in", async () => {
  const { standsAt } = await load("asks/focusQueue");
  const el = (offsetTop, offsetParent) => ({ offsetTop, offsetParent, getBoundingClientRect: () => assert.fail("never as painted") });
  const body = el(0, null);
  const page = el(40, body);
  assert.equal(standsAt(el(200, el(24, page)), page), 224, "through a box placed between");
  const plain = el(40, body);
  assert.equal(standsAt(el(264, body), plain), 224, "where the box itself places nothing");
});

/** What the first-press tests below share: a thread to ask in, the mouse, the keyboard, and an ask's own state. */
async function pressing(app) {
  const member = await app.run(`__pill.the().status.member`);
  const thread = (await app.run(`__pill.the().send("thread.create", { title: "Payroll", harness: "claude-code" }).answer`)).output.row.id;
  const state = (ask) => rows(app).find((a) => a.id === ask).state;
  const answered = async (ask, what) => {
    for (let i = 0; i < 25 && state(ask) === "open"; i++) await wait(200);
    assert.equal(state(ask), "answered", what);
  };
  const mouse = async (find) => {
    const at = await app.run(`(() => { const r = ${find}.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
  };
  const button = (word) => `[...document.querySelectorAll('.main.akv .capr .nip-acts .u-btn')].find((b) => b.textContent.trim() === ${J(word)})`;
  const terms = (...asks) => app.run(`__pill.inApp.cards(${J({ cards: [], approvals: Object.fromEntries(asks.map((a) => [a, approvalTerms()])) })}).then(() => true)`);
  const enter = async () => {
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  };
  return { member, thread, state, answered, mouse, button, terms, enter };
}
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

test("in the live app: a share that slides up as the ask before it is answered takes the first press", { timeout: 180_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    // A page under test moves nothing unless it asks to (`shell/spatialTransition.ts`): here the slide is the point.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_MOTION__ = true;" });
    await app.send("Page.reload");
    await wait(500);
    await app.until(`typeof __pill !== 'undefined' && !!__pill.inApp && __pill.the().status.caughtUp === true && !!document.querySelector('.app.r27')`, 30_000);
    const { member, thread, answered, mouse, button, terms, enter } = await pressing(app);
    // The newest ask is answered from the list; the share, next after it, slides up into its place. By the mouse, then
    // by the keyboard on a yes: each once, a moment after it came.
    for (const [word, how] of [["Decline", "mouse"], ["Allow once", "keyboard"]]) {
      const share = raise(app, thread, member, { project: false });
      await terms(share);
      execFileSync(HUB, ["cmd", "ask.raise", J({ thread, to: member, title: "Post the December numbers?", context: "December's payroll is closed and matches the bank. Posting it lets the team see the totals. Say yes to post them now, or no to keep them back.", parts: [{ id: "p1", kind: "approve", action: "Post the numbers", does: "Posts them to the team.", where: "The team's page", undo: "Delete the post." }] }), "--as-thread-id", thread, "--data", app.hub]);
      const before = rows(app).filter((a) => a.thread === thread).at(-1).id;
      assert.notEqual(before, share);
      await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
      const row = `document.querySelector('.main.akn li[data-ask-id="${before}"] > .ar')`;
      // Its group may be folded: the newest of it stands first.
      await app.until(`!!${row} || ([...document.querySelectorAll('.main.akn button')].filter((b) => /^Non-blocking/.test(b.textContent.trim()) && b.getAttribute('aria-expanded') === 'false').forEach((b) => b.click()), false)`, 20_000);
      await app.run(`(${row}.click(), true)`);
      await app.until(`document.querySelector('.main.akv')?.dataset.ask === ${J(before)} && !!document.querySelector('.main.akv .akb .btn.pri:not(:disabled)')`, 20_000);
      await wait(900);
      await mouse(`document.querySelector('.main.akv .akb .btn.pri')`);
      await app.until(`document.querySelector('.main.akv')?.dataset.ask === ${J(share)} && !!document.querySelector('.main.akv .capr[data-terms="ready"]')`, 10_000);
      assert.equal(await app.run(`document.querySelector('.main.akv').dataset.handed`), "", "it was handed over: it slid in");
      await wait(1_200);
      if (how === "mouse") await mouse(button(word));
      else {
        await app.run(`(${button(word)}.focus(), true)`);
        await enter();
      }
      await answered(share, `${how}: the first press`);
    }
  } finally {
    await app.close();
  }
});

test("in the live app: a share that a toast moved is held as it moves, keeps the keyboard, and takes the first press after", { timeout: 180_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const { member, thread, answered, mouse, button, terms, enter } = await pressing(app);
    // A toast that stays moves the page down under itself: held as it moves, the keyboard's place kept, then as before.
    const open = async (ask) => {
      await app.run(`__pill.go({ project: null, screen: { kind: "usage" } })`);
      await app.until(`!document.querySelector('.main.akv')`, 10_000);
      await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`);
      await app.until(`!!document.querySelector('.main.akv .capr[data-terms="ready"]') && !${button("Allow once")}.disabled`, 20_000);
      await wait(900);
    };
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
    await app.until(`innerWidth === 390 && !!document.querySelector('.app.phn')`, 10_000);
    const down = () => app.run(`Math.round(document.querySelector('.main.akv .nip-acts').getBoundingClientRect().top)`);
    for (const [word, how] of [["Decline", "mouse"], ["Allow once", "keyboard"]]) {
      const share = raise(app, thread, member, { project: false });
      await terms(share);
      await open(share);
      const was = await down();
      if (how === "keyboard") await app.run(`(${button(word)}.focus(), true)`);
      await app.run(`(() => {
        window.__seen = [];
        const look = () => {
          const b = ${button(word)};
          if (!b) return;
          window.__seen.push([b.disabled, b.getAttribute('aria-disabled') === 'true', document.activeElement === b]);
          requestAnimationFrame(look);
        };
        look();
        __pill.toast({ id: "stays", text: "Update ready", duration: 0 });
        return true;
      })()`);
      await app.until(`document.documentElement.dataset.uToastPersistent === "1"`, 5_000);
      await wait(1_400);
      assert.ok((await down()) >= was + 16, "the toast moved the answers");
      const seen = await app.run(`window.__seen`);
      assert.ok(seen.some(([, held]) => held), "held as they moved");
      assert.ok(!seen.some(([off]) => off), "never off: its terms were read long before");
      assert.equal(seen.at(-1)[1], false, "and back");
      if (how === "keyboard") {
        assert.ok(seen.every(([, , on]) => on), "the keyboard stayed on it");
        await enter();
      } else await mouse(button(word));
      await answered(share, `${how}, under a toast: the first press`);
      await app.run(`__pill.toasts.dismissAll().then(() => true)`);
      await app.until(`document.documentElement.dataset.uToastPersistent !== "1"`, 5_000);
    }
  } finally {
    await app.close();
  }
});

test("in the live app, on a phone: a press on where another answer stood is not taken, a yes waits for terms that could be read, and a failed read still says what each no does", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 390, height: 844, hover: false, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    const member = await app.run(`__pill.the().status.member`);
    const made = await app.run(`__pill.the().send("thread.create", { title: "Assistant", harness: "claude-code" }).answer`);
    const thread = made.output.row.id;
    const now = Date.now();
    // Enough said before it for the chat to scroll.
    const messages = Array.from({ length: 24 }, (_, i) => ({ message_id: `m${i}`, side: i % 2 ? "in" : "out", text: `Line ${i} of what was said about the payroll before now`, at: now - (60 - i) * 60_000, read_at: now - (59 - i) * 60_000 }));
    await app.run(`__pill.inApp.standIn(${J({ feed: { rev: 1, thread, typing: false, reactions: {}, messages } })})`);
    const roots = { inbox: ".main.akv", chat: ".iac-appr" };
    const LONG = "December payroll for the Dubai, Tallinn and Karachi teams, with the bonuses paid late and the two corrections from November";
    const wait = (ms) => new Promise((r) => setTimeout(r, ms));
    // Drawn with its terms on their way, held until `__come` is called with them (or `__fail` refuses them).
    const open = async (where, opts) => {
      const ask = raise(app, thread, member, { project: false, ...opts });
      await app.run(`__pill.inApp.cards({ cards: [], approvals: { ${J(ask)}: new Promise((yes, no) => { window.__come = yes; window.__fail = () => no(new Error('database is locked')); }) } }).then(() => true)`);
      await app.run(`__pill.go(${J(where === "inbox" ? { project: null, screen: { kind: "needs", ask } } : { project: null, screen: { kind: "in-app" } })})`);
      await app.until(`!!document.querySelector('${roots[where]} .capr[data-terms="loading"]')`, 20_000);
      await wait(900);
      return ask;
    };
    const BUTTONS = (where) => `Object.fromEntries([...document.querySelectorAll('${roots[where]} .capr .nip-acts .u-btn')].map((b) => [b.textContent.trim(), b.disabled ? 'off' : b.getAttribute('aria-disabled') === 'true' ? 'held' : 'on']))`;
    // How far down the bubble or the page the answers stand, never how far down the part: what is over the part counts.
    const READ = (where) => `(() => {
      const box = document.querySelector('${roots[where]}'), el = box.querySelector('.capr'), acts = el.querySelector('.nip-acts');
      return { down: Math.round(acts.getBoundingClientRect().top - box.getBoundingClientRect().top), top: Math.round(box.getBoundingClientRect().top), labels: [...el.querySelectorAll('.nip-kv dt, .capr-does dt')].map((d) => d.textContent), does: [...el.querySelectorAll('.capr-does dd')].map((d) => d.textContent.trim()), buttons: ${BUTTONS(where)} };
    })()`;
    const read = (where) => app.run(READ(where));
    const press = (where, word) => app.run(`([...document.querySelectorAll('${roots[where]} .capr .u-btn')].find((b) => b.textContent.trim() === '${word}').click(), true)`);
    const state = (ask) => rows(app).find((a) => a.id === ask).state;
    const answered = async (ask, what) => {
      for (let i = 0; i < 50 && state(ask) === "open"; i++) await wait(200);
      assert.equal(state(ask), "answered", what);
    };
    // Its terms land, and in the same breath, before they are painted, `word` is pressed. Where they stand is read before
    // the press, which may take the ask away; how the buttons are drawn, once it is over, where they still are.
    const land = (where, terms, word) =>
      app.run(`new Promise((done, fail) => {
        const el = document.querySelector('${roots[where]} .capr');
        const seen = new MutationObserver(() => {
          if (el.dataset.terms !== 'ready') return;
          seen.disconnect();
          try {
            const now = ${READ(where)};
            [...el.querySelectorAll('.u-btn')].find((b) => b.textContent.trim() === ${J(word)}).click();
            setTimeout(() => done({ ...now, buttons: document.querySelector('${roots[where]} .capr .nip-acts') ? ${BUTTONS(where)} : null }), 100);
          } catch (e) { fail(e); }
        });
        seen.observe(el, { attributes: true, childList: true, subtree: true });
        setTimeout(() => fail(new Error('its terms never landed')), 10000);
        __come(${J(terms)});
      })`);
    const NO = { "Keep in-app": "on", Decline: "on" };
    const YES = { "Allow once": "on", "Always in Assistant": "on" };
    const OFF = { "Allow once": "off", "Always in Assistant": "off" };

    // The room kept is what they take, an agent's own password with it: nothing moves, and a no counts at once.
    for (const opts of [{ live: true }, { live: false }, { by: "agent" }]) {
      const ask = await open("inbox", opts);
      const before = await read("inbox");
      assert.deepEqual(before.buttons, { ...OFF, ...NO }, "a no never waits for them");
      const after = await land("inbox", approvalTerms(opts), "Decline");
      assert.deepEqual([after.down, after.labels], [before.down, before.labels], `${J(opts)}: nothing moved`);
      await answered(ask, J(opts));
    }
    // A yes begun before its terms could be read is not taken; it is drawn off until it counts, a no is not.
    {
      const ask = await open("inbox", {});
      const after = await land("inbox", approvalTerms(), "Allow once");
      assert.deepEqual(after.buttons, { ...OFF, ...NO });
      await app.until(`JSON.stringify(${BUTTONS("inbox")}) === ${J(J({ "Allow once": "on", "Always in Assistant": "on", "Keep in-app": "on", Decline: "on" }))}`, 5_000);
      assert.equal(state(ask), "open");
      await press("inbox", "Allow once");
      await answered(ask, "a moment later it is");
    }
    // What moves them all the same: a title that wraps, a link out since it was asked, the chat's own heading (scrolled
    // up, where the bubble's top stays and its answers go down). The press is not taken, and nothing looks ready.
    for (const [where, opts, terms, word] of [
      ["inbox", {}, approvalTerms({ title: LONG }), "Decline"],
      ["inbox", {}, approvalTerms({ live: true }), "Keep in-app"],
      ["chat", {}, approvalTerms(), "Decline"],
      ["chat", {}, approvalTerms({ title: LONG }), "Keep in-app"],
    ]) {
      const what = `${where}, ${terms.title}, live ${terms.already_public}`;
      const ask = await open(where, opts);
      if (where === "chat") {
        await app.run(`(() => { const log = document.querySelector('.iac-log'); log.scrollTop -= 120; log.dispatchEvent(new Event('scroll')); return true; })()`);
        await wait(300);
      }
      const before = await read(where);
      const after = await land(where, terms, word);
      assert.ok(after.down >= before.down + 16, `${what}: they moved, ${before.down} to ${after.down}`);
      if (where === "chat") assert.equal(after.top, before.top, `${what}: scrolled up, its top stays`);
      assert.deepEqual(after.buttons, { ...OFF, "Keep in-app": "held", Decline: "held" }, what);
      await app.until(`JSON.stringify(${BUTTONS(where)}) === ${J(J({ ...YES, ...NO }))}`, 5_000);
      assert.equal(state(ask), "open", `${what}: not taken`);
      await press(where, word);
      await answered(ask, `${what}: a moment later it is`);
    }
    // Its terms refused, in the chat, where nothing else says them.
    await open("chat", { live: true });
    await app.run(`(__fail(), true)`);
    await app.until(`document.querySelector('.iac-appr .capr')?.dataset.terms === 'failed'`, 5_000);
    assert.deepEqual((await read("chat")).does, ["Approves future public cards", "Takes down any live link", "Leaves any live link public"]);
    await wait(900);
    await press("chat", "Keep in-app");
    await app.until(`!document.querySelector('.iac-appr') && [...document.querySelectorAll('.iac-stamp')].some((p) => p.textContent === 'Kept in-app \u00b7 any live link taken down')`, 15_000);

    // An answered one's page: bars while its terms are read; the ask's own words where they are not to be had.
    for (const [how, terms] of [["__come", approvalTerms({ known: true })], ["__fail", null]]) {
      const ask = await open("inbox", {});
      await press("inbox", "Decline");
      await answered(ask, how);
      await app.run(`__pill.go({ project: null, screen: { kind: "usage" } })`);
      await app.until(`!document.querySelector('.main.akv')`, 10_000);
      await app.run(`__pill.inApp.cards({ cards: [], approvals: { ${J(ask)}: new Promise((yes, no) => { window.__come = yes; window.__fail = () => no(new Error('offline')); }) } }).then(() => true)`);
      await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`);
      await app.until(`!!document.querySelector('.main.akv .capr-done[data-waiting]')`, 20_000);
      await app.run(`(${how}(${J(terms)}), true)`);
      if (terms) await app.until(`document.querySelector('.main.akv .capr-done[data-terms="ready"]:not([data-waiting]) .nip-kv')?.innerText.includes('Not public')`, 5_000);
      else await app.until(`!document.querySelector('.main.akv .capr-done') && !!document.querySelector('.main.akv .akv-os') && document.querySelector('.main.akv').innerText.includes('An agent wants')`, 5_000);
      if (!terms) assert.equal(await app.run(`document.querySelector('.main.akv .akv-dec .dec b').textContent`), "Declined");
    }
    // Its headline there too is the button's words as done, never the ask's own label for them, which its asker wrote.
    const inProject = (await app.run(`__pill.the().send("thread.create", ${J({ title: "Close", harness: "claude-code", project: app.world.projects[0] })}).answer`)).output.row.id;
    for (const [word, said] of [["Keep in-app", "Kept in-app"], ["Always in project", "Always allowed in project"]]) {
      const ask = raise(app, inProject, member, {});
      await app.run(`__pill.inApp.cards(${J({ cards: [], approvals: { [ask]: approvalTerms() } })}).then(() => true)`);
      await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`);
      await app.until(`[...document.querySelectorAll('.main.akv .capr .u-btn')].some((b) => b.textContent.trim() === ${J(word)} && !b.disabled)`, 20_000);
      await wait(900);
      await press("inbox", word);
      await answered(ask, word);
      await app.run(`__pill.go({ project: null, screen: { kind: "usage" } })`);
      await app.until(`!document.querySelector('.main.akv')`, 10_000);
      await app.run(`__pill.inApp.cards({ cards: [], approvals: { ${J(ask)}: Promise.reject(new Error('offline')) } }).then(() => true)`);
      await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`);
      await app.until(`!!document.querySelector('.main.akv .akv-os') && !document.querySelector('.main.akv .capr-done')`, 20_000);
      assert.equal(await app.run(`document.querySelector('.main.akv .akv-dec .dec b').textContent`), said);
    }
  } finally {
    await app.close();
  }
});
