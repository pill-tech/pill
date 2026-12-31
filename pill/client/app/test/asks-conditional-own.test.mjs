// A part answered by its own controls (a secret, a pre-flight approval, computer use, a private value) that is asked only
// under an earlier answer (`when`), on a real page against a real hub. The page shows it as soon as the option it hangs
// on is picked, before the hub asks it: pressing its own button answers what it waits on first, comment and all, then
// sends it. Answered first by the bar instead, the ask is answered and the optional part stays answerable, on its page,
// opened again later, and on the card in its thread. What is typed in it is never lost on the way, whatever is refused.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { load } from "./ts.mjs";
import { API_HASH, API_ID, COMMENT, J, WHEN, askRow, barSend, cmd, errOf, field, fillSecret, fromList, hang, keep, lag, open, part, partOf, pick, press, raise, rows, save, secretPart, sent, sleep, typeIn, values, view, waitFor, writeComment } from "./conditional-own-world.mjs";

const step = (what) => console.log(`step: ${what}`);
const W = await load("asks/when");
const R = await load("asks/refusal");
const O = await load("asks/ownParts");
const Q = await load("asks/quick");

// ---- The rules, with no page ----

const p = (id, when, answer) => ({ id, ...(when ? { when } : {}), ...(answer ? { answer: { value: answer } } : {}) });
const on = (dep) => ({ selected: { part: dep, option: "a" } });
const A = { kind: "chosen", options: ["a"] };

test("prerequisitePartIds: what a part waits on, unanswered, each once and before what waits on it", () => {
  const ids = W.prerequisitePartIds;
  assert.deepEqual(ids([p("p1"), p("p2", on("p1"))], "p2"), ["p1"], "one");
  assert.deepEqual(ids([p("p1")], "p1"), [], "none");
  assert.deepEqual(ids([p("p3", on("p2")), p("p2", on("p1")), p("p1")], "p3"), ["p1", "p2"], "a chain, in the order to answer it, however the ask lists them");
  assert.deepEqual(ids([p("p1", null, A), p("p2", on("p1")), p("p3", on("p2"))], "p3"), ["p2"], "one answered already is left out");
  assert.deepEqual(ids([p("p1"), p("p2", on("p1"), A), p("p3", on("p2"))], "p3"), ["p1"], "and looked through");
  assert.deepEqual(ids([p("p1"), p("p2", on("p1")), p("p3", { all: [on("p2"), { not: on("p1") }] })], "p3"), ["p1", "p2"], "two ways to one: once");
  assert.deepEqual(ids([p("a", on("b")), p("b", on("a"))], "a"), ["b"], "a cycle ends");
  assert.deepEqual(ids([p("a", on("a"))], "a"), [], "never itself");
  assert.deepEqual(ids([p("p2", on("gone"))], "p2"), [], "a part the ask does not have");
  assert.deepEqual(ids([p("p1")], "gone"), []);
});

test("neededFor: only the answers that bring a part in are sent for it", () => {
  const parts = [p("p1"), p("p2"), p("p3", { any: [on("p1"), on("p2")] })];
  assert.deepEqual(W.neededFor(parts, "p3", [{ id: "p1", value: A }, { id: "p2", value: A }]), ["p2"], "one of two is enough");
  assert.deepEqual(W.neededFor(parts, "p3", [{ id: "p1", value: A }]), ["p1"]);
  assert.equal(W.neededFor(parts, "p3", [{ id: "p1", value: { kind: "chosen", options: ["b"] } }]), null, "the other branch");
  assert.deepEqual(W.neededFor([p("p1"), p("p2", on("p1")), p("p3", on("p2"))], "p3", [{ id: "p1", value: A }, { id: "p2", value: A }]), ["p1", "p2"], "a chain needs both");
});

test("closesWith: whether these answers leave nothing required open", () => {
  const parts = [p("p1"), { ...p("p2", on("p1")), required: false }, { ...p("extra"), required: false }];
  assert.equal(W.closesWith(parts, new Map([["p1", A]])), true);
  assert.equal(W.closesWith(parts, new Map([["extra", A]])), false, "the required one is still open");
  assert.equal(W.closesWith([...parts, p("p4")], new Map([["p1", A]])), false, "another required one");
  assert.equal(W.closesWith([p("p1"), p("p2", on("p1"))], new Map([["p1", A]])), false, "it opens a required follow-up");
  assert.equal(W.closesWith([p("p1"), p("p2", on("p1"))], new Map([["p1", { kind: "chosen", options: ["b"] }]])), true, "the branch without it");
});

test("yesOnItsOwn: a yes another part's button never gives for the member", () => {
  const y = (kind, gate, spec = {}) => Q.yesOnItsOwn({ gate }, { spec: { kind, ...spec } });
  assert.equal(y("draft"), true);
  assert.equal(y("spend"), true);
  for (const gate of ["outside", "irreversible"]) for (const kind of ["approve", "change"]) assert.equal(y(kind, gate), true, `${kind}, ${gate}`);
  assert.equal(y("approve", undefined, { action: "Delete the old bot" }), true);
  assert.equal(y("approve", undefined, { action: "Restart the bot" }), false);
  assert.equal(y("change", "spends"), false);
  assert.equal(y("choice", "outside"), false, "a choice is no yes");
});

test("the hub's word that a part is not asked yet, in plain words, the value kept", () => {
  const reason = "that part is not active under the current answers";
  assert.equal(R.refusalWords(reason), "Answer the earlier question first, then try again.");
  assert.equal(R.faultKindOf(R.refusalWords(reason)), "refused");
  const r = R.secretRefusal(reason, { why: "conflict" }, { name: "k", who: "Hive", exists: false });
  assert.deepEqual([r.words, r.keep, r.replace, r.block, r.missing], [R.ANSWER_EARLIER(), true, false, false, false]);
});

test("lateOwnPart: on an answered ask, only a part with its own controls, asked and not answered", () => {
  const ask = { state: "answered" };
  const asked = new Set(["s", "t", "l"]);
  const secret = { id: "s", spec: { kind: "secret" } };
  assert.equal(O.lateOwnPart(ask, secret, asked), true);
  assert.equal(O.lateOwnPart({ state: "open" }, secret, asked), false);
  assert.equal(O.lateOwnPart({ state: "withdrawn" }, secret, asked), false);
  assert.equal(O.lateOwnPart(ask, secret, new Set()), false, "not asked under its answers");
  assert.equal(O.lateOwnPart(ask, { ...secret, answer: { value: {} } }, asked), false);
  assert.equal(O.lateOwnPart(ask, { id: "t", spec: { kind: "text" } }, asked), false, "words left blank stay Not answered");
  for (const kind of ["private", "connect", "computer_use", "outward_draft", "preflight_approval", "secret_lease"]) assert.equal(O.isOwnPart({ spec: { kind } }), true, kind);
  for (const kind of ["text", "choice", "approve", "draft", "spend", undefined]) assert.equal(O.isOwnPart({ spec: { kind } }), false, String(kind));
});

// ---- The page ----

/**
 * Each command sent (`__sent`) and what the hub said of each answer to a part (`__settled`), and `record.rows` answered
 * `window.__slow` ms late: the moment between an answer and its record.
 */
const spy = `(() => { const t = __pill.the(); if (t.__own) return true; t.__own = true; window.__sent = []; window.__settled = []; const s = t.send.bind(t); t.send = (n, a, o) => { window.__sent.push([n, a?.part ?? null]); const going = s(n, a, o); if (n === 'ask.answer') going.answer.then((r) => window.__settled.push({ ask: a.ask, part: a.part, ok: r.ok })); return going; }; const r = t.read.bind(t); t.read = (n, a) => n === 'record.rows' && window.__slow ? new Promise((d) => setTimeout(d, window.__slow)).then(() => r(n, a)) : r(n, a); return true; })()`;
const sentParts = (app) => app.run(`window.__sent.filter(([n]) => n.startsWith('ask.answer'))`);
/** How `ask` stands on the page: the words in `field`, where the caret is, and the answers its copy has. */
const pageSays = (app, id, field) =>
  app.run(`(() => { const a = document.activeElement; const r = __pill.the().row('ask', ${J(id)}); return { typed: ${field}?.value ?? null, caret: a ? a.tagName + '.' + a.className : null, copy: r ? { state: r.state, rev: r.rev, answered: r.parts.filter((p) => p.answer).map((p) => p.id) } : null }; })()`);
/**
 * What was sent, against `want`. Otherwise it fails with what tells words never typed from words typed and dropped: the
 * page as it stood before the press (`before`, of `pageSays`), all it sent, and each part as the hub has it.
 */
async function sentAre(app, id, want, before) {
  const got = await sentParts(app);
  const said = J(got) === J(want) ? "" : `\nbefore the press: ${J(before)}\nsent: ${J(await app.run("window.__sent"))}\nthe hub's parts: ${J(askRow(app.hub, id)?.parts.map((p) => ({ id: p.id, required: p.required, answer: p.answer ?? null })) ?? null)}`;
  assert.equal(J(got), J(want), `the answers sent${said}`);
}
/** `waitFor` the secret saved; never saved, it says what the press came to: what was sent, the fields' lengths, what was said. */
async function waitSaved(app, id, name, root) {
  try {
    await waitFor("saved", () => savedAs(app.hub, id, name));
  } catch (e) {
    const page = await app.run(`(() => { const c = ${root}; const b = ${save(root)}; return { sent: window.__sent, fields: [...(c?.querySelectorAll('.vf-f :is(input, textarea)') ?? [])].map((f) => f.value.length), save: b?.outerHTML.slice(0, 300) ?? null, said: c?.querySelector('.um-secret')?.innerText.slice(0, 600) ?? null }; })()`);
    throw new Error(`${e.message}\nthe page: ${J(page)}\nthe hub's parts: ${J(askRow(app.hub, id)?.parts.map((p) => ({ id: p.id, answer: p.answer ?? null })) ?? null)}`);
  }
}
/** Marks the secret's field, and whether it ever left the page since: a value typed lives in that very element. */
const watchField = (app, root) => app.run(`(() => { const f = ${field(root, "api_hash")}; window.__fieldGone = false; window.__watch?.disconnect(); window.__watch = new MutationObserver(() => { if (!f.isConnected) window.__fieldGone = true; }); window.__watch.observe(document.body, { childList: true, subtree: true }); return true; })()`);
const errors = (app) => app.said.filter((s) => s.level === "error" && !/favicon|ERR_|net::/i.test(s.text));

