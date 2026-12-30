// Instant ask answering (30 Dec 2026), as pure modules: the panes the Inbox keeps drawn (asks/askPanesModel.ts), the asks
// whose answer is given and still to be sent (asks/leaving.ts, asks/sendRow.ts `answerBehind`), the visit that opens the
// first thing that waits (asks/inboxVisit.ts), and which of a part's own answers move on at once (asks/ownParts.ts). In
// the real app: ask-triage-speed-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load, loadMany } from "./ts.mjs";

const P = await load("asks/askPanesModel");
const V = await load("asks/inboxVisit");
const O = await load("asks/ownParts");

const ids = (s) => s.order.map((p) => p.id);
/** The page at rest for as long as it takes: looked at again until nothing more is drawn. */
const rested = (s, next, most) => {
  for (let i = 0; i < 9; i++) {
    const now = P.readyPanes(s, next, most);
    if (now === s) return s;
    assert.ok(now.order.length <= s.order.length + 1, "one drawn at a time");
    s = now;
  }
  throw new Error("never at rest");
};
const parts = (kind, more = {}) => ({ id: "p", spec: { kind, ...more } });

test("the ask that comes next is shown as it was drawn ahead, never made again", () => {
  let s = P.openPane(P.NO_ASK_PANES, "a");
  assert.deepEqual([ids(s), s.live.id], [["a"], "a"]);
  s = P.readyPanes(s, ["b", "c", "d"], 2);
  assert.deepEqual(ids(s), ["a", "b"], "one at a time, the nearest first");
  s = rested(s, ["b", "c", "d"], 2);
  assert.deepEqual(ids(s), ["a", "b", "c"]);
  const b = s.order[1];
  const next = P.openPane(s, "b");
  assert.equal(next.live, b, "the very pane drawn ahead");
  assert.equal(next.order, s.order, "no pane moves in the page, none is made or let go in that step");
  // At rest: the one left goes, and another is drawn ahead.
  const still = rested(next, ["c", "d"], 2);
  assert.deepEqual(ids(still), ["b", "c", "d"]);
  assert.equal(still.order[0], b);
  assert.equal(P.readyPanes(still, ["c", "d"], 2), still, "nothing changed: the same object");
});

test("an ask left is drawn afresh when it is opened again, even before the page rested", () => {
  const a = P.openPane(P.NO_ASK_PANES, "a");
  const b = P.openPane(P.readyPanes(a, ["b"], 1), "b");
  const back = P.openPane(b, "a");
  assert.notEqual(back.live, a.live, "another visit");
  assert.equal(back.live.id, "a");
  assert.equal(back.order[0], back.live, "a pane made for the screen comes first in the page");
  assert.deepEqual(ids(P.readyPanes(back, ["b"], 1)), ["a", "b"], "the two left are gone, and the next is drawn again");
});

test("answers faster than the page rests: one pane left is kept at most, and the one on screen is the first not left", () => {
  let s = P.openPane(P.NO_ASK_PANES, "a0");
  for (let i = 1; i <= 10; i++) {
    s = P.openPane(s, `a${i}`);
    assert.ok(s.left.size <= 1 && s.order.length <= 2, `after ${i}: ${ids(s)}`);
    assert.equal(s.order.find((p) => !s.left.has(p)), s.live);
  }
  // Two made ready, the nearer stepped past: it goes, so the one on screen still comes before any made ready.
  s = P.openPane(rested(P.openPane(P.NO_ASK_PANES, "a"), ["b", "c"], 2), "c");
  assert.deepEqual([ids(s), s.live.id], [["a", "c"], "c"]);
});

test("nothing open keeps nothing; none asked for draws none ahead", () => {
  const a = P.readyPanes(P.openPane(P.NO_ASK_PANES, "a"), ["b"], 1);
  assert.deepEqual(ids(P.openPane(a, null)), []);
  assert.deepEqual(ids(P.readyPanes(a, [], 2)), ["a"]);
  assert.deepEqual(ids(P.readyPanes(a, ["a", "b"], 1)), ["a", "b"], "never the one on screen twice");
  assert.equal(P.readyPanes(P.NO_ASK_PANES, ["a"], 1), P.NO_ASK_PANES);
});

