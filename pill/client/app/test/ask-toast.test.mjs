// The Inbox's one toast, as data (Option C; owner, 16 Dec 2026; #19748): every Ask state's words and explicit buttons,
// planned with no page (`asks/askToast.ts`), and the context that drops a button going nowhere new. Never a tap on the
// card's body; a failure is a fault (its icon, never a tick); a batch has Undo all and Details with Thread and View.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
const A = await load("asks/askToast");
const R = await load("asks/refusal");

const away = { thread: null, ask: null };
const where = { ask: "ask_1", thread: "thr_1", threadTitle: "Release Train", project: "prj_1", projectName: "Pill" };
const labels = (plan) => plan.actions.map((a) => `${a.label}${a.primary ? "*" : ""}${a.quiet ? "~" : ""}${a.undo ? "^" : ""}`);
const one = (about, extra = {}) => A.planAskToast({ text: "", about: [about], taken: 1, ...extra }, away);

test("1. approval: Approved / Declined “Title”, <Thread> in <Project>, Open thread (Thread) + quiet View + Undo", () => {
  const p = one({ ...where, title: "Deploy Redpill 18", approve: true, kind: "approval" });
  assert.equal(p.text, "Approved “Deploy Redpill 18”");
  assert.equal(p.subtitle, "Release Train in Pill");
  assert.deepEqual(labels(p), ["Open thread*", "View~", "Undo^"]);
  assert.equal(p.actions[0].phoneLabel, "Thread", "Thread on a crowded phone");
  assert.equal(p.tone, "neutral");
  assert.equal(one({ ...where, title: "Spend $40", approve: false, kind: "approval" }).text, "Declined “Spend $40”");
});

const said = (title, kind = "approval", approve = true) => A.toastText([{ title, approve, kind }]);
/** Each title, and what its toast says, for a `kind` answered yes or no. */
const says = (kind, approve, table) => {
  for (const [title, text] of table) assert.equal(said(title, kind, approve), text, `${kind} ${approve}: ${title}`);
};

test("1a. Approved never says its verb twice: a leading Approve or Confirm goes, as a label or before its object, the rest as written", () => {
  const table = [
    ["Approve the Alder One brief", "Approved “the Alder One brief”"],
    ["Approve iOS build", "Approved “iOS build”"],
    ["Confirm rollback owner", "Approved “rollback owner”"],
    ["approve DNS edit", "Approved “DNS edit”"],
    ["CONFIRM   the date", "Approved “the date”"],
    ["  Approve the brief", "Approved “the brief”"],
    ["Approve: Deploy Redpill 18", "Approved “Deploy Redpill 18”"],
    ["Approve:Deploy", "Approved “Deploy”"],
    ["Confirm — rollback owner", "Approved “rollback owner”"],
    ["Approve – rollback owner", "Approved “rollback owner”"],
    ["Approve - rollback owner", "Approved “rollback owner”"],
    ["Confirm: whether to enable X", "Approved “whether to enable X”"],
    ["Approve the plan: phase 2", "Approved “the plan: phase 2”"],
    ["Approve Approve button copy", "Approved “Approve button copy”"],
    // Only the whole word goes on from the verb: these are the object's own.
    ["Approve Android build", "Approved “Android build”"],
    ["Approve order 42", "Approved “order 42”"],
    ["Approve after-hours deploy", "Approved “after-hours deploy”"],
  ];
  says("approval", true, table);
  says(undefined, true, table);
  says("answer", true, table);
  const p = one({ ...where, title: "Approve the Alder One brief", approve: true, kind: "approval" });
  assert.equal(p.text, "Approved “the Alder One brief”");
  assert.equal(p.subtitle, "Release Train in Pill", "where it lives, as before");
  assert.deepEqual(labels(p), ["Open thread*", "View~", "Undo^"]);
});