async function withApp(t, run, size = { width: 1440, height: 900, hover: true }) {
  const app = await openApp({ ...size, room: 64, signal: t.signal });
  try {
    await app.listen();
    const thread = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
    assert.ok(thread, "the seeded thread");
    await app.run(spy);
    await app.run(lag);
    await run(app, thread);
    assert.deepEqual(errors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
}
const savedAs = (hub, id, name) => {
  const v = partOf(hub, id, "p2")?.answer?.value;
  return v?.kind === "given" && v.kept === name;
};

test("Journeys 1 and 4: one press saves the secret and what it waits on; refused or missing, nothing typed is lost", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    step("the choice as recommended with a comment, the secret filled, Save secret pressed at once");
    const id = raise(app.hub, thread, "Telegram sign-in (one press)", [secretPart("tg-one")]);
    await open(app, id);
    const p2 = part(id, "p2");
    await writeComment(app, id, COMMENT);
    await fillSecret(app, p2);
    await app.run(`window.__sent = []; window.__slow = 700; true`);
    await press(app, save(p2));
    await app.until(sent(p2), 20_000);
    assert.deepEqual(await sentParts(app), [["ask.answer", "p1"], ["ask.answer", "p2"]], "each in an answer of its own, in order");
    const first = partOf(app.hub, id, "p1").answer;
    assert.deepEqual(first.value, { kind: "chosen", options: ["app"] });
    assert.equal(first.note, COMMENT, "its comment went with it");
    assert.ok(savedAs(app.hub, id, "tg-one"), J(partOf(app.hub, id, "p2").answer));
    assert.doesNotMatch(J(askRow(app.hub, id)), new RegExp(`${API_HASH}|${API_ID}`), "the record holds the name alone");
    assert.equal(await app.run(`location.hash.includes(${J(id)})`), true, "still on the ask");
    await app.until(`!!${part(id, "p1")}.querySelector('.akv-o[data-chosen]')`, 10_000);

    step("the earlier answer refused by the hub: said by the secret, nothing of it sent, its values still there");
    const no = raise(app.hub, thread, "Telegram sign-in (refused)", [secretPart("tg-refused")]);
    await open(app, no);
    const n2 = part(no, "p2");
    await fillSecret(app, n2);
    await watchField(app, n2);
    await app.run(`(() => { const t = __pill.the(); const s = t.send.bind(t); t.send = (n, a, o) => s(n, n === 'ask.answer' && a?.part === 'p1' && window.__bad ? { ...a, value: { kind: 'chosen', options: ['nope'] } } : a, o); window.__bad = true; window.__sent = []; return true; })()`);
    await press(app, save(n2));
    await app.until(`${errOf(n2)} !== ''`, 20_000);
    assert.deepEqual(await values(app, n2), [API_ID, API_HASH]);
    assert.equal(await app.run("window.__fieldGone"), false);
    assert.equal(partOf(app.hub, no, "p1").answer ?? null, null);
    assert.equal((await sentParts(app)).some(([, x]) => x === "p2"), false, "the secret was never sent");
    await app.run(`window.__bad = false; true`);
    await press(app, save(n2));
    await app.until(sent(n2), 20_000);
    assert.ok(savedAs(app.hub, no, "tg-refused"));

    step("only what it waits on goes: another question on the page is left for the member");
    const some = raise(app.hub, thread, "Telegram sign-in (two questions)", [
      { id: "why", kind: "text", question: "Which account owns the app?" },
      secretPart("tg-owner", { when: { answered: { part: "why" } } }),
    ]);
    await open(app, some, `!!${part(some, "why")}?.querySelector('textarea')`);
    assert.equal(await app.run(`!!${part(some, "p2")}`), false, "not drawn until its question has an answer");
    await typeIn(app, `${part(some, "why")}.querySelector('textarea')`, "The company's");
    await app.until(`!!${part(some, "p2")}`, 5_000);
    const n3 = part(some, "p2");
    await fillSecret(app, n3);
    await app.run(`window.__sent = []; true`);
    await press(app, save(n3));
    await app.until(sent(n3), 20_000);
    assert.deepEqual(await sentParts(app), [["ask.answer", "why"], ["ask.answer", "p2"]]);
    assert.equal(askRow(app.hub, some).state, "open");
    assert.equal(partOf(app.hub, some, "p1").answer ?? null, null);

    step("it waits on a message to someone: never sent by the secret's button, which says to send it first");
    const out = raise(app.hub, thread, "Telegram sign-in (a message first)", [
      { id: "tell", kind: "draft", recipient: "Dana Reyes", text: "We are moving sign-in to the app." },
      secretPart("tg-draft", { when: { equals: { part: "tell", value: "yes" } } }),
    ]);
    await open(app, out, `!!${part(out, "tell")}?.querySelector('.aop-o')`);
    await app.run(`[...${part(out, "tell")}.querySelectorAll('.aop-o')].find((o) => o.textContent.includes('Send')).querySelector('input').click(); true`);
    await app.until(`!!${part(out, "p2")}`, 5_000);
    const d2 = part(out, "p2");
    await fillSecret(app, d2);
    await app.run(`window.__sent = []; true`);
    await press(app, save(d2));
    await app.until(`${errOf(d2)} !== ''`, 10_000);
    assert.equal(await app.run(errOf(d2)), "Answer question 2 first.");
    assert.deepEqual(await sentParts(app), [], "nothing went");
    assert.deepEqual(await values(app, d2), [API_ID, API_HASH]);

    step("a name saved meanwhile: Replace is asked once the ask is answered already, and replaces it");
    const rep = raise(app.hub, thread, "Telegram sign-in (replace)", [secretPart("tg-replace")]);
    await open(app, rep);
    const r2 = part(rep, "p2");
    await fillSecret(app, r2);
    await watchField(app, r2);
    keep(app.hub, "tg-replace", "old-value");
    await press(app, save(r2));
    await app.until(`!!document.querySelector('.um-secret-rs')`, 20_000);
    assert.equal(askRow(app.hub, rep).state, "answered", "the choice is in");
    assert.deepEqual(await values(app, r2), [API_ID, API_HASH], "kept for Replace");
    await press(app, `document.querySelector('.um-secret-rs .u-btn.danger')`);
    await app.until(sent(r2), 20_000);
    assert.equal(partOf(app.hub, rep, "p2").answer.value.how_kept, "replaced");
  });
});

test("Journeys 2, 3 and 5: answered by the bar first, the secret stays, then or later; the other branch moves on", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    step("the secret half typed, the choice sent from the bar: the ask is answered, the page and the values stay");
    const id = raise(app.hub, thread, "Telegram sign-in (bar first)", [secretPart("tg-bar"), { id: "extra", kind: "text", question: "Anything else to know?", required: false }]);
    // From the list, so an answer would move on to the next ask.
    await fromList(app, id);
    const p2 = part(id, "p2");
    await fillSecret(app, p2);
    await watchField(app, p2);
    await app.run(`window.__sent = []; window.__slow = 700; true`);
    await press(app, barSend(id));
    await waitFor("answered", () => askRow(app.hub, id)?.state === "answered");
    await app.until(`${view(id)}?.dataset.state === 'answered'`, 20_000);
    assert.equal(await app.run("window.__fieldGone"), false, "the field was never taken off the page");
    assert.deepEqual(await values(app, p2), [API_ID, API_HASH]);
    assert.equal(await app.run(`${view(id)}.querySelectorAll('.akb').length`), 0, "no answer bar on an answered ask");
    assert.equal(await app.run(`${part(id, "extra")}.querySelector('.akv-na')?.textContent.trim() ?? ''`), "Not answered", "other optional questions read as they did");
    await press(app, save(p2));
    await waitFor("saved", () => savedAs(app.hub, id, "tg-bar"));
    // The last thing it asked for, from the list: on to the next, as any answer goes.
    await app.until(`!location.hash.includes(${J(id)})`, 10_000);

    step("pressed while the bar's answer is still on its way: it waits for it, and saves");
    const quick = raise(app.hub, thread, "Telegram sign-in (both at once)", [secretPart("tg-both")]);
    await open(app, quick);
    const q2 = part(quick, "p2");
    await fillSecret(app, q2);
    await app.run(`window.__sent = []; true`);
    await app.run(`${barSend(quick)}.click(); true`);
    await app.run(`${save(q2)}.click(); true`);
    await app.until(sent(q2), 20_000);
    assert.equal((await sentParts(app)).filter(([, x]) => x !== "p2").length, 1, "the choice was sent once");
    assert.ok(savedAs(app.hub, quick, "tg-both"));

    step("left, and opened again answered: the secret is still asked for");
    const later = raise(app.hub, thread, "Telegram sign-in (later)", [secretPart("tg-later")]);
    assert.ok(cmd(app.hub, "ask.answer", { ask: later, part: "p1", value: { kind: "chosen", options: ["app"] } }).ok !== false);
    assert.equal(askRow(app.hub, later).state, "answered");
    await open(app, later, `${view(later)}?.dataset.state === 'answered' && !!${field(part(later, "p2"), "api_id")}`);
    await fillSecret(app, part(later, "p2"));
    await press(app, save(part(later, "p2")));
    await app.until(sent(part(later, "p2")), 20_000);
    assert.ok(savedAs(app.hub, later, "tg-later"));

    step("the branch without it: the secret leaves the page, and answering moves on as before");
    const other = raise(app.hub, thread, "Telegram sign-in (other branch)", [secretPart("tg-never")]);
    await fromList(app, other);
    await pick(app, other, "Bring your own only");
    await app.until(`!${part(other, "p2")}`, 5_000);
    await sleep(700);
    await press(app, barSend(other));
    await waitFor("answered", () => askRow(app.hub, other)?.state === "answered");
    await app.until(`!location.hash.includes(${J(other)})`, 10_000);
    assert.equal(partOf(app.hub, other, "p2").answer ?? null, null);
  });
});