test("a visit to the Inbox opens the first thing once: closed, it stays closed until the Inbox is come back to or another is turned to", () => {
  V.visiting("away");
  V.visiting({ scope: null, open: false });
  assert.equal(V.mayOpenFirst(null), true);
  V.visitDecided(null);
  V.visiting({ scope: null, open: true });
  V.visiting({ scope: null, open: false });
  assert.equal(V.mayOpenFirst(null), false, "closed, or left with Escape");
  V.visiting({ scope: "prj_1", open: false });
  assert.equal(V.mayOpenFirst("prj_1"), true, "another Inbox is another visit");
  V.visiting({ scope: "prj_1", open: true });
  V.visiting({ scope: "prj_1", open: false });
  assert.equal(V.mayOpenFirst("prj_1"), false, "something was opened there by hand");
  V.visiting("away");
  V.visiting({ scope: null, open: false });
  assert.equal(V.mayOpenFirst(null), true, "come back to");
});

test("a part's own answer moves on at once only where nothing is done until the hub says so", () => {
  const part = (kind) => ({ spec: { kind } });
  const no = { kind: "no" };
  const yes = { kind: "yes" };
  for (const k of ["preflight_approval", "outward_draft", "computer_use", "connect"]) assert.equal(O.ownGoesAtOnce(part(k), no), true, `${k}: a no`);
  assert.equal(O.ownGoesAtOnce(part("preflight_approval"), yes), true);
  assert.equal(O.ownGoesAtOnce(part("outward_draft"), yes), false, "a message is out only once the hub says it is");
  for (const k of ["secret", "secret_lease", "vault_unlock", "card_save"]) for (const v of [yes, no]) assert.equal(O.ownGoesAtOnce(part(k), v), false, `${k}: never drawn ahead (predict.ts)`);
  assert.equal(O.ownGoesAtOnce(part("choice"), { kind: "chosen", options: ["allow_once"] }), false, "a link shared");
});

// ---- An answer taken back -------------------------------------------------------------------------------------------

/** `asks/sendRow.ts` with the hub stood in for: what is sent is noted, and taken. */
const [S, Leaving] = await loadMany(["asks/sendRow", "asks/leaving"], {
  "../sync": "const the = () => ({ row: () => null, watchRow: () => () => undefined }); const send = (name, args) => { globalThis.__sent.push(args.answers.map((a) => a.value.kind).join()); return { id: 'c', answer: Promise.resolve({ ok: true, rev: 1, output: {} }) }; };",
  "./answerSend": "const answered = async () => null; const joinNotes = (_a, _p, value) => ({ value });",
  "./Draft": "const sendDraft = async () => true;",
  "./askNotes": "const clearAskNotes = () => {};",
  "./ShownOnce": "const withOnce = (x) => x;",
  "./askRow": "const answering = (_ids, p) => p;",
  "./setupPush": "const otherAnswer = () => {};",
});
const beat = () => new Promise((r) => setTimeout(r, 0));
const taken = [{ ask: "a", part: "p" }];
const answer = (by, kind) => S.answerManyNow("a", [{ part: "p", value: { kind } }], { quiet: true, by }).settle;

test("approved, taken back, declined while the file is still being checked: only the no goes, and nothing of the yes's review", async () => {
  globalThis.__sent = [];
  let checked;
  const reviews = [];
  const yes = S.beginAtOnce("a");
  // As a pinned file's: read, then what was left on it sent ahead of the answer (`AskPin.tsx`, `clean`).
  const first = S.answerBehind("a", yes, taken, async (aborted) => {
    await new Promise((r) => (checked = r));
    if (!aborted()) reviews.push("deliverable.answer_review");
    return null;
  }, () => answer(yes, "yes"));
  assert.equal(Leaving.isLeaving("a"), true);
  S.markUndone("a");
  assert.equal(Leaving.isLeaving("a"), false, "it waits again");

  const no = S.beginAtOnce("a");
  assert.ok(no, "it takes a press at once");
  let checkedNo;
  const second = S.answerBehind("a", no, taken, () => new Promise((r) => (checkedNo = () => r(null))), () => answer(no, "no"));
  checked();
  const ended = await first;
  S.endAtOnce("a", yes);
  Leaving.stay("a", yes);
  assert.deepEqual([ended.ok, ended.undone, yes.over], [false, true, true], "the newer answer has the ask now");
  assert.equal(Leaving.isLeaving("a"), true, "an answer taken back never lets the one after it show again");
  assert.equal(S.atOnceNow("a"), true);
  checkedNo();
  assert.equal((await second).ok, true);
  S.endAtOnce("a", no);
  assert.deepEqual([globalThis.__sent, reviews], [["no"], []]);
  assert.equal(Leaving.isLeaving("a"), false);
});