test("1b. the title stays whole where trimming would leave a fragment, or the word only starts like the verb", () => {
  const whole = [
    "Approve and merge PR #42",
    "Approve & ship v1.0.2",
    "Approve or reject the draft",
    "Approve/reject",
    "Approve / reject",
    "Approve, then deploy",
    "Approve then deploy",
    "Confirm if backups ran",
    "Confirm whether to enable X",
    "Confirm that DNS propagated",
    "Confirm to continue",
    "Approve before Friday",
    "Approve after the demo",
    "Confirm when ready",
    "Approve with changes",
    "Approve WITHOUT changes",
    "Approved list",
    "Approver role",
    "Approval policy",
    "Confirmation email",
    "Confirmed guests",
    "Approve-only role",
    "Deploy Redpill 18",
    "Please approve the brief",
    "Sign off on the brief",
  ];
  says("approval", true, whole.map((t) => [t, `Approved “${t}”`]));
});

test("1c. a title that is the verb alone says it once, with no empty quotes", () => {
  says("approval", true, ["Approve", "Approve?", "Confirm!", "Approve:", "Approve —", "approve …", " Confirm "].map((t) => [t, "Approved"]));
  says("signoff", true, ["Sign off", "Sign off?", "Sign off on", "Sign off on:", "Sign-off", "Sign-off:"].map((t) => [t, "Signed off"]));
  says("approval", false, ["Decline", "Decline?"].map((t) => [t, "Declined"]));
  says("draft", false, [["Decline.", "Declined"]]);
});

test("1d. Signed off: Sign off (on) goes, Sign-off only as a label; Visual sign-off keeps its Visual", () => {
  says("signoff", true, [
    ["Sign off on Pill v1.0.2 Release Notes", "Signed off “Pill v1.0.2 Release Notes”"],
    ["sign off on: the film", "Signed off “the film”"],
    ["Sign off: Linux WebKit disclosure icon", "Signed off “Linux WebKit disclosure icon”"],
    ["Sign off — the film", "Signed off “the film”"],
    ["Sign off the brief", "Signed off “the brief”"],
    ["Sign off online store", "Signed off “online store”"],
    ["Sign off on-call rota", "Signed off “on-call rota”"],
    ["Sign-off: Release notes", "Signed off “Release notes”"],
    ["Sign-off - Release notes", "Signed off “Release notes”"],
  ]);
  const whole = ["Sign-off checklist", "Sign-off (final) deck", "Sign-off-ready build", "Sign offs this week", "Sign off and publish", "Sign off on whether to ship", "Visual sign-off: Toast", "Approve the brief"];
  says("signoff", true, whole.map((t) => [t, `Signed off “${t}”`]));
});

test("1e. Declined trims Decline alone, so a declined Approve … still says what was asked; other answers keep their titles", () => {
  for (const kind of ["approval", "draft"]) {
    says(kind, false, [
      ["Decline the invite", "Declined “the invite”"],
      ["Decline: Friday call", "Declined “Friday call”"],
      ["Decline and refund", "Declined “Decline and refund”"],
      ["Declined payments", "Declined “Declined payments”"],
      ["Approve the Alder One brief", "Declined “Approve the Alder One brief”"],
      ["Confirm rollback owner", "Declined “Confirm rollback owner”"],
    ]);
  }
  assert.equal(said("Approve the brief", "answer", false), "Answered “Approve the brief”");
  assert.equal(said("Approve the reply", "draft"), "Sending “Approve the reply”");
  assert.equal(A.toastText([{ title: "Approve the kit", approve: true, kind: "files", fileCount: 1 }]), "Sent 1 file for “Approve the kit”");
  assert.equal(A.toastText([{ title: "Approve the kit", approve: false, kind: "notes", noteCount: 1 }]), "Sent 1 note on “Approve the kit”");
  const gone = A.planAskToast({ text: "", about: [{ ...where, title: "Approve the brief", approve: false }], taken: 0, dismissed: true }, away);
  assert.equal(gone.text, "Dismissed “Approve the brief”");
  // Several at once: the first and the Details rows are the asks' own titles.
  const many = A.planAskToast({ text: "", about: ["Approve the brief", "Confirm the date"].map((title) => ({ ...where, title, approve: true, kind: "approval" })), taken: 2 }, away);
  assert.equal(many.text, "Approved 2 asks");
  assert.equal(many.subtitle, "Approve the brief and 1 more");
  assert.deepEqual(many.rows.map((r) => r.label), ["Approve the brief", "Confirm the date"]);
});