test("every other part with its own controls answers what it waits on first too", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    const btn = (id, label) => `[...${part(id, "p2")}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(label)})`;
    const kinds = [
      ["a pre-flight approval", { kind: "preflight_approval", category: "mutation", action: "Rotate the key", target: "The sign-in service", undo: "Put the old key back" }, "Approve", "yes"],
      ["computer use", { kind: "computer_use", what: "Open Telegram and make the key" }, "Not now", "no"],
      ["a sign-in", { kind: "connect", account: "Telegram" }, "Not now", "no"],
      ["an outward draft", { kind: "outward_draft", channel: "email", to: ["dana@example.com"], subject: "The new sign-in", body: "It ships on Friday." }, "Not now", "no"],
    ];
    for (const [what, spec, label, kind] of kinds) {
      step(what);
      const id = raise(app.hub, thread, `Own part: ${what}`, [{ id: "p2", required: false, when: WHEN, ...spec }]);
      await open(app, id);
      await app.until(`!!${btn(id, label)}`, 10_000);
      await app.run(`window.__sent = []; true`);
      await press(app, btn(id, label));
      const v = await waitFor(`${what} answered`, () => partOf(app.hub, id, "p2")?.answer?.value);
      assert.equal(v.kind, kind);
      assert.deepEqual(partOf(app.hub, id, "p1").answer.value, { kind: "chosen", options: ["app"] });
      assert.deepEqual(await sentParts(app), [["ask.answer", "p1"], ["ask.answer", "p2"]]);
    }

    step("a private value, answered in words");
    const id = raise(app.hub, thread, "Own part: a private value", [{ id: "p2", kind: "private", what: "Where the app is registered", required: false, when: WHEN }]);
    await open(app, id);
    const words = `[...${part(id, "p2")}.querySelectorAll('button')].find((b) => /in words/i.test(b.textContent))`;
    if (await app.run(`!!${words}`)) await press(app, words);
    await app.until(`!!${part(id, "p2")}.querySelector('form.nt :is(input, textarea)')`, 5_000);
    await typeIn(app, `${part(id, "p2")}.querySelector('form.nt :is(input, textarea)')`, "In the team's account");
    await press(app, `${part(id, "p2")}.querySelector('form.nt button[type=submit]')`);
    const v = await waitFor("the words", () => partOf(app.hub, id, "p2")?.answer?.value);
    assert.deepEqual([v.kind, v.text], ["text", "In the team's account"], "the words went whole, though the choice closed the ask first");
  });
});

test("Journey 6: the card in its thread keeps the secret once its choice is answered", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    const title = "Telegram sign-in (card)";
    const id = raise(app.hub, thread, title, [secretPart("tg-card")]);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } }); true`);
    const card = `document.querySelector(${J(`.th article.ask[aria-label="${title}"]`)})`;
    await app.until(`(() => { const c = ${card}; if (!c) return false; c.scrollIntoView({ block: 'center' }); return c.querySelectorAll('.aop-o').length > 0; })()`, 30_000);
    assert.equal(await app.run(`!!${card}.querySelector('.um-secret')`), false, "its question alone, until the choice is in");
    await app.run(`window.__slow = 500; true`);
    await press(app, `[...${card}.querySelectorAll('button')].find((b) => /Choose|Built into the app/.test(b.textContent))`);
    await waitFor("answered", () => askRow(app.hub, id)?.state === "answered");
    await app.until(`!!${field(card, "api_id")}`, 20_000);
    assert.match(await app.run(`${card}.closest('.mc')?.getAttribute('aria-label') ?? ''`), /Telegram sign-in/, "still named");
    await fillSecret(app, card);
    await press(app, save(card));
    await app.until(sent(card), 20_000);
    assert.ok(savedAs(app.hub, id, "tg-card"));

    step("again and again, whichever the page hears first: the list of open asks without it, or its own row");
    await app.run(`window.__slow = 0; true`);
    for (let i = 0; i < 6; i++) {
      const t = `Telegram sign-in (card, again ${i})`;
      const again = raise(app.hub, thread, t, [secretPart(`tg-card-again-${i}`)]);
      const c = `document.querySelector(${J(`.th article.ask[aria-label="${t}"]`)})`;
      await app.until(`(() => { const c = ${c}; c?.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.aop-o'); })()`, 20_000);
      await press(app, `[...${c}.querySelectorAll('button')].find((b) => /Choose|Built into the app/.test(b.textContent))`);
      await waitFor("answered", () => askRow(app.hub, again)?.state === "answered");
      await app.until(`!!${field(c, "api_id")}`, 15_000);
    }

    step("typed on the last card, then another ask comes under it: the values stay as the pal moves on");
    const held = raise(app.hub, thread, "Telegram sign-in (card, typed)", [secretPart("tg-card-typed", { when: undefined })]);
    const h1 = `document.querySelector('.th article.ask[aria-label="Telegram sign-in (card, typed)"]')`;
    await app.until(`(() => { ${h1}?.scrollIntoView({ block: 'center' }); return !!${field(h1, "api_id")}; })()`, 20_000);
    await fillSecret(app, h1);
    await watchField(app, h1);
    raise(app.hub, thread, "Telegram sign-in (card, under it)", [secretPart("tg-card-under")]);
    await app.until(`!!document.querySelector('.th article.ask[aria-label="Telegram sign-in (card, under it)"] .aop-o')`, 20_000);
    await sleep(400);
    assert.equal(await app.run("window.__fieldGone"), false);
    assert.deepEqual(await values(app, h1), [API_ID, API_HASH]);
    await press(app, `[...${h1}.querySelectorAll('button')].find((b) => /Choose/.test(b.textContent))`);
    await waitFor("answered", () => askRow(app.hub, held)?.state === "answered");
    await sleep(1_000);
    assert.equal(await app.run("window.__fieldGone"), false, "nor as its choice closes the ask");
    await press(app, save(h1));
    await app.until(sent(h1), 20_000);

    step("the other branch: the card leaves, as an answered one does");
    const t2 = "Telegram sign-in (card, other)";
    const o = raise(app.hub, thread, t2, [secretPart("tg-card-2")]);
    const c2 = `document.querySelector(${J(`.th article.ask[aria-label="${t2}"]`)})`;
    await app.until(`!!${c2}?.querySelector('.aop-o')`, 20_000);
    await app.run(`[...${c2}.querySelectorAll('.aop-o')].find((x) => x.textContent.includes('Bring your own only')).querySelector('input').click(); true`);
    await sleep(200);
    await press(app, `[...${c2}.querySelectorAll('button')].find((b) => /Choose/.test(b.textContent))`);
    await waitFor("answered", () => askRow(app.hub, o)?.state === "answered");
    await app.until(`!${c2}`, 20_000);
  });
});

// ---- Review 1's findings (waves/active #56572) ----

const btnIn = (root, label) => `[...(${root}?.querySelectorAll('button') ?? [])].find((b) => b.getClientRects().length && b.textContent.trim() === ${J(label)})`;
const EXTRA = { id: "extra", kind: "text", question: "Anything else to know?", required: false };