test("taken back alone sends nothing; a check that fails after it says nothing", async () => {
  globalThis.__sent = [];
  const by = S.beginAtOnce("a");
  let fail;
  const end = S.answerBehind("a", by, taken, () => new Promise((_, no) => (fail = no)), () => answer(by, "yes"));
  S.markUndone("a");
  fail(new Error("connection"));
  assert.deepEqual(await end, { ok: false, taken: [], why: "", undone: true });
  S.endAtOnce("a", by);
  assert.deepEqual(globalThis.__sent, []);
  // A later one is not taken for it.
  const next = S.beginAtOnce("a");
  assert.equal(next.undone, false);
  assert.equal((await S.answerBehind("a", next, taken, async () => null, () => answer(next, "yes"))).ok, true);
  S.endAtOnce("a", next);
  assert.deepEqual(globalThis.__sent, ["yes"]);
});

// ---- What can be taken back (asks/recall.ts, as the record's `take_back`) ------------------------------------------------

const R = await load("asks/recall");
const T = await load("asks/askToast");

test("an answer the hub acts on as it is given is not one to take back; any other is", () => {
  const change = (of) => parts("change", { of });
  const setting = (name) => change({ kind: "setting", command: { name } });
  const share = { id: "share", spec: { kind: "choice", options: ["allow_once", "in_app_only", "decline"].map((id) => ({ id })) } };
  const yes = { kind: "yes" };
  const final = [
    ["a payment's pre-flight", parts("preflight_approval", { outward_kind: "payment" }), yes],
    ["a remote command", setting("job.start"), yes],
    ["a remote command, always", setting("job.start"), { kind: "always" }],
    ["a setting", setting("project.update"), yes],
    ["a routine", change({ kind: "routine", routine: {} }), yes],
    ["memory", change({ kind: "memory" }), yes],
    ["an outcome", change({ kind: "outcome" }), yes],
    ["a project", change({ kind: "project_setup" }), yes],
    ["a message", parts("outward_draft"), yes],
    ["a draft", parts("draft"), yes],
    ["a secret lent", parts("secret_lease"), yes],
    ["the vault", parts("vault_unlock"), yes],
    ["a card kept", parts("card_save"), yes],
    ["computer use", parts("computer_use"), { kind: "given" }],
    ["a sign-in", parts("connect"), { kind: "given" }],
    ["Link, a yes", parts("spend", { spend_request_id: "lsrq_1" }), yes],
    ["Link, a no", parts("spend", { spend_request_id: "lsrq_1" }), { kind: "no" }],
    ["a link shared", share, { kind: "chosen", options: ["allow_once"] }],
  ];
  for (const [what, part, value] of final) assert.equal(R.canRecallAnswer(part, value), false, what);
  const back = [
    ["a pre-flight that names nothing outside", parts("preflight_approval"), yes],
    ["a payment refused", parts("preflight_approval", { outward_kind: "payment" }), { kind: "no" }],
    ["a message refused", parts("outward_draft"), { kind: "no" }],
    ["a command refused", setting("job.start"), { kind: "no" }],
    ["words for a routine", change({ kind: "routine" }), { kind: "text", text: "later" }],
    ["a role's change, the asker's to make", change({ kind: "role" }), yes],
    ["a draft its channel recalls", parts("draft", { recallable: true }), yes],
    ["an approval", parts("approve"), yes],
    ["a spend", parts("spend", { amount: 5 }), yes],
    ["a choice", parts("choice"), { kind: "chosen", options: ["fri"] }],
    ["a link kept in the app", share, { kind: "chosen", options: ["in_app_only"] }],
  ];
  for (const [what, part, value] of back) assert.equal(R.canRecallAnswer(part, value), true, what);
  assert.equal(R.canRecallAnswer(parts("outward_draft"), undefined), false, "none said: the stricter");
  assert.equal(R.canRecallAnswer(setting("project.update"), yes, true), true, "one of several that go together, others still open: not made yet");
});