test("the icon: a tick once it is done, its own for files and secrets, the arc in part, a fault's on a failure", () => {
  const about = { ...where, title: "Deploy", approve: true };
  const icon = (t) => A.planAskToast({ text: "x", about: [], taken: 0, ...t }, away).icon;
  for (const kind of ["approval", "choice", "draft", "signoff", "notes", "answer", undefined]) assert.equal(icon({ about: [{ ...about, kind }] }), "i-check", String(kind));
  assert.equal(icon({ about: [{ ...about, approve: false, kind: "approval" }] }), "i-check", "a no is done too");
  assert.equal(icon({ about: [about, about] }), "i-check", "several at once");
  assert.equal(icon({ about: [about], dismissed: true }), "i-check", "dismissed");
  assert.equal(icon({ dismissed: true }), "i-check", "dismissed, no ask named");
  assert.equal(icon({}), "i-check", "no ask named");
  assert.equal(icon({ about: [{ ...about, kind: "files", fileCount: 1 }] }), "i-up");
  assert.equal(icon({ about: [{ ...about, kind: "secret", secretName: "KEY" }] }), "i-key");
  assert.equal(icon({ about: [{ ...about, kind: "partial", parts: [{ label: "A", done: true }, { label: "B", done: false }] }] }), undefined);
  for (const fault of ["conflict", "rewritten", "offline", "refused"]) assert.equal(icon({ about: [about], tone: "fault", fault }), "i-fault", fault);
  assert.equal(icon({ about: [about, about], tone: "fault" }), "i-fault");
});

test("context: in the ask's thread, no Open thread and View ask takes the left; on the ask itself, no View", () => {
  const about = { ...where, title: "Deploy", approve: true, kind: "approval" };
  const inThread = A.planAskToast({ text: "", about: [about], taken: 1 }, { thread: "thr_1", ask: null });
  assert.deepEqual(labels(inThread), ["View ask*", "Undo^"]);
  const onAsk = A.planAskToast({ text: "", about: [about], taken: 1 }, { thread: null, ask: "ask_1" });
  assert.deepEqual(labels(onAsk), ["Open thread*", "Undo^"]);
});

test("2-6. choice, draft, deliverable, secret and files say what was done", () => {
  assert.equal(one({ ...where, title: "Cadence", approve: false, kind: "choice", choiceLabel: "Weekly" }).text, "Chose “Weekly”");
  const draft = one({ ...where, title: "Reply", approve: true, kind: "draft", recipient: "Moni", channelName: "iMessage", recallable: false });
  assert.equal(draft.text, "Sending draft to Moni");
  assert.equal(draft.subtitle, "iMessage via Pill");
  assert.deepEqual(labels(draft), ["Open thread*", "View~"], "a message gone out has no Undo");
  assert.equal(one({ ...where, title: "Launch film", approve: true, kind: "signoff" }).text, "Signed off “Launch film”");
  assert.equal(one({ ...where, title: "Launch film", approve: false, kind: "notes", noteCount: 3 }).text, "Sent 3 notes on “Launch film”");
  const secret = one({ ...where, title: "Key", approve: true, kind: "secret", secretName: "STRIPE_KEY", secretScope: "Pill" });
  assert.equal(secret.text, "Saved secret “STRIPE_KEY”");
  assert.equal(secret.subtitle, "Scoped to Pill");
  assert.equal(secret.icon, "i-key");
  const files = one({ ...where, title: "Press kit", approve: true, kind: "files", fileCount: 2 });
  assert.equal(files.text, "Sent 2 files for “Press kit”");
  assert.equal(files.icon, "i-up");
});

test("6. multi-part in part: the ring, done/total by the parts, the checklist, Continue and Undo; on the ask, no Continue", () => {
  const parts = [
    { label: "Approve deploy window", done: true },
    { label: "Confirm rollback owner", done: true },
    { label: "Upload release notes", done: false },
  ];
  const p = one({ ...where, title: "Release checklist", approve: true, kind: "partial", parts });
  assert.equal(p.text, "Release checklist");
  assert.deepEqual(p.ring, { done: 2, total: 3 });
  assert.deepEqual(p.parts, parts);
  assert.equal(p.icon, undefined, "the arc stands in the icon's place");
  assert.deepEqual(labels(p), ["Continue*", "Undo^"]);
  const here = A.planAskToast({ text: "", about: [{ ...where, title: "Release checklist", approve: true, kind: "partial", parts }], taken: 1 }, { thread: null, ask: "ask_1" });
  assert.deepEqual(labels(here), ["Undo^"]);
});