// The card as a hub told not to send drafts itself draws it (`-outward_email_cal_drafts`).
test("P1-1: an outward draft is edited only while an edit can be saved, and never goes without one", { timeout: 300_000 }, async (t) => {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(had || "{}"), PILL_HUB_FEATURES: "-outward_email_cal_drafts" });
  t.after(() => {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  });
  await withApp(t, async (app, thread) => {
    const draft = { id: "p2", kind: "outward_draft", channel: "email", to: ["dana@example.com"], subject: "The new sign-in", body: "It ships on Friday.", required: false, when: WHEN };
    const fields = (id) => app.run(`${part(id, "p2")}.querySelectorAll('input:not([type=hidden]), textarea').length`);
    const answerOf = (id) => partOf(app.hub, id, "p2")?.answer?.value?.kind;
    const send = (id) => `[...${part(id, "p2")}.querySelectorAll('.nip-acts button')].find((b) => /^Send/.test(b.textContent.trim()))`;

    step("what it waits on would close the ask: read as written, sent as written in one press");
    const closes = raise(app.hub, thread, "Tell Dana (closes)", [draft]);
    await open(app, closes);
    await app.until(`!!${send(closes)}`, 10_000);
    assert.equal(await fields(closes), 0, "no field an edit would be lost from");
    await press(app, send(closes));
    await waitFor("sent", () => answerOf(closes) === "yes");
    assert.equal(partOf(app.hub, closes, "p2").spec.body, "It ships on Friday.");

    step("answered already: still read as written, and Not now is taken");
    const late = raise(app.hub, thread, "Tell Dana (late)", [draft]);
    assert.ok(cmd(app.hub, "ask.answer", { ask: late, part: "p1", value: { kind: "chosen", options: ["app"] } }).ok !== false);
    await open(app, late, `${view(late)}?.dataset.state === 'answered' && !!${btnIn(part(late, "p2"), "Not now")}`);
    assert.equal(await fields(late), 0);
    assert.equal(await app.run(`!!${send(late)}`), true, "Send stays");
    await press(app, btnIn(part(late, "p2"), "Not now"));
    await waitFor("declined", () => answerOf(late) === "no");

    step("another required question keeps the ask open: edited, and sent as edited in one press");
    const stays = raise(app.hub, thread, "Tell Dana (stays open)", [draft, { id: "when", kind: "text", question: "Which day?" }]);
    await open(app, stays);
    const body = `[...${part(stays, "p2")}.querySelectorAll('textarea')].at(-1)`;
    await app.until(`!!${body}`, 10_000);
    await app.run(`(() => { const t = ${body}; t.focus(); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
    await app.send("Input.insertText", { text: " Ask me anything." });
    await press(app, send(stays));
    await waitFor("sent", () => answerOf(stays) === "yes");
    assert.equal(partOf(app.hub, stays, "p2").spec.body, "It ships on Friday. Ask me anything.", "as edited");
    assert.equal(askRow(app.hub, stays).state, "open");

    step("a required draft whose choice is not answered yet: Send and Discard, no Save edits the hub would refuse; then all three");
    const needs = { ...draft, required: true };
    const edit = async (id, more) => {
      const el = `[...${part(id, "p2")}.querySelectorAll('textarea')].at(-1)`;
      await app.until(`!!${el}`, 10_000);
      await app.run(`(() => { const x = ${el}; x.focus(); x.setSelectionRange(x.value.length, x.value.length); return true; })()`);
      await app.send("Input.insertText", { text: more });
      await app.until(`!!${btnIn(part(id, "p2"), "Discard")}`, 5_000);
    };
    const cond = raise(app.hub, thread, "Tell Dana (required)", [needs]);
    await open(app, cond);
    await edit(cond, " Drop this.");
    assert.equal(await app.run(`!!${btnIn(part(cond, "p2"), "Save edits")}`), false);
    assert.equal(await app.run(`${send(cond)}.disabled`), false);
    await press(app, btnIn(part(cond, "p2"), "Discard"));
    await app.until(`!${btnIn(part(cond, "p2"), "Discard")} && [...${part(cond, "p2")}.querySelectorAll('textarea')].at(-1).value === "It ships on Friday."`, 5_000);
    await edit(cond, " Keep this.");
    await press(app, barSend(cond));
    await waitFor("the choice", () => partOf(app.hub, cond, "p1")?.answer);
    await app.until(`!!${btnIn(part(cond, "p2"), "Save edits")}`, 20_000);
    await press(app, btnIn(part(cond, "p2"), "Save edits"));
    await waitFor("the edit saved", () => partOf(app.hub, cond, "p2").spec.body === "It ships on Friday. Keep this.");
    assert.equal(answerOf(cond), undefined, "saved, not sent");
    const condSend = raise(app.hub, thread, "Tell Dana (required, sent)", [needs]);
    await open(app, condSend);
    await edit(condSend, " Sent so.");
    await press(app, send(condSend));
    await waitFor("sent", () => answerOf(condSend) === "yes");
    assert.equal(partOf(app.hub, condSend, "p2").spec.body, "It ships on Friday. Sent so.");

    step("edited, then the rest answered: Send holds, and Discard lets it go as written");
    const under = raise(app.hub, thread, "Tell Dana (closed under it)", [{ ...draft, when: undefined }]);
    await open(app, under);
    const b2 = `[...${part(under, "p2")}.querySelectorAll('textarea')].at(-1)`;
    await app.until(`!!${b2}`, 10_000);
    await app.run(`(() => { const t = ${b2}; t.focus(); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
    await app.send("Input.insertText", { text: " More soon." });
    await press(app, barSend(under));
    await app.until(`${view(under)}?.dataset.state === 'answered' && (${part(under, "p2")}?.textContent ?? '').includes("can't be saved now")`, 20_000);
    assert.equal(await app.run(`${send(under)}.disabled`), true, "Send says so");
    await press(app, send(under));
    await sleep(600);
    assert.equal(answerOf(under), undefined, "never sent without the edit");
    await press(app, btnIn(part(under, "p2"), "Discard"));
    await app.until(`!${part(under, "p2")}.textContent.includes("can't be saved now")`, 5_000);
    await press(app, send(under));
    await waitFor("sent as written", () => answerOf(under) === "yes");
  });
});

// The card a hub that sends drafts itself draws (NI-W5, `feat:outward_email_cal_drafts`): the same rules as the card
// above, with its own words: one press saves the edit and sends, and Reset edits drops it.
test("NI-W5 with P1-1: the redesigned draft card is edited only while an edit can be saved, and never goes without one", { timeout: 300_000 }, async (t) => {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(had || "{}"), PILL_HUB_FEATURES: "outward_email_cal_drafts" });
  try {
    await withApp(t, async (app, thread) => {
      const draft = { id: "p2", kind: "outward_draft", channel: "email", to: ["dana@example.com"], subject: "The new sign-in", body: "It ships on Friday.", required: false, when: WHEN };
      const card = (id) => `${part(id, "p2")}?.querySelector('.od-card')`;
      const fields = (id) => app.run(`${card(id)}.querySelectorAll('input:not([type=hidden]), textarea').length`);
      const answer = (id) => partOf(app.hub, id, "p2")?.answer?.value;
      const send = (id) => `[...(${card(id)}?.querySelectorAll('.nip-acts button') ?? [])].find((b) => /^Send/.test(b.textContent.trim()))`;
      const body = (id) => `${card(id)}?.querySelector('textarea.od-body')`;
      const edit = async (id, more) => {
        await app.until(`!!${body(id)}`, 10_000);
        await app.run(`(() => { const t = ${body(id)}; t.focus(); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
        await app.send("Input.insertText", { text: more });
        await app.until(`!!${btnIn(card(id), "Reset edits")}`, 5_000);
      };
      const spec = (id) => partOf(app.hub, id, "p2").spec;

      step("what it waits on would close the ask: read as written, sent as written in one press");
      const closes = raise(app.hub, thread, "Tell Dana (new card, closes)", [draft]);
      await open(app, closes);
      await app.until(`!!${send(closes)}`, 10_000);
      assert.equal(await fields(closes), 0, "no field an edit would be lost from");
      await press(app, send(closes));
      await waitFor("sent", () => answer(closes)?.kind === "yes");
      assert.deepEqual(partOf(app.hub, closes, "p1").answer.value, { kind: "chosen", options: ["app"] }, "what it waits on went first");
      assert.equal(spec(closes).body, "It ships on Friday.");

      step("answered already: still read as written, and Not now is taken");
      const late = raise(app.hub, thread, "Tell Dana (new card, late)", [draft]);
      assert.ok(cmd(app.hub, "ask.answer", { ask: late, part: "p1", value: { kind: "chosen", options: ["app"] } }).ok !== false);
      await open(app, late, `${view(late)}?.dataset.state === 'answered' && !!${btnIn(card(late), "Not now")}`);
      assert.equal(await fields(late), 0);
      assert.equal(await app.run(`!!${send(late)}`), true, "Send stays");
      await press(app, btnIn(card(late), "Not now"));
      await waitFor("declined", () => answer(late)?.kind === "no");

      step("answered already, answered in words: the card's own way to it still opens the field, and it is taken");
      const words = raise(app.hub, thread, "Tell Dana (new card, words)", [draft]);
      assert.ok(cmd(app.hub, "ask.answer", { ask: words, part: "p1", value: { kind: "chosen", options: ["app"] } }).ok !== false);
      await open(app, words, `${view(words)}?.dataset.state === 'answered' && !!${btnIn(card(words), "Answer in words")}`);
      await press(app, btnIn(card(words), "Answer in words"));
      const typed = `${part(words, "p2")}?.querySelector('.od-words form :is(input, textarea)')`;
      await app.until(`!!${typed}`, 10_000);
      await typeIn(app, typed, "Tell them on Monday instead");
      await app.run(`${typed}.form.requestSubmit(); true`);
      await waitFor("answered in words", () => answer(words)?.kind === "text");
      assert.equal(answer(words).text, "Tell them on Monday instead");

      step("another required question keeps the ask open: edited, reset, edited again, and sent as edited in one press");
      const stays = raise(app.hub, thread, "Tell Dana (new card, stays open)", [draft, { id: "when", kind: "text", question: "Which day?" }]);
      await open(app, stays);
      await edit(stays, " Drop this.");
      await press(app, btnIn(card(stays), "Reset edits"));
      await app.until(`${body(stays)}.value === "It ships on Friday."`, 5_000);
      await edit(stays, " Ask me anything.");
      await press(app, send(stays));
      await waitFor("sent", () => answer(stays)?.kind === "yes");
      assert.equal(spec(stays).body, "It ships on Friday. Ask me anything.", "as edited");
      assert.equal(askRow(app.hub, stays).state, "open");

      step("edited, then the rest answered: Send holds, and Reset edits lets it go as written");
      const under = raise(app.hub, thread, "Tell Dana (new card, closed under it)", [{ ...draft, when: undefined }]);
      await open(app, under);
      await edit(under, " More soon.");
      await press(app, barSend(under));
      await app.until(`${view(under)}?.dataset.state === 'answered' && (${card(under)}?.textContent ?? '').includes("can't be saved now")`, 20_000);
      assert.equal(await app.run(`${send(under)}.disabled`), true, "Send says so");
      await press(app, send(under));
      await sleep(600);
      assert.equal(answer(under), undefined, "never sent without the edit");
      await press(app, btnIn(card(under), "Reset edits"));
      await app.until(`!${card(under)}.textContent.includes("can't be saved now")`, 5_000);
      await press(app, send(under));
      await waitFor("sent as written", () => answer(under)?.kind === "yes");
      assert.equal(spec(under).body, "It ships on Friday.");
    });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
});

test("P1-1: a locked vault on an answered ask offers no Unlock or Approve; unlocked, one press approves", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    const lease = { id: "p2", kind: "secret_lease", vault_integration: "bitwarden", item_name: "Telegram app key", target_host: "api.telegram.org", ttl_secs: 600, why: "Sign members in", required: false, when: WHEN };
    const labels = (id) => app.run(`[...${part(id, "p2")}.querySelectorAll('.nip-acts button')].filter((b) => b.getClientRects().length).map((b) => b.textContent.trim())`);

    step("open and locked: the credential's field stands where Approve will be; unlocked, Approve answers the choice, then lends it");
    // A vault the record alone keeps: Bitwarden's opens with its master password on its own machine (NI-W4), none here.
    const one = raise(app.hub, thread, "Lend the key (one press)", [{ ...lease, vault_integration: "keeper" }]);
    await open(app, one);
    await app.until(`!!${part(one, "p2")}.querySelector('.nip-cred-in')?.getClientRects().length`, 15_000);
    assert.deepEqual(await labels(one), ["Deny"], "no Approve before the vault is unlocked");
    const un = cmd(app.hub, "integration.secret_lease_unlock", { ask: one, part: "p2" });
    assert.ok(un.ok !== false, J(un).slice(0, 400));
    const approve = `[...${part(one, "p2")}.querySelectorAll('.nip-acts button')].find((b) => /^Approve/.test(b.textContent.trim()) && !b.disabled)`;
    await app.until(`!!${approve}`, 15_000);
    await press(app, approve);
    await waitFor("lent", () => partOf(app.hub, one, "p2")?.answer?.value?.kind === "yes");
    assert.deepEqual(partOf(app.hub, one, "p1").answer.value, { kind: "chosen", options: ["app"] });

    step("answered with the vault locked: what the hub would refuse is not offered; Deny is taken");
    cmd(app.hub, "integration.secret_lease_lock", { ask: one, part: "p2" });
    const late = raise(app.hub, thread, "Lend the key (late)", [lease]);
    assert.ok(cmd(app.hub, "ask.answer", { ask: late, part: "p1", value: { kind: "chosen", options: ["app"] } }).ok !== false);
    await open(app, late, `${view(late)}?.dataset.state === 'answered' && !!${btnIn(part(late, "p2"), "Deny")}`);
    assert.deepEqual(await labels(late), ["Deny"]);
    assert.match(await app.run(`${part(late, "p2")}.textContent`), /The vault can't be unlocked once an ask is answered\./);
    assert.equal(await app.run(`!!${btnIn(part(late, "p2"), "Answer in words")}`), true);
    await press(app, btnIn(part(late, "p2"), "Deny"));
    await waitFor("denied", () => partOf(app.hub, late, "p2")?.answer?.value?.kind === "no");

    step("another, answered in words: the field opens on the answered ask, and what is typed is the answer");
    const words = raise(app.hub, thread, "Lend the key (in words)", [lease]);
    assert.ok(cmd(app.hub, "ask.answer", { ask: words, part: "p1", value: { kind: "chosen", options: ["app"] } }).ok !== false);
    await open(app, words, `${view(words)}?.dataset.state === 'answered' && !!${btnIn(part(words, "p2"), "Answer in words")}`);
    await press(app, btnIn(part(words, "p2"), "Answer in words"));
    const typed = `${part(words, "p2")}?.querySelector('.akv-ctl form :is(input, textarea)')`;
    await app.until(`!!${typed}`, 10_000);
    await typeIn(app, typed, "Use the shared key instead");
    await app.run(`${typed}.form.requestSubmit(); true`);
    await waitFor("answered in words", () => partOf(app.hub, words, "p2")?.answer?.value?.kind === "text");
    assert.equal(partOf(app.hub, words, "p2").answer.value.text, "Use the shared key instead");
  });
});

test("the saved names heard late: a secret half typed stays on New value, one untouched opens on From vault", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    step("one of its kind saved, so the next ask for one has it to offer");
    const first = raise(app.hub, thread, "Telegram sign-in (saved before)", [secretPart("tg-before")]);
    await open(app, first);
    await fillSecret(app, part(first, "p2"));
    await press(app, save(part(first, "p2")));
    await waitSaved(app, first, "tg-before", part(first, "p2"));

    // The hub's word on what a part may pick, held back until `__letNames()`.
    await app.run(`(() => { const t = __pill.the(); const r = t.read; const held = []; window.__names = held; t.read = (n, a) => (n === 'secrets.list' && a?.part && window.__holdNames ? new Promise((d) => held.push(d)).then(() => r(n, a)) : r(n, a)); window.__letNames = () => { window.__holdNames = false; for (const d of held.splice(0)) d(); return true; }; return true; })()`);
    const mode = (id) => app.run(`${part(id, "p2")}.querySelector('.um-secret').dataset.mode`);
    const offers = (id) => `!!${part(id, "p2")}?.querySelector('.um-secret-seg')`;
    /** Opened with its names still on their way. */
    const early = async (title, name) => {
      const id = raise(app.hub, thread, title, [secretPart(name)]);
      await app.run(`window.__holdNames = true; true`);
      await open(app, id, `!!${field(part(id, "p2"), "api_id")} && window.__names.length > 0`);
      assert.equal(await app.run(offers(id)), false, "nothing to pick yet");
      assert.equal(await mode(id), "paste");
      return id;
    };
    /** The names in, and the page given the time to act on them. */
    const heard = async (id) => {
      await app.run(`window.__letNames()`);
      await app.until(offers(id), 20_000);
      await sleep(300);
    };

    step("untouched: it opens on From vault as they come in");
    const none = await early("Telegram sign-in (names late, untouched)", "tg-late-none");
    await heard(none);
    assert.equal(await mode(none), "saved");

    step("one field of two typed: it stays, what is typed on the screen, and the rest is typed and saved");
    const half = await early("Telegram sign-in (names late, half typed)", "tg-late-half");
    const h2 = part(half, "p2");
    await typeIn(app, field(h2, "api_id"), API_ID);
    await watchField(app, h2);
    await heard(half);
    assert.equal(await mode(half), "paste", "never switched under the member's hand");
    assert.equal(await app.run(`${field(h2, "api_id")}.getClientRects().length > 0`), true, "still on the screen");
    assert.deepEqual(await values(app, h2), [API_ID, ""]);
    await typeIn(app, field(h2, "api_hash"), API_HASH);
    assert.equal(await app.run("window.__fieldGone"), false);
    await press(app, save(h2));
    await waitSaved(app, half, "tg-late-half", h2);
  });
});

test("P1-2, P1-3 and P2-1: nothing typed elsewhere on the ask is lost to one press", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    step("words typed in an optional question go with what the secret waits on");
    const id = raise(app.hub, thread, "Telegram sign-in (and a note)", [secretPart("tg-note"), EXTRA]);
    await open(app, id);
    await typeIn(app, `${part(id, "extra")}.querySelector('textarea')`, "Use the team's phone number");
    await fillSecret(app, part(id, "p2"));
    await app.run(`window.__sent = []; true`);
    await press(app, save(part(id, "p2")));
    await app.until(sent(part(id, "p2")), 20_000);
    assert.deepEqual(await sentParts(app), [["ask.answer", "extra"], ["ask.answer", "p1"], ["ask.answer", "p2"]], "before the answer that closes the ask");
    assert.equal(partOf(app.hub, id, "extra").answer.value.text, "Use the team's phone number");
    assert.ok(savedAs(app.hub, id, "tg-note"));

    step("left untouched, an optional question is not answered for the member");
    const no = raise(app.hub, thread, "Telegram sign-in (no note)", [secretPart("tg-no-note"), { ...EXTRA, kind: "choice", options: [{ id: "a", label: "Yes", consequence: "Said." }, { id: "b", label: "No", consequence: "Not said." }], recommended: "a" }]);
    await open(app, no);
    await fillSecret(app, part(no, "p2"));
    await press(app, save(part(no, "p2")));
    await app.until(sent(part(no, "p2")), 20_000);
    assert.equal(partOf(app.hub, no, "extra").answer ?? null, null);

    step("words typed under a question left as recommended: that question goes too, before the words it brings in");
    const YES_NO = [{ id: "a", label: "Yes", consequence: "Said." }, { id: "b", label: "No", consequence: "Not said." }];
    const under = raise(app.hub, thread, "Telegram sign-in (words under a recommended pick)", [
      secretPart("tg-under"),
      { id: "p3", kind: "choice", question: "Tell the team?", options: YES_NO, recommended: "a", required: false },
      { id: "p4", kind: "text", question: "What should they hear?", required: false, when: { selected: { part: "p3", option: "a" } } },
    ]);
    await open(app, under, `!!${part(under, "p2")} && !!${part(under, "p4")}?.querySelector('textarea')`);
    await typeIn(app, `${part(under, "p4")}.querySelector('textarea')`, "It moves on Friday");
    await fillSecret(app, part(under, "p2"));
    await app.run(`window.__sent = []; true`);
    await press(app, save(part(under, "p2")));
    await app.until(sent(part(under, "p2")), 20_000);
    assert.deepEqual(await sentParts(app), [["ask.answer", "p3"], ["ask.answer", "p1"], ["ask.answer", "p4"], ["ask.answer", "p2"]]);
    assert.deepEqual(partOf(app.hub, under, "p3").answer.value, { kind: "chosen", options: ["a"] });
    assert.equal(partOf(app.hub, under, "p4").answer.value.text, "It moves on Friday");
    assert.ok(savedAs(app.hub, under, "tg-under"));

    step("an optional question begun and not finished: nothing goes, and it is named");
    const begun = raise(app.hub, thread, "Telegram sign-in (a question begun)", [secretPart("tg-begun"), { ...EXTRA, kind: "choice", options: YES_NO }]);
    await open(app, begun);
    // Answer in words picked, with no words yet.
    const inWords = `[...${part(begun, "extra")}.querySelectorAll('.aop-o')].find((o) => /Answer in words/.test(o.textContent)).querySelector('input')`;
    await app.run(`${inWords}.click(); true`);
    await fillSecret(app, part(begun, "p2"));
    await app.run(`window.__sent = []; true`);
    await press(app, save(part(begun, "p2")));
    await app.until(`${errOf(part(begun, "p2"))} !== ''`, 10_000);
    assert.equal(await app.run(errOf(part(begun, "p2"))), "Answer question 3 first.");
    assert.deepEqual(await sentParts(app), [], "neither the choice nor the secret");
    assert.equal(askRow(app.hub, begun).state, "open");
    assert.deepEqual(await values(app, part(begun, "p2")), [API_ID, API_HASH]);
    assert.equal(await app.run(`${inWords}.checked`), true, "as they left it");

    step("two secrets behind one choice, both typed: the first saved, the second still holds its values");
    const two = raise(app.hub, thread, "Telegram sign-in (two secrets)", [secretPart("tg-first"), secretPart("tg-second", { id: "p3" })]);
    await open(app, two, `!!${part(two, "p2")} && !!${part(two, "p3")}`);
    await fillSecret(app, part(two, "p2"));
    await fillSecret(app, part(two, "p3"));
    await watchField(app, part(two, "p3"));
    await app.run(`window.__slow = 700; true`);
    await press(app, save(part(two, "p2")));
    await app.until(sent(part(two, "p2")), 20_000);
    await sleep(1_200);
    assert.equal(await app.run("window.__fieldGone"), false);
    assert.deepEqual(await values(app, part(two, "p3")), [API_ID, API_HASH]);
    await press(app, save(part(two, "p3")));
    await app.until(sent(part(two, "p3")), 20_000);
    assert.equal(partOf(app.hub, two, "p3").answer.value.kept, "tg-second");

    step("the same on an ask answered before it was opened, and where the first one's save is what closes the ask");
    const late = raise(app.hub, thread, "Telegram sign-in (two, late)", [secretPart("tg-l1"), secretPart("tg-l2", { id: "p3" })]);
    assert.ok(cmd(app.hub, "ask.answer", { ask: late, part: "p1", value: { kind: "chosen", options: ["app"] } }).ok !== false);
    const req = raise(app.hub, thread, "Telegram sign-in (two, one required)", [secretPart("tg-r1", { required: true, when: undefined }), secretPart("tg-r2", { id: "p3", when: undefined })]);
    assert.ok(cmd(app.hub, "ask.answer", { ask: req, part: "p1", value: { kind: "chosen", options: ["app"] } }).ok !== false);
    for (const a of [late, req]) {
      await open(app, a, `!!${field(part(a, "p2"), "api_id")} && !!${field(part(a, "p3"), "api_id")}`);
      await fillSecret(app, part(a, "p2"));
      await fillSecret(app, part(a, "p3"));
      await watchField(app, part(a, "p3"));
      await press(app, save(part(a, "p2")));
      await app.until(sent(part(a, "p2")), 20_000);
      await sleep(1_200);
      assert.equal(await app.run("window.__fieldGone"), false, a === late ? "late" : "closed by the save");
      assert.deepEqual(await values(app, part(a, "p3")), [API_ID, API_HASH]);
      await press(app, save(part(a, "p3")));
      await app.until(sent(part(a, "p3")), 20_000);
    }

    step("a chain of two, a comment on the second: it goes with it though the first closed the ask");
    const chain = raise(app.hub, thread, "Telegram sign-in (chain)", [
      { id: "p1b", kind: "choice", question: "Who holds the app?", options: [{ id: "us", label: "The company", consequence: "One owner." }, { id: "me", label: "A member", consequence: "Moves with them." }], recommended: "us", required: false, when: WHEN },
      secretPart("tg-chain", { when: { selected: { part: "p1b", option: "us" } } }),
    ]);
    await open(app, chain);
    // Where a comment is folded to "Add comment", that is pressed first: a hidden field takes no words.
    await app.run(`(${part(chain, "p1b")}.querySelector('.abn-cm')?.click(), true)`);
    await typeIn(app, `${part(chain, "p1b")}.querySelector('.akf textarea')`, "Owned by the ops account");
    await fillSecret(app, part(chain, "p2"));
    await app.run(`window.__sent = []; true`);
    await press(app, save(part(chain, "p2")));
    await app.until(sent(part(chain, "p2")), 20_000);
    assert.deepEqual(await sentParts(app), [["ask.answer", "p1"], ["ask.answer", "p1b"], ["ask.answer", "p2"]]);
    assert.equal(partOf(app.hub, chain, "p1b").answer.note, "Owned by the ops account");
  });
});

test("a required secret asked already: what is typed beside it goes first, or nothing goes and it is named", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    const YES_NO = [{ id: "a", label: "Yes", consequence: "Said." }, { id: "b", label: "No", consequence: "Not said." }];
    const required = (name) => secretPart(name, { required: true, when: undefined });
    /** Raised, its choice answered before it is opened: the secret alone is left to close it. */
    const asking = async (title, more, ready) => {
      const id = raise(app.hub, thread, title, more);
      assert.ok(cmd(app.hub, "ask.answer", { ask: id, part: "p1", value: { kind: "chosen", options: ["app"] } }).ok !== false);
      await open(app, id, `!!${field(part(id, "p2"), "api_id")}${ready ? ` && !!${ready(id)}` : ""}`);
      return id;
    };
    const extraField = (id) => `${part(id, "extra")}?.querySelector('textarea')`;

    step("words typed in an optional question go before the secret that closes the ask");
    const id = await asking("Telegram sign-in (asked already)", [required("tg-asked"), EXTRA], extraField);
    await typeIn(app, extraField(id), "Use the team's phone number");
    await fillSecret(app, part(id, "p2"));
    await watchField(app, part(id, "p2"));
    await app.run(`window.__sent = []; window.__slow = 700; true`);
    const before = await pageSays(app, id, extraField(id));
    await press(app, save(part(id, "p2")));
    await app.until(sent(part(id, "p2")), 20_000);
    await app.run(`window.__slow = 0; true`);
    await sentAre(app, id, [["ask.answer", "extra"], ["ask.answer", "p2"]], before);
    assert.equal(partOf(app.hub, id, "extra").answer.value.text, "Use the team's phone number");
    assert.ok(savedAs(app.hub, id, "tg-asked"));
    assert.equal(askRow(app.hub, id).state, "answered");

    step("left empty, the secret goes alone");
    const alone = await asking("Telegram sign-in (asked already, no note)", [required("tg-alone"), EXTRA], extraField);
    await fillSecret(app, part(alone, "p2"));
    await app.run(`window.__sent = []; true`);
    await press(app, save(part(alone, "p2")));
    await app.until(sent(part(alone, "p2")), 20_000);
    assert.deepEqual(await sentParts(app), [["ask.answer", "p2"]]);
    assert.equal(partOf(app.hub, alone, "extra").answer ?? null, null);

    step("with another required question still open, the ask stays open and so do the words");
    const more = await asking("Telegram sign-in (another required)", [required("tg-more"), EXTRA, { id: "p5", kind: "text", question: "Who looks after it?" }], extraField);
    await typeIn(app, extraField(more), "Not sent yet");
    await fillSecret(app, part(more, "p2"));
    await app.run(`window.__sent = []; true`);
    await press(app, save(part(more, "p2")));
    await app.until(sent(part(more, "p2")), 20_000);
    assert.deepEqual(await sentParts(app), [["ask.answer", "p2"]]);
    assert.equal(askRow(app.hub, more).state, "open");
    assert.equal(await app.run(`${extraField(more)}.value`), "Not sent yet");

    step("words kept by an \"any\" with a \"not\" in it, its other branch only recommended: nothing goes, and they are named");
    const pickNo = (a) => `[...${part(a, "p0")}.querySelectorAll('.aop-o')].find((o) => o.textContent.includes('No')).querySelector('input')`;
    const words = (a) => `${part(a, "p4")}?.querySelector('textarea')`;
    const nested = await asking(
      "Telegram sign-in (any and not)",
      [
        required("tg-nested"),
        { id: "p0", kind: "choice", question: "Tell the team?", options: YES_NO, required: false },
        { id: "p3", kind: "choice", question: "Tell the owner?", options: YES_NO, recommended: "a", required: false },
        { id: "p4", kind: "text", question: "What should they hear?", required: false, when: { any: [{ not: { selected: { part: "p0", option: "b" } } }, { selected: { part: "p3", option: "a" } }] } },
      ],
      words,
    );
    await app.run(`${pickNo(nested)}.click(); true`);
    await typeIn(app, words(nested), "It moves on Friday");
    await fillSecret(app, part(nested, "p2"));
    await app.run(`window.__sent = []; true`);
    await press(app, save(part(nested, "p2")));
    await app.until(`${errOf(part(nested, "p2"))} !== ''`, 10_000);
    assert.equal(await app.run(errOf(part(nested, "p2"))), "Answer question 5 first.");
    assert.deepEqual(await sentParts(app), [], "stopped before anything went");
    assert.equal(await app.run(`${words(nested)}.value`), "It moves on Friday");
    assert.equal(await app.run(`!!${part(nested, "p4")}.querySelector('.akq-er')`), false, "nothing is missing in it: no fault on it");
    assert.deepEqual(await values(app, part(nested, "p2")), [API_ID, API_HASH]);

    step("the way on: the page's own Send takes all three, then the secret goes");
    await press(app, barSend(nested));
    await waitFor("the words answered", () => partOf(app.hub, nested, "p4")?.answer);
    assert.equal(partOf(app.hub, nested, "p4").answer.value.text, "It moves on Friday");
    assert.deepEqual(partOf(app.hub, nested, "p0").answer.value.options, ["b"]);
    await app.until(`!!${save(part(nested, "p2"))} && !${save(part(nested, "p2"))}.disabled`, 20_000);
    assert.deepEqual(await values(app, part(nested, "p2")), [API_ID, API_HASH], "still typed in");
    await press(app, save(part(nested, "p2")));
    await app.until(sent(part(nested, "p2")), 20_000);
    assert.ok(savedAs(app.hub, nested, "tg-nested"));
    assert.equal(partOf(app.hub, nested, "p4").answer.value.text, "It moves on Friday", "kept");
  });
});

test("the choice answered elsewhere, this page not told yet: the words typed beside a required secret still go first", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    const extraField = (id) => `${part(id, "extra")}?.querySelector('textarea')`;
    const behind = async (title, more) => {
      await app.run(`window.__behind = true; true`);
      const id = choiceIn(app, thread, title, more);
      await open(app, id, `!!${field(part(id, "p2"), "api_id")} && !!${extraField(id)}`);
      await typeIn(app, extraField(id), "Use the team's phone number");
      await fillSecret(app, part(id, "p2"));
      await app.run(`window.__sent = []; true`);
      const before = await pageSays(app, id, extraField(id));
      assert.deepEqual(before.copy?.answered, [], "the page has not heard of the choice");
      return { id, before };
    };

    step("the secret closes the ask on the hub, which the page does not know: the words first");
    const { id, before } = await behind("Telegram sign-in (page behind)", [needed("tg-behind"), EXTRA]);
    await press(app, save(part(id, "p2")));
    await waitSaved(app, id, "tg-behind", part(id, "p2"));
    await sentAre(app, id, [["ask.answer", "extra"], ["ask.answer", "p2"]], before);
    assert.equal(partOf(app.hub, id, "extra").answer.value.text, "Use the team's phone number");
    assert.equal(askRow(app.hub, id).state, "answered");

    step("the record can't be read: the secret still goes, as the page has it");
    const { id: blind, before: then } = await behind("Telegram sign-in (page behind, no record)", [needed("tg-blind"), EXTRA, { id: "p5", kind: "text", question: "Who looks after it?" }]);
    await app.run(`(() => { const t = __pill.the(); const r = t.read; window.__read = r; t.read = (n, a) => (n === 'record.rows' ? Promise.reject(new Error('offline')) : r(n, a)); return true; })()`);
    await press(app, save(part(blind, "p2")));
    await waitSaved(app, blind, "tg-blind", part(blind, "p2"));
    await app.run(`__pill.the().read = window.__read; true`);
    await sentAre(app, blind, [["ask.answer", "p2"]], then);
    assert.equal(await app.run(`${extraField(blind)}?.value`), "Use the team's phone number", "the ask is open still, and so are the words");

    step("the record is slow, and the page hears of the choice while it waits: the words first");
    const { id: slow, before: was } = await behind("Telegram sign-in (page behind, slow record)", [needed("tg-slow"), EXTRA]);
    await app.run(hang(slow));
    await press(app, save(part(slow, "p2")));
    await app.until("window.__hung", 10_000);
    assert.deepEqual(await sentParts(app), [], "nothing goes while it waits");
    await app.run("window.__hear()");
    await waitSaved(app, slow, "tg-slow", part(slow, "p2"));
    await sentAre(app, slow, [["ask.answer", "extra"], ["ask.answer", "p2"]], was);
    assert.equal(partOf(app.hub, slow, "extra").answer.value.text, "Use the team's phone number");
  });
});

test("the other question taken out by its asker, this page not told yet: the words typed beside a required secret still go first", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    const extraField = (id) => `${part(id, "extra")}?.querySelector('textarea')`;
    const out = raise(app.hub, thread, "Telegram sign-in (question taken out)", [needed("tg-out"), EXTRA]);
    await open(app, out, `!!${field(part(out, "p2"), "api_id")} && !!${extraField(out)}`);
    await typeIn(app, extraField(out), "Use the team's phone number");
    await fillSecret(app, part(out, "p2"));
    await app.run(`window.__sent = []; window.__held = __pill.the().row('ask', ${J(out)}); true`);
    const updated = cmd(app.hub, "ask.update", { ask: out, remove_parts: ["p1"], reason: "Decided already." });
    assert.ok(updated.ok !== false, J(updated));
    const kept = await pageSays(app, out, extraField(out));
    await press(app, save(part(out, "p2")));
    await waitSaved(app, out, "tg-out", part(out, "p2"));
    await app.run("window.__hear()");
    await sentAre(app, out, [["ask.answer", "extra"], ["ask.answer", "p2"]], kept);
    assert.equal(partOf(app.hub, out, "extra").answer.value.text, "Use the team's phone number");
  });
});

test("the ask changed, closed or cut by its asker while a press beside typed words waits on the record: nothing typed is sent or lost unsaid", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    const WORDS = "Use the team's phone number";
    const P5 = { id: "p5", kind: "text", question: "Who looks after it?" };
    const extraField = (id) => `${part(id, "extra")}?.querySelector('textarea')`;
    const does = (name, args) => {
      const out = cmd(app.hub, name, args);
      assert.ok(out.ok !== false, J(out));
    };
    /**
     * Words and the secret typed on an ask whose choice is open; then, on the hub, the choice answered elsewhere and
     * `change` made, neither of which the page hears of until `__hear()`.
     */
    const typedThen = async (title, more, change) => {
      const id = raise(app.hub, thread, title, more);
      await open(app, id, `!!${field(part(id, "p2"), "api_id")} && !!${extraField(id)}`);
      await typeIn(app, extraField(id), WORDS);
      await fillSecret(app, part(id, "p2"));
      await app.run(`window.__sent = []; window.__held = __pill.the().row('ask', ${J(id)}); true`);
      does("ask.answer", { ask: id, part: "p1", value: { kind: "chosen", options: ["app"] } });
      change(id);
      const before = await pageSays(app, id, extraField(id));
      assert.deepEqual(before.copy, { ...before.copy, state: "open", answered: [] }, "the page has not heard");
      return { id, before };
    };
    /** Save secret pressed, the record slow, and the news in while it waits. */
    const heardMeanwhile = async (id) => {
      await app.run(hang(id));
      await press(app, save(part(id, "p2")));
      await app.until("window.__hung", 10_000);
      assert.deepEqual(await sentParts(app), [], "nothing goes while it waits");
      await app.run("window.__hear()");
    };
    const changesShown = (id) => `!${view(id)}?.querySelector('.akv-up') && !!${view(id)}?.querySelector('details.akl-ch[open]')`;
    /** Refused with `words`, the changes shown, all that was typed still there; pressed again, the words go, then the secret. */
    const refusedThenTaken = async (id, name, words, before) => {
      const p2 = part(id, "p2");
      await app.until(`${errOf(p2)} !== ''`, 10_000);
      assert.equal(await app.run(errOf(p2)), words);
      await app.until(changesShown(id), 5_000);
      await sentAre(app, id, [], before);
      assert.equal(await app.run(`${extraField(id)}?.value`), WORDS);
      assert.deepEqual(await values(app, p2), [API_ID, API_HASH]);
      // The changes just shown may have moved what was under the pointer: a press counts again a moment later.
      await sleep(700);
      await press(app, save(p2));
      await waitSaved(app, id, name, p2);
      await sentAre(app, id, [["ask.answer", "extra"], ["ask.answer", "p2"]], before);
      assert.equal(partOf(app.hub, id, "extra").answer.value.text, WORDS);
    };

    step("another question rewritten: the ask is said updated, never this part");
    const other = await typedThen("Telegram sign-in (another rewritten)", [needed("tg-w-other"), EXTRA], (id) =>
      does("ask.update", { ask: id, replace_parts: [{ ...EXTRA, question: "Anything the team should know?" }], reason: "Asked more plainly." }));
    await heardMeanwhile(other.id);
    await refusedThenTaken(other.id, "tg-w-other", "The assistant updated this ask, so your answer was not sent. Check it, then answer again.", other.before);

    step("this very part rewritten: said of it");
    const own = await typedThen("Telegram sign-in (this one rewritten)", [needed("tg-w-own"), EXTRA], (id) =>
      does("ask.update", { ask: id, replace_parts: [{ ...needed("tg-w-own"), what: "The ID and hash of the team's own Telegram app" }], reason: "It is the team's app." }));
    await heardMeanwhile(own.id);
    await refusedThenTaken(own.id, "tg-w-own", R.REWRITTEN(), own.before);

    step("this part taken out, and the page told: the changes are shown, and nothing goes");
    const cut = await typedThen("Telegram sign-in (taken out, told)", [needed("tg-w-cut"), EXTRA, P5], (id) =>
      does("ask.update", { ask: id, remove_parts: ["p2"], reason: "No key is needed." }));
    await heardMeanwhile(cut.id);
    await app.until(`${changesShown(cut.id)} && !${part(cut.id, "p2")}`, 10_000);
    await sleep(500);
    await sentAre(app, cut.id, [], cut.before);
    assert.equal(await app.run(`${extraField(cut.id)}?.value`), WORDS);

    step("this part taken out, and only the record says so: nothing goes before it, and the hub refuses it");
    const gone = await typedThen("Telegram sign-in (taken out, not told)", [needed("tg-w-gone"), EXTRA, P5], (id) =>
      does("ask.update", { ask: id, remove_parts: ["p2"], reason: "No key is needed." }));
    await press(app, save(part(gone.id, "p2")));
    await app.until(`${errOf(part(gone.id, "p2"))} !== ''`, 20_000);
    await sentAre(app, gone.id, [["ask.answer", "p2"]], gone.before);
    assert.equal(partOf(app.hub, gone.id, "extra").answer ?? null, null);
    assert.equal(await app.run(`${extraField(gone.id)}?.value`), WORDS);
    await app.run("window.__hear()");

    step("the ask closed: nothing goes before the secret, and the hub refuses it");
    const shut = await typedThen("Telegram sign-in (closed)", [needed("tg-w-shut"), EXTRA], (id) => does("ask.withdraw", { ask: id, note: "Not needed any more." }));
    await heardMeanwhile(shut.id);
    const settled = `window.__settled.filter((s) => s.ask === ${J(shut.id)})`;
    await app.until(`${settled}.length > 0`, 20_000);
    assert.deepEqual(await app.run(settled), [{ ask: shut.id, part: "p2", ok: false }], "the hub refused the secret");
    await sentAre(app, shut.id, [["ask.answer", "p2"]], shut.before);
    const left = askRow(app.hub, shut.id);
    assert.deepEqual([left.state, ...left.parts.filter((p) => p.answer).map((p) => p.id)], ["withdrawn", "p1"], "the hub kept neither");
  });
});

/** Raised, its choice answered: what closes it is a part with its own controls (`p2`), asked already. */
const choiceIn = (app, thread, title, more) => {
  const id = raise(app.hub, thread, title, more);
  assert.ok(cmd(app.hub, "ask.answer", { ask: id, part: "p1", value: { kind: "chosen", options: ["app"] } }).ok !== false);
  return id;
};
/** The card has heard that answer too: raised a moment before it, the choice may be drawn open first, its own comment and all. */
const heard = (root) => `![...(${root}?.querySelectorAll('.aop-o') ?? [])].some((o) => o.textContent.includes('Built into the app'))`;
const needed = (name) => secretPart(name, { required: true, when: undefined });

for (const at of [{ name: "desktop", width: 1440, height: 900, hover: true }, { name: "iPad", width: 834, height: 1194 }, { name: "phone", width: 390, height: 844 }]) {
  test(`the card in its thread, on ${at.name}: words typed beside a required secret go before it closes the ask`, { timeout: 300_000 }, async (t) => {
    const { name: _, ...size } = at;
    await withApp(t, async (app, thread) => {
      const card = (title) => `document.querySelector(${J(`.th article.ask[aria-label="${title}"]`)})`;
      const typed = (title) => `${card(title)}?.querySelector('form.nt :is(input[type=text], textarea)')`;
      const onCard = async (title, more, ready) => {
        const id = choiceIn(app, thread, title, more);
        await app.until(`(() => { const c = ${card(title)}; c?.scrollIntoView({ block: 'center' }); return !!${field(card(title), "api_id")} && !!${ready ?? typed(title)} && ${heard(card(title))}; })()`, 30_000);
        return id;
      };
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } }); true`);

      step("the words go first, then the secret");
      const t1 = "Telegram sign-in (card, words beside)";
      const id = await onCard(t1, [needed("tg-c-words"), EXTRA]);
      await typeIn(app, typed(t1), "Use the team's phone number");
      await fillSecret(app, card(t1));
      await watchField(app, card(t1));
      await app.run(`window.__sent = []; true`);
      await press(app, save(card(t1)));
      await waitFor("saved", () => savedAs(app.hub, id, "tg-c-words"));
      assert.deepEqual(await sentParts(app), [["ask.answer", "extra"], ["ask.answer", "p2"]]);
      assert.equal(partOf(app.hub, id, "extra").answer.value.text, "Use the team's phone number");
      assert.equal(askRow(app.hub, id).state, "answered");
      await app.until(`!${card(t1)}`, 20_000);
      if (at.name !== "desktop") return;

      step("the choice answered elsewhere, the card not told yet: the words still go first");
      const t0 = "Telegram sign-in (card behind)";
      await app.run(`window.__behind = true; true`);
      const late = choiceIn(app, thread, t0, [needed("tg-c-late"), EXTRA]);
      const extraIn = `[...(${card(t0)}?.querySelectorAll('form.nt :is(input[type=text], textarea)') ?? [])].at(-1)`;
      await app.until(`(() => { const c = ${card(t0)}; c?.scrollIntoView({ block: 'center' }); return !!${field(card(t0), "api_id")} && !!${extraIn} && !${heard(card(t0))}; })()`, 30_000);
      await typeIn(app, extraIn, "Use the team's phone number");
      await fillSecret(app, card(t0));
      await app.run(`window.__sent = []; true`);
      const then = await pageSays(app, late, extraIn);
      await press(app, save(card(t0)));
      await waitSaved(app, late, "tg-c-late", card(t0));
      await app.run(`window.__behind = false; true`);
      await sentAre(app, late, [["ask.answer", "extra"], ["ask.answer", "p2"]], then);
      assert.equal(partOf(app.hub, late, "extra").answer.value.text, "Use the team's phone number");

      step("the record is slow, and the card hears of the choice while it waits: the words still go first");
      const ts = "Telegram sign-in (card behind, slow record)";
      await app.run(`window.__behind = true; true`);
      const slow = choiceIn(app, thread, ts, [needed("tg-c-slow"), EXTRA]);
      const extraSlow = `[...(${card(ts)}?.querySelectorAll('form.nt :is(input[type=text], textarea)') ?? [])].at(-1)`;
      await app.until(`(() => { const c = ${card(ts)}; c?.scrollIntoView({ block: 'center' }); return !!${field(card(ts), "api_id")} && !!${extraSlow} && !${heard(card(ts))}; })()`, 30_000);
      await typeIn(app, extraSlow, "Use the team's phone number");
      await fillSecret(app, card(ts));
      await app.run(`window.__sent = []; true`);
      const was = await pageSays(app, slow, extraSlow);
      await app.run(hang(slow));
      await press(app, save(card(ts)));
      await app.until("window.__hung", 10_000);
      await app.run("window.__hear()");
      await waitSaved(app, slow, "tg-c-slow", card(ts));
      await sentAre(app, slow, [["ask.answer", "extra"], ["ask.answer", "p2"]], was);

      step("left empty, the secret goes alone");
      const t2 = "Telegram sign-in (card, nothing beside)";
      const alone = await onCard(t2, [needed("tg-c-alone"), EXTRA]);
      await fillSecret(app, card(t2));
      await app.run(`window.__sent = []; true`);
      await press(app, save(card(t2)));
      await waitFor("saved", () => savedAs(app.hub, alone, "tg-c-alone"));
      assert.deepEqual(await sentParts(app), [["ask.answer", "p2"]]);
      assert.equal(partOf(app.hub, alone, "extra").answer ?? null, null);

      step("another required question keeps the ask open: the words stay in their field, not sent");
      const t3 = "Telegram sign-in (card, another required)";
      const more = await onCard(t3, [needed("tg-c-more"), EXTRA, { id: "p5", kind: "text", question: "Who looks after it?" }]);
      await typeIn(app, typed(t3), "Not sent yet");
      await fillSecret(app, card(t3));
      await app.run(`window.__sent = []; true`);
      await press(app, save(card(t3)));
      await waitFor("saved", () => savedAs(app.hub, more, "tg-c-more"));
      assert.deepEqual(await sentParts(app), [["ask.answer", "p2"]]);
      assert.equal(askRow(app.hub, more).state, "open");
      assert.equal(await app.run(`${typed(t3)}.value`), "Not sent yet");

      step("a comment beside a question with nothing picked: nothing goes, the caret is put there; picked, both go");
      const t4 = "Telegram sign-in (card, half answered)";
      const choice = { ...EXTRA, kind: "choice", options: [{ id: "a", label: "Yes", consequence: "Said." }, { id: "b", label: "No", consequence: "Not said." }] };
      const half = await onCard(t4, [needed("tg-c-half"), choice], `${card(t4)}?.querySelector('.aop-o')`);
      await press(app, btnIn(card(t4), "Add a comment"));
      const note = `${card(t4)}?.querySelector('.anote textarea')`;
      await app.until(`!!${note}`, 5_000);
      await typeIn(app, note, "Ask Dana first");
      await fillSecret(app, card(t4));
      await app.run(`window.__sent = []; true`);
      await press(app, save(card(t4)));
      await app.until(`${errOf(card(t4))} !== ''`, 10_000);
      assert.equal(await app.run(errOf(card(t4))), R.ANSWER_EARLIER());
      assert.deepEqual(await sentParts(app), []);
      assert.deepEqual(await values(app, card(t4)), [API_ID, API_HASH]);
      assert.equal(await app.run(`${note}.value`), "Ask Dana first");
      assert.equal(await app.run(`!!document.activeElement?.closest('.pt')?.querySelector('.aop-o')`), true, "the keyboard is on that question");
      await app.run(`[...${card(t4)}.querySelectorAll('.aop-o')].find((o) => o.textContent.includes('Yes')).querySelector('input').click(); true`);
      await press(app, save(card(t4)));
      await waitFor("saved", () => savedAs(app.hub, half, "tg-c-half"));
      assert.deepEqual(partOf(app.hub, half, "extra").answer.value, { kind: "chosen", options: ["a"] });
      assert.equal(partOf(app.hub, half, "extra").answer.note, "Ask Dana first");

      for (const [what, spec, label, kind] of [
        ["a pre-flight approval", { kind: "preflight_approval", category: "mutation", action: "Rotate the key", target: "The sign-in service", undo: "Put the old key back" }, "Approve", "yes"],
        ["computer use", { kind: "computer_use", what: "Open Telegram and make the key" }, "Not now", "no"],
        ["a sign-in", { kind: "connect", account: "Telegram" }, "Not now", "no"],
        ["an outward draft", { kind: "outward_draft", channel: "email", to: ["dana@example.com"], subject: "The new sign-in", body: "It ships on Friday." }, "Not now", "no"],
      ]) {
        step(`${what} on the card: the same`);
        const t = `Own part on the card: ${what}`;
        const own = choiceIn(app, thread, t, [{ id: "p2", ...spec }, EXTRA]);
        const words = `${card(t)}?.querySelector('form.nt input[type=text]')`;
        await app.until(`(() => { ${card(t)}?.scrollIntoView({ block: 'center' }); return !!${words} && !!${btnIn(card(t), label)} && ${heard(card(t))}; })()`, 30_000);
        await typeIn(app, words, "Said first");
        await app.run(`window.__sent = []; true`);
        await press(app, btnIn(card(t), label));
        await waitFor(`${what} answered`, () => partOf(app.hub, own, "p2")?.answer?.value?.kind === kind);
        assert.deepEqual(await sentParts(app), [["ask.answer", "extra"], ["ask.answer", "p2"]]);
        assert.equal(partOf(app.hub, own, "extra").answer.value.text, "Said first");
      }
    }, size);
  });
}