test("no Undo is offered for one, whatever its part is answered by", () => {
  const ask = { id: "a", title: "Pay the invoice", thread: "t" };
  const labels = (part, kind) => {
    const about = T.aboutAsk(ask, [{ part, value: { kind } }], { approve: kind === "yes", threadTitle: "Books", projectName: "Home" });
    return T.planAskToast({ text: "", about: [about], taken: 1 }, { thread: null, ask: null }).actions.map((a) => a.label);
  };
  const pay = parts("preflight_approval", { outward_kind: "payment" });
  assert.ok(!labels(pay, "yes").includes("Undo"), "a payment recorded");
  assert.ok(labels(pay, "no").includes("Undo"));
  assert.ok(labels(parts("preflight_approval"), "yes").includes("Undo"));
  assert.ok(!labels(parts("change", { of: { kind: "setting", command: { name: "job.start" } } }), "yes").includes("Undo"), "a command started");
  assert.ok(!labels(parts("spend", { spend_request_id: "lsrq_1" }), "no").includes("Undo"), "denied in Link");
});

// ---- Access given to one place, one change at a time (settings/integrations/grantLane.ts) ---------------------------

const G = await load("settings/integrations/grantLane");

/** A hub that grants a profile, its rows reaching the page only when told to, and the page's own copy of them. */
let places = 0;
function place() {
  const lane = `place ${++places}`;
  let rev = 0;
  let hub;
  let page;
  const told = new Set();
  const late = [];
  const write = (to) => {
    hub = to;
    const [at, row] = [++rev, structuredClone(to)];
    late.push(() => ((page = row), [...told].forEach((fn) => fn(at))));
    return Promise.resolve({ ok: true, rev: at });
  };
  const inTurn = (send) =>
    G.inLane(lane, async (until) => {
      const now = structuredClone(page);
      const followed = G.followRows((fn) => (told.add(fn), () => told.delete(fn)));
      const a = await send(now);
      until(followed(a.rev));
      return { ...a, was: now };
    });
  return {
    grant: (profile, level = "standard") => inTurn(() => write({ ...hub, profiles: [...(hub?.profiles ?? []).filter((g) => g.profile !== profile), { profile, max_capability_tier: level }] })),
    undo: (profile, was) => inTurn((now) => write(G.policyWithout({ profile }, was, now))),
    rows: () => late.splice(0).forEach((go) => go()),
    waiting: () => late.length,
    has: () => (hub?.profiles ?? []).map((g) => `${g.profile}:${g.max_capability_tier}`).sort(),
  };
}

test("two grants to one place: the second waits for the first's rows, and its Undo leaves the first alone", async () => {
  const p = place();
  const one = await p.grant("work");
  let sent = false;
  const second = p.grant("home").then((a) => ((sent = true), a));
  await beat();
  assert.deepEqual([sent, p.has()], [false, ["work:standard"]], "answered, but its rows are not here: the second is not sent yet");
  p.rows();
  const two = await second;
  p.rows();
  assert.deepEqual(two.was.profiles.map((g) => g.profile), ["work"], "what the place had, with the first in it");
  await p.undo("home", two.was);
  p.rows();
  assert.deepEqual(p.has(), ["work:standard"]);
  await p.undo("work", one.was);
  assert.deepEqual(p.has(), []);
});

test("the first grant's Undo waits its turn too, and leaves the second", async () => {
  const p = place();
  const one = await p.grant("work");
  const second = p.grant("home");
  const undone = p.undo("work", one.was);
  for (let i = 0; i < 4; i++) p.rows(), await beat();
  await Promise.all([second, undone]);
  assert.deepEqual(p.has(), ["home:standard"]);
});

test("an Undo gives a profile back the level it had, and the whole integration what it had", () => {
  const was = { all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: "work", max_capability_tier: "read_only" }] };
  const now = { all_profiles: true, max_capability_tier: "admin", profiles: [{ profile: "work", max_capability_tier: "standard" }, { profile: "home", max_capability_tier: "standard" }] };
  assert.deepEqual(G.policyWithout({ profile: "work" }, was, now).profiles, [{ profile: "home", max_capability_tier: "standard" }, { profile: "work", max_capability_tier: "read_only" }]);
  const whole = G.policyWithout({}, was, now);
  assert.deepEqual([whole.all_profiles, whole.max_capability_tier, whole.profiles.length], [false, "standard", 2]);
});

test("which answers to an access request have an Undo", () => {
  assert.equal(G.grantUndoable("grant_to_project", true, false), true);
  assert.equal(G.grantUndoable("allow_once", false, false), true);
  assert.equal(G.grantUndoable("grant_to_project", false, false), false, "what the place had was not read");
  assert.equal(G.grantUndoable("deny", true, false), false);
  for (const d of ["grant_to_project", "allow_once"]) assert.equal(G.grantUndoable(d, true, true), false, "other machines turned on with it stay on");
});