test("7. a sweep: Approved N asks, <First> and N-1 more, Undo all and Details rows with Thread and View", () => {
  const about = ["Deploy Redpill 18", "Approve DNS edit", "Visual sweep", "Usage digest"].map((title, i) => ({ title, approve: true, ask: `a${i}`, thread: `t${i}`, project: null }));
  const p = A.planAskToast({ text: "", about, taken: 4 }, away);
  assert.equal(p.text, "Approved 4 asks");
  assert.equal(p.subtitle, "Deploy Redpill 18 and 3 more");
  assert.deepEqual(labels(p), ["Undo all^"]);
  assert.equal(p.rows.length, 4);
  assert.deepEqual(p.rows[0].actions.map((a) => [a.label, a.kind, !!a.primary]), [["Thread", "thread", true], ["View", "view", false]]);
  assert.equal(A.toastText([{ title: "a", approve: true }, { title: "b", approve: false }]), "Answered 2 asks");
});

test("8. dismissed: Dismissed “Title”, Open thread and View, never a fake Undo", () => {
  const p = A.planAskToast({ text: "Ask dismissed", about: [{ ...where, title: "Old ask", approve: false }], taken: 0, dismissed: true }, away);
  assert.equal(p.text, "Dismissed “Old ask”");
  assert.equal(p.subtitle, "Release Train in Pill");
  assert.deepEqual(labels(p), ["Open thread*", "View~"]);
  // No ask named (an older caller): its own words.
  assert.equal(A.planAskToast({ text: "Ask dismissed", about: [], taken: 0, dismissed: true }, away).text, "Ask dismissed");
});

test("13. failures are faults with their own buttons: closed elsewhere, rewritten, offline (Retry + Details)", () => {
  const about = [{ ...where, title: "Deploy", approve: true }];
  const conflict = A.planAskToast({ text: R.ALREADY_ANSWERED(), about, taken: 0, tone: "fault", fault: R.faultKindOf(R.ALREADY_ANSWERED()) }, away);
  assert.equal(conflict.tone, "fault");
  assert.equal(conflict.icon, "i-fault", "never a tick on a failure");
  assert.deepEqual(labels(conflict), ["View*", "Open thread"]);
  const rewritten = A.planAskToast({ text: R.REWRITTEN(), about, taken: 0, tone: "fault", fault: R.faultKindOf(R.REWRITTEN()) }, away);
  assert.deepEqual(labels(rewritten), ["Review changes*"]);
  assert.equal(R.faultKindOf(R.ROUTINE_CHANGED()), "rewritten", "G14");
  const offline = A.planAskToast({ text: R.NO_CONNECTION(), about, taken: 0, tone: "fault", fault: R.faultKindOf(R.NO_CONNECTION()), retry: true }, away);
  assert.deepEqual(labels(offline), ["Retry*"]);
  assert.ok(offline.summary, "Details say what happened");
  assert.equal(R.faultKindOf(R.ALREADY_WITHDRAWN()), "conflict");
  assert.equal(R.faultKindOf(R.NOT_DISMISSED()), "refused", "a refusal is never Retry's (P2-1)");
  assert.equal(R.faultKindOf(R.ANSWER_NOT_SENT()), "refused", "the hub's unnamed refusal: no Retry");
  assert.equal(R.faultKindOf("This ask is for someone else."), "refused");
  assert.equal(R.refusalWords("network down"), R.NO_CONNECTION());
});