test("M3 and M4 on the page: a yes and a no are read apart, and a question the press closes never holds it back", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    const flight = { id: "p2", kind: "preflight_approval", category: "mutation", action: "Rotate the key", target: "The sign-in service", undo: "Put the old key back" };
    const extra = (id) => `${part(id, "extra")}?.querySelector('textarea')`;
    const says = (value) => ({ equals: { part: "p2", value } });
    const chosen = (id) => `!!${part(id, "p1")}?.querySelector('.akv-o[data-chosen]')`;
    for (const [what, when, label, first] of [
      ["asked on yes, answered yes: the ask stays open, the words stay", says("yes"), "Approve", false],
      ["asked unless yes, answered yes: it closes the ask, the words first", { all: [{ answered: { part: "p2" } }, { not: says("yes") }] }, "Approve", true],
    ]) {
      step(what);
      const id = choiceIn(app, thread, `Rotate the key (${what})`, [flight, EXTRA, { id: "p5", kind: "text", question: "What comes next?", when }]);
      await open(app, id, `!!${extra(id)} && !!${btnIn(part(id, "p2"), label)} && ${chosen(id)}`);
      await typeIn(app, extra(id), "Mind the backups");
      await app.run(`window.__sent = []; true`);
      await press(app, btnIn(part(id, "p2"), label));
      await waitFor("answered", () => partOf(app.hub, id, "p2")?.answer?.value?.kind === "yes");
      assert.deepEqual(await sentParts(app), first ? [["ask.answer", "extra"], ["ask.answer", "p2"]] : [["ask.answer", "p2"]]);
      assert.equal(askRow(app.hub, id).state, first ? "answered" : "open");
      if (first) assert.equal(partOf(app.hub, id, "extra").answer.value.text, "Mind the backups");
      else {
        await app.until(`!!${part(id, "p5")} && ${extra(id)}?.value === "Mind the backups"`, 10_000);
        assert.equal(partOf(app.hub, id, "extra").answer ?? null, null);
      }
    }

    step("a question shown only until the secret is given, begun and not finished: the secret is saved");
    const id = choiceIn(app, thread, "Telegram sign-in (if not, why)", [
      needed("tg-if-not"),
      { id: "p4", kind: "choice", question: "If not, why?", options: [{ id: "a", label: "Later", consequence: "Asked again." }, { id: "b", label: "Never", consequence: "Dropped." }], required: false, when: { not: { answered: { part: "p2" } } } },
    ]);
    await open(app, id, `!!${field(part(id, "p2"), "api_id")} && !!${part(id, "p4")} && ${chosen(id)}`);
    await app.run(`[...${part(id, "p4")}.querySelectorAll('.aop-o')].find((o) => /Answer in words/.test(o.textContent)).querySelector('input').click(); true`);
    await app.until(`!!${part(id, "p4")}.querySelector('textarea')`, 5_000);
    await typeIn(app, `${part(id, "p4")}.querySelector('textarea')`, " ");
    await fillSecret(app, part(id, "p2"));
    await app.run(`window.__sent = []; true`);
    await press(app, save(part(id, "p2")));
    await waitFor("saved", () => savedAs(app.hub, id, "tg-if-not"));
    assert.deepEqual(await sentParts(app), [["ask.answer", "p2"]]);
  });
});