test("reading an ask: its kind by the parts answered and their values; in part, every part listed", () => {
  const ask = { id: "a1", title: "Ship", thread: "t1", project: "p1" };
  const part = (kind, more = {}) => ({ id: kind, spec: { kind, ...more } });
  const ctx = { approve: true, threadTitle: "Release", projectName: "Pill" };
  assert.equal(A.aboutAsk(ask, [{ part: part("approve"), value: { kind: "yes" } }], ctx).kind, "approval");
  const choice = A.aboutAsk(ask, [{ part: { id: "c", spec: { kind: "choice", options: [{ id: "w", label: "Weekly" }, { id: "d", label: "Daily" }] } }, value: { kind: "chosen", options: ["w"] } }], ctx);
  assert.deepEqual([choice.kind, choice.choiceLabel], ["choice", "Weekly"]);
  const draft = A.aboutAsk(ask, [{ part: part("draft", { recipient: "Moni", channel: "whatsapp" }), value: { kind: "yes" } }], ctx);
  assert.deepEqual([draft.kind, draft.recipient, draft.channelName, draft.recallable], ["draft", "Moni", "WhatsApp", false]);
  const notes = A.aboutAsk(ask, [{ part: part("page"), value: { kind: "no" } }], { ...ctx, approve: false, noteCount: 2 });
  assert.deepEqual([notes.kind, notes.noteCount], ["notes", 2]);
  const secret = A.aboutAsk(ask, [{ part: part("secret", { name: "API_KEY" }), value: { kind: "secret", saved: "API_KEY" } }], { ...ctx, secretScope: "Workspace" });
  assert.deepEqual([secret.kind, secret.secretName, secret.secretScope], ["secret", "API_KEY", "Workspace"]);
  assert.ok(!JSON.stringify(secret).includes("value\":\"sk_"), "never a secret's value");
  const files = A.aboutAsk(ask, [{ part: part("file"), value: { kind: "files", files: [{}, {}] } }], ctx);
  assert.deepEqual([files.kind, files.fileCount], ["files", 2]);
  const partial = A.aboutAsk(ask, [{ part: part("approve"), value: { kind: "yes" } }], { ...ctx, parts: [{ label: "A", done: true, required: true }, { label: "B", done: false, required: true }] });
  assert.equal(partial.kind, "partial");
  assert.deepEqual(partial.parts, [{ label: "A", done: true }, { label: "B", done: false }]);
  // An optional part left open is not "in part".
  assert.equal(A.aboutAsk(ask, [{ part: part("approve"), value: { kind: "yes" } }], { ...ctx, parts: [{ label: "A", done: true, required: true }, { label: "B", done: false, required: false }] }).kind, "approval");
});

test("wired: UndoToast plans each draw where the member is, ⌘Z on Undo, Retry for an offline Undo; notices go Option C", () => {
  const undo = read("asks/UndoToast.tsx");
  assert.match(undo, /planAskToast\(\{ text: t\.text, about: t\.about,[^)]*\}, hereNow\(\)\)/);
  assert.match(undo, /case "undo":\s*return \{ \.\.\.base, undo: true, keepOpen: true/);
  assert.match(undo, /retry: fault === "offline" \? \(unreached\.length \? unreached : failed\) : undefined/);
  assert.match(undo, /ring: plan\.ring,\s*parts: plan\.parts,/);
  const view = read("asks/AskView.tsx");
  assert.match(view, /parts: laidOut\(\)\.map\(\(p\) => \(\{ label: bundled\.labelOf\(p\)\?\.text \?\? headingOf\(p\), done: !!p\.answer \|\| sent\.has\(pid\(p\)\), required: p\.required !== false \}\)\)/);
  assert.match(view, /onKept=\{\(name\) => after\(/, "a secret saved says so");
  const dismiss = read("asks/DismissAsk.tsx");
  assert.match(dismiss, /dismissed: true \}, about\)/);
  assert.match(dismiss, /tone: "fault", fault: faultKindOf\(text\) \}, about\)/);
  const notices = read("asks/noticeDismiss.ts");
  assert.match(notices, /`Dismissed “\$\{one\.title\}”`/);
  assert.match(notices, /andMore\(first, b\.ids\.length - 1\)/);
  assert.match(notices, /label: b\.ids\.length === 1 \? "Undo" : "Undo all",\s*undo: true,/);
  assert.match(notices, /toast\(\{ text: NOTICE_NOT_DISMISSED\(\), tone: "fault" \}\)/);
});

test("P2-1: an Undo the hub refused is said as a refusal, in plain words, with no Retry; offline only when unreached", () => {
  assert.equal(R.takeBackWords("the answer has been used"), R.ALREADY_USED());
  assert.equal(R.takeBackWords("the answer has been used: it closed an item"), "This answer was already acted on, so it can't be taken back.");
  assert.equal(R.takeBackWords("that part has no answer"), R.NOTHING_TO_TAKE_BACK());
  assert.equal(R.takeBackWords("the thread that asked was removed"), R.ASKER_GONE());
  assert.equal(R.takeBackWords("connection lost"), R.NO_CONNECTION());
  for (const w of [R.ALREADY_USED(), R.NOTHING_TO_TAKE_BACK(), R.ASKER_GONE()]) assert.equal(R.faultKindOf(w), "refused", w);
  const used = A.planAskToast({ text: R.ALREADY_USED(), about: [{ ...where, title: "Deploy", approve: true }], taken: 0, tone: "fault", fault: "refused" }, away);
  assert.ok(!used.actions.some((a) => a.kind === "retry"), "no Retry");
  assert.equal(used.summary, undefined, "no connection Details");
  const undo = read("asks/UndoToast.tsx");
  assert.match(undo, /\} catch \{\s*unreached\.unshift\(a\);\s*failed\.unshift\(a\);/, "offline by the path: the send threw");
  assert.match(undo, /const fault = unreached\.length \|\| refused === NO_CONNECTION\(\) \? "offline" : faultKindOf\(refused\);/);
  assert.match(undo, /refused \|\|= takeBackWords\(res\.reason\);/);
});

test("M10-M12: Undo all when some answer can be taken back, taking back those alone; a declined draft reads Declined; private is no secret", () => {
  const sent = { title: "Reply to Moni", approve: true, ask: "a1", kind: "draft", recallable: false };
  const deploy = { title: "Deploy", approve: true, ask: "a2", kind: "approval" };
  // Every answer a message already out: nothing to take back, no Undo all.
  assert.deepEqual(labels(A.planAskToast({ text: "", about: [sent, { ...sent, ask: "a9", title: "Reply to Abd" }], taken: 2 }, away)), [], "all sent: no Undo all");
  // Mixed: Undo all is offered, and takes back the approval alone.
  assert.deepEqual(labels(A.planAskToast({ text: "", about: [sent, deploy], taken: 2 }, away)), ["Undo all^"], "mixed: Undo all");
  const taken = [{ ask: "a1", part: "p1" }, { ask: "a2", part: "p1" }, { ask: "a2", part: "p2" }];
  assert.deepEqual(A.recallableTaken(taken, [sent, deploy]), [{ ask: "a2", part: "p1" }, { ask: "a2", part: "p2" }], "never the sent draft");
  assert.deepEqual(A.recallableTaken(taken, undefined), taken, "nothing said of them: all");
  assert.match(read("asks/UndoToast.tsx"), /run: \(\) => undo\(t, recallableTaken\(t\.taken, t\.about\)\)/);
  assert.equal(A.toastText([{ title: "Reply to Moni", approve: false, kind: "draft" }]), "Declined “Reply to Moni”");
  const ask = { id: "a", title: "Key", thread: "t", project: "p" };
  const priv = A.aboutAsk(ask, [{ part: { id: "x", spec: { kind: "private", name: "TOKEN" } }, value: { kind: "text", text: "v" } }], { approve: true });
  assert.notEqual(priv.kind, "secret");
  assert.equal(priv.secretName, undefined);
});