test("P2-2 and P2-3: Approve stays for the secret it brings in; Save secret never says yes to a spend or a gated act", { timeout: 300_000 }, async (t) => {
  await withApp(t, async (app, thread) => {
    const ask = (title, parts, more = {}) => {
      const out = cmd(app.hub, "ask.raise", { thread, title, context: "The team is moving sign-in to the app this week.", parts, ...more });
      assert.ok(out.ok !== false, J(out).slice(0, 900));
      return rows(app.hub, "ask").find((a) => a.title === title).id;
    };
    const yes = { equals: { part: "p1", value: "yes" } };
    const approve = { id: "p1", kind: "approve", action: "Move sign-in to the app", does: "Turns the app's own sign-in on.", where: "Settings", undo: "Turn it off again." };

    step("from the list, Approve with nothing picked: the ask stays, its secret there to give");
    const a = ask("Move sign-in", [approve, secretPart("tg-approve", { when: yes })]);
    await fromList(app, a, `!!${barSend(a)}`);
    assert.equal(await app.run(`!!${part(a, "p2")}`), false);
    await press(app, barSend(a));
    await waitFor("approved", () => partOf(app.hub, a, "p1")?.answer);
    await app.until(`!!${field(part(a, "p2"), "api_id")}`, 20_000);
    assert.equal(await app.run(`location.hash.includes(${J(a)})`), true);
    await fillSecret(app, part(a, "p2"));
    await press(app, save(part(a, "p2")));
    await waitFor("saved", () => savedAs(app.hub, a, "tg-approve"));
    await app.until(`!location.hash.includes(${J(a)})`, 10_000);

    for (const [what, first, more] of [
      ["a spend", { id: "p1", kind: "spend", vendor: "Telegram", item: "A business account", amount: 40000, currency: "USD", how_often: "once", recommended: "yes" }, {}],
      ["an approval that goes outside", { ...approve, recommended: "yes" }, { gate: "outside" }],
      ["an approval that can't be undone", { ...approve, recommended: "yes" }, { gate: "irreversible" }],
    ]) {
      step(`${what}, recommended: said to approve it first, and nothing goes`);
      const g = ask(`Gated: ${what}`, [first, secretPart(`tg-gated-${what.length}`, { when: yes })], more);
      await open(app, g);
      await fillSecret(app, part(g, "p2"));
      await app.run(`window.__sent = []; true`);
      await press(app, save(part(g, "p2")));
      await app.until(`${errOf(part(g, "p2"))} !== ''`, 10_000);
      assert.equal(await app.run(errOf(part(g, "p2"))), "Answer question 1 first.");
      assert.deepEqual(await sentParts(app), []);
      assert.deepEqual(await values(app, part(g, "p2")), [API_ID, API_HASH]);
      assert.equal(partOf(app.hub, g, "p1").answer ?? null, null);
    }
  });
});