test("M1: the ask's project comes from its thread when it names none, so Open thread never lands at Home by mistake", () => {
  const a = A.aboutAsk({ id: "a", title: "T", thread: "t1", project: "" }, [], { approve: true, project: "prj_9", projectName: "Pill" });
  assert.equal(a.project, "prj_9");
  const p = A.planAskToast({ text: "", about: [{ ...a, kind: "approval" }], taken: 1 }, away);
  assert.equal(p.actions[0].project, "prj_9");
  assert.equal(A.aboutAsk({ id: "a", title: "T", project: "prj_1" }, [], { approve: true }).project, "prj_1", "left out: its own");
  const d = read("asks/DismissAsk.tsx");
  assert.match(d, /const project = str\(a\.project\) \|\| str\(x\?\.project\) \|\| null;/);
  assert.match(d, /projectName: project \? str\(the\(\)\.row\("project", project\)\?\.name\) \|\| undefined : "Home",/);
  assert.match(read("asks/NoticeView.tsx"), /dismissNotice\(props\.id, n \? noticeAboutNamed\(n, noticeThreadRow\(\)\) : undefined\);/);
  assert.match(read("asks/noticeDismiss.ts"), /for \(const id of b\.ids\) known\.delete\(id\), refusals\.delete\(id\);\s*backInList\(b\.ids\);/, "M13: Undo forgets them");
  assert.match(read("asks/SecretPart.tsx"), /if \(!str\(v\.saved\)\) props\.onKept\?\.\(name\);/, "M15: a saved one only picked says nothing");
});

test("M5/M6/M7: settle and snooze say so at once (OPT-1; a refusal turns the same toast to a fault), each run its own Undo; a grant's Undo needs what was read", () => {
  const s = read("shell/settle.tsx");
  // Said before the hub answers, never after awaiting it. A settle joins the open settle toast's run at once (Option C,
  // #20442: `joinSaid`), the run said (`sayRun`) before its answers are awaited; a refusal takes the thread out again,
  // and a run left with none turns the same toast to the fault.
  assert.match(s, /export function settleSaid\(thread: string, name\?: string\): void \{\s*joinSaid\(\[settledThread\(thread, name\)\], \[took\(settle\(thread\)\)\]\);/);
  assert.match(s, /r\.batch = r\.batch \|\| r\.items\.length > 1;\s*sayRun\(r\);\s*void Promise\.all\(sent\)\.then\(/, "said before the answers");
  assert.match(s, /if \(r\.undone\) return;/, "a settle run taken back says nothing of a late refusal");
  assert.match(s, /return void toast\(\{ id: r\.id, text: what, subtitle: "Try again\.", tone: "fault", actions: \[\], details: undefined \}\);/, "the same toast turned to the fault");
  assert.match(s, /sayRefused\(run, id, fault\);/, "a snooze's refusal turns its toast to the fault");
  assert.doesNotMatch(s, /await c\.answer\)\.ok;\s*\} catch \{\s*return false;\s*\}\s*\}\s*[\s\S]*void took\(settle\(thread\)\)\.then/, "no toast waits for the answer");
  assert.match(s, /if \(run\.undone\) return;/, "a run taken back says nothing of a late refusal");
  assert.match(s, /const id = `settle:many:\$\{\+\+runs\}`;/, "a second run never takes the first's Undo");
  assert.match(s, /`snooze:many:\$\{\+\+runs\}`/);
  assert.match(s, /async function undoRun\([\s\S]*?moved\[i\] && !undone\[i\][\s\S]*?tone: "fault"/, "an Undo refused says so, never for one whose settle was refused");
  assert.match(s, /async function undoSettled\([\s\S]*?r\.undone = true;[\s\S]*?moved\[i\] && !undone\[i\][\s\S]*?tone: "fault"/, "a settle run's Undo all: the same rule");
  const r = read("settings/integrations/AccessRequestCard.tsx");
  assert.match(r, /\.\.\.\(undoable \? \[\{ label: "Undo", undo: true, run: undo \}\] : \[\]\),/);
  assert.equal(r.match(/grantUndoable\(/g).length, 2, "one rule for whether it has an Undo (ask-triage-speed.test.mjs)");
  assert.match(r, /const policyKnown = \(\) => rows\.policiesLoaded\(\) && rows\.profilesLoaded\(\);/);
  assert.match(read("settings/integrations/rows.ts"), /policiesLoaded: a\.loaded,/);
});

test("M8: the last failures say so as faults", () => {
  assert.match(read("settings/integrations/Profile.tsx"), /toast\(\{ text: plainWords\(a\.reason, "Not saved"\) \|\| "Not saved", tone: "fault" \}\)/);
  assert.match(read("settings/integrations/Detail.tsx"), /toast\(\{ text: plainWords\(why\.trim\(\), "Not tested"\) \|\| "Not tested", tone: "fault" \}\)/);
  assert.match(read("settings/integrations/ThreadSuggestCard.tsx"), /toast\(\{ text: "Not sent to the agent", tone: "fault" \}\)/);
  assert.match(read("asks/AskPin.tsx"), /toast\(\{ text: err instanceof Error \? err\.message : String\(err\), tone: "fault" \}\)/);
});

test("Review 2 minors: an unreached Undo says no connection and retries only what never reached the hub; Undo's own fallback words", () => {
  assert.equal(R.takeBackWords("something odd"), R.UNDO_FAILED(), "never an answer's not sent");
  assert.equal(R.UNDO_FAILED(), "Couldn't undo that answer.");
  assert.equal(R.takeBackWords("timed out"), R.NO_CONNECTION());
  const undo = read("asks/UndoToast.tsx");
  assert.match(undo, /if \(unreached\.length\) refused = NO_CONNECTION\(\);/);
  assert.match(undo, /retry: fault === "offline" \? \(unreached\.length \? unreached : failed\) : undefined/);
  const settle = read("shell/settle.tsx");
  assert.match(settle, /const threadsWord = \(n: number\): string => \(n === 1 \? "1 thread" : `\$\{n\} threads`\);/);
  assert.match(settle, /what \? `Couldn't undo: \$\{what\}` : "Couldn't undo that"/, "no empty colon");
  assert.ok(!/\$\{missed\} could not|\$\{done\.length\} threads/.test(settle), "1 thread, never 1 threads");
});

test("P2-1 (#19888): an approved routine proposal is made and on at once, so its toast offers no Undo; declined, it is taken back", () => {
  // A routine proposal, as the hub raises it (`routine.propose`): a `change` part whose `of` is the routine itself.
  const routine = { name: "Sort the downloads", scope: { kind: "workspace" }, when: { kind: "manual" }, does: { kind: "script", script: { kind: "inline", interpreter: "/bin/bash", content: "echo hi" } } };
  const proposal = { id: "a_r", title: "A new routine: Sort the downloads", thread: "t_r", project: null };
  const part = { id: "p1", spec: { kind: "change", of: { kind: "routine", routine } } };
  const ctx = { approve: true, threadTitle: "Downloads helper", projectName: "Home" };
  // (a) Approved: not recallable, and the toast keeps Open thread and View but has no Undo.
  const made = A.aboutAsk(proposal, [{ part, value: { kind: "yes" } }], ctx);
  assert.deepEqual([made.kind, made.recallable], ["approval", false]);
  assert.deepEqual(labels(A.planAskToast({ text: "", about: [made], taken: 1 }, away)), ["Open thread*", "View~"], "no Undo after a routine is made");
  // A tick that sends no value of its own reads as the yes it is.
  assert.equal(A.aboutAsk(proposal, [{ part }], ctx).recallable, false);
  // (b) Declined: nothing was made, so its Undo stays.
  const no = A.aboutAsk(proposal, [{ part, value: { kind: "no" } }], { ...ctx, approve: false });
  assert.notEqual(no.recallable, false);
  assert.deepEqual(labels(A.planAskToast({ text: "", about: [no], taken: 1 }, away)), ["Open thread*", "View~", "Undo^"]);
  // Any other change keeps its Undo.
  const other = A.aboutAsk({ id: "a_c", title: "Change a role" }, [{ part: { id: "p1", spec: { kind: "change", of: { kind: "role" } } }, value: { kind: "yes" } }], ctx);
  assert.notEqual(other.recallable, false);
  // (c) A batch of an ordinary approval and an approved routine: Undo all is offered, and takes back the approval alone.
  const deploy = { title: "Deploy", approve: true, ask: "a_d", kind: "approval" };
  assert.deepEqual(labels(A.planAskToast({ text: "", about: [deploy, made], taken: 2 }, away)), ["Undo all^"]);
  const taken = [{ ask: "a_d", part: "p1" }, { ask: "a_r", part: "p1" }];
  assert.deepEqual(A.recallableTaken(taken, [deploy, made]), [{ ask: "a_d", part: "p1" }], "never the routine made");
});
