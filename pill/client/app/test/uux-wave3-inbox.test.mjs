// Unified Web UX, Wave U3-Inbox (UNIFIED_SPEC 7.4 and section 9, slices N2 to N4): the ask stylesheets on the `--u-*`
// tokens, the row on one grid with the notices beside the asks, no ask from a channel anywhere, and the script approval
// card, whose programs can be read word for word and whose "Approve and turn on" is on from the start. The pure rules are run
// here (`asks/sweepApprove`, `asks/rowAnswer`, `kit/say`); what only a page shows is checked in the source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));

const S = await load("asks/sweepApprove");
const R = await load("asks/rowAnswer");
const K = await load("kit/say");
const F = await load("asks/refusal");

// ---- A routine proposal, as the hub raises it (`reduce/routine.rs`, `propose`) ----

const SCRIPT = Array.from({ length: 84 }, (_, i) => `echo line ${i + 1}`).join("\n");
const routine = (over = {}) => ({
  name: "Sort the downloads",
  scope: { kind: "workspace" },
  when: { kind: "watch", script: { kind: "argv", program: "/usr/bin/fswatch", args: ["-0", "~/Downloads"] }, runs_on: { kind: "node", node: "nod_studio" }, debounce_ms: 5000 },
  gate: { script: { kind: "inline", interpreter: "/bin/sh", content: "test -s \"$1\" && echo go\n" }, runs_on: { kind: "node", node: "nod_studio" }, env_keys: ["GITHUB_TOKEN"] },
  does: { kind: "script", script: { kind: "inline", interpreter: "/bin/bash", content: SCRIPT }, runs_on: { kind: "node", node: "nod_studio" }, on_error: { prompt: "It failed: look." } },
  settings: { ends: { kind: "never" }, limits: { per_day: 24 } },
  ...over,
});
const proposal = (r = routine()) => ({
  id: "ask_s",
  title: "A new routine: Sort the downloads",
  parts: [{ id: "p1", spec: { kind: "change", of: { kind: "routine", routine: r }, before: "", after: "…" }, required: true }],
});
const ordinary = { id: "ask_o", parts: [{ id: "p1", spec: { kind: "approve" } }] };
const places = { node: (id) => ({ nod_studio: "Sam’s Mac Studio", nod_box: "Build box" })[id], place: (id) => ({ plc_home: "Home" })[id], project: "Atlas" };
const none = () => ({});

test("N4: a proposed routine's programs are read in the order they run, word for word", () => {
  const ps = S.programsOf(routine());
  assert.deepEqual(
    ps.map((p) => p.slot),
    ["watcher", "check", "script"],
  );
  // A program with no shell: its path and each argument on its own line, never joined into a shell line.
  assert.equal(ps[0].text, "/usr/bin/fswatch\n-0\n~/Downloads");
  assert.deepEqual(ps[0].argv, { program: "/usr/bin/fswatch", args: ["-0", "~/Downloads"], cwd: null });
  assert.equal(ps[2].text, SCRIPT, "the script exactly as proposed");
  assert.equal(ps[2].lines, 84);
  assert.equal(ps[1].lines, 1, "a trailing newline is not a line");
  assert.deepEqual(ps[1].envKeys, ["GITHUB_TOKEN"]);
  assert.equal(ps[1].mode, "output");
  // A routine that runs no program is no script approval.
  assert.deepEqual(S.programsOf({ when: { kind: "every", interval: 60000 }, does: { kind: "turn", text: "hi" } }), []);
  assert.equal(S.scriptApproval({ parts: [{ id: "p", spec: { kind: "change", of: { kind: "routine", routine: { when: { kind: "manual" }, does: { kind: "turn", text: "x" } } } } }] }), null);
  assert.equal(S.scriptApproval(ordinary), null);
  // Answered, it is no longer asked.
  const done = proposal();
  done.parts[0].answer = { value: { kind: "yes" } };
  assert.equal(S.scriptApproval(done), null);
});

test("N4: the row ticks a script approval on its own; a sweep or a range never takes it", () => {
  const r = R.rowAnswer(proposal(), none, () => 0, () => 0, places);
  assert.equal(r.ok, true, "a single row's tick approves it: reading the script is never required");
  assert.deepEqual(r.says, ["Create routine"]);
  assert.equal(r.label, "Create routine");
  assert.equal(r.own, "");
  assert.deepEqual(r.parts.map((p) => p.step.value), [{ kind: "yes" }]);
  // The member's own yes held for it ticks the same.
  assert.equal(R.rowAnswer(proposal(), () => ({ picked: ["yes"] }), () => 0, () => 0, places).ok, true);
  assert.ok(!("scriptRowWords" in R), "no \"Read the script to answer\" row words");
  // Where the programs run is still said in words (the card's group label).
  assert.equal(R.programsWhere(S.programsOf(routine()), places), "3 programs on Sam’s Mac Studio");
  const two = routine({ does: { ...routine().does, runs_on: { kind: "node", node: "nod_box" } } });
  assert.equal(R.programsWhere(S.programsOf(two), places), "3 programs on 2 machines");
  const anyMac = routine({ when: { kind: "every", interval: 60000 }, gate: undefined, does: { ...routine().does, runs_on: { kind: "kind", node_kind: "mac" } } });
  assert.equal(R.programsWhere(S.programsOf(anyMac), places), "1 program on any Mac");
  // Many at once never takes it ("One at a time"): a sweep or a Shift+click range passes over it; alone it is taken.
  assert.equal(S.neverSwept(proposal()), true);
  assert.equal(S.neverSwept(ordinary), false);
  const asks = { ask_s: proposal(), ask_o: ordinary, ask_p: { ...ordinary, id: "ask_p" } };
  const risky = (id) => S.neverSwept(asks[id]);
  assert.deepEqual(S.bulkSafe(["ask_o", "ask_s", "ask_p"], risky), ["ask_o", "ask_p"], "a sweep skips the script approval");
  assert.deepEqual(S.bulkSafe(["ask_s"], risky), ["ask_s"], "one row alone is answered");
  // An ordinary ask still answers from its row as shipped.
  assert.equal(R.rowAnswer(ordinary, none).ok, true);
});

test("N4: the list's tick and A take a script approval alone; the sweep's guard keeps it out of many", () => {
  const needs = read("asks/NeedsYou.tsx");
  // The Inbox's one sweep (`inboxSweep.ts`) is told which rows a tick answers, and which it never takes with others.
  const from = needs.indexOf("const sweep = createInboxSweep({");
  const tickable = needs.slice(needs.indexOf("tickable: (key) =>", from), needs.indexOf("risky: (key) =>", from));
  assert.ok(tickable.length > 0 && !tickable.includes("neverSwept"), "a single row's tick is not held back");
  assert.match(needs, /risky: \(key\) => \{\s*const a = askAt\(\)\.get\(key\);\s*return !!a && \(outsideOrDeleting\(a\) \|\| neverSwept\(a\)\);/, "risky: a sweep or a range skips it");
  assert.ok(!/if \(a && neverSwept\(a\)\)/.test(needs), "A no longer opens it to be read");
});

test("N4: where a program runs, in words", () => {
  const w = (on) => R.runsOnWords(on, places).words;
  assert.equal(w({ kind: "node", node: "nod_studio" }), "Sam’s Mac Studio");
  assert.equal(w({ kind: "node", node: "nod_gone" }), "A machine that is no longer here");
  assert.equal(w({ kind: "kind", node_kind: "mac" }), "Any Mac");
  assert.equal(w({ kind: "kind", node_kind: "linux" }), "Any Linux machine");
  assert.equal(w({ kind: "place", place: "plc_home" }), "Any machine at Home");
  assert.equal(w({ kind: "project_default" }), "Any machine that serves Atlas");
  assert.equal(R.runsOnWords(undefined, {}).words, "Any machine that serves the workspace");
  // A machine's own name keeps its case in the middle of a sentence; anything else starts small.
  assert.equal(R.midSentence(R.runsOnWords({ kind: "node", node: "nod_studio" }, places)), "Sam’s Mac Studio");
  assert.equal(R.midSentence(R.runsOnWords({ kind: "kind", node_kind: "mac" }, places)), "any Mac");
});

test("N4: no reading rule: Approve is on from the start, and a changed proposal is a new card", () => {
  const ps = S.programsOf(routine());
  for (const gone of ["readingReason", "endOnScreen"]) assert.ok(!(gone in S), `${gone} is gone`);
  // A proposal whose programs change is drawn afresh.
  const changed = S.programsOf(routine({ does: { ...routine().does, script: { kind: "inline", interpreter: "/bin/bash", content: `${SCRIPT}\nrm -rf ~` } } }));
  assert.notEqual(S.programsKey(changed), S.programsKey(ps));
  assert.equal(S.programsKey(S.programsOf(routine())), S.programsKey(ps));
});

test("N4: the card and its bar, as the open ask draws them", () => {
  const view = read("asks/AskView.tsx");
  const blocks = read("asks/ReviewBlocks.tsx");
  for (const words of ["Approve and turn on", "Decline", "Add a comment", "Approve makes the routine and turns it on. Decline tells", "no, and it is not offered in that thread again."]) assert.ok(view.includes(words), words);
  const bar0 = view.slice(view.indexOf('class="akb akv-scb"'), view.indexOf("<AnswerBar"));
  assert.match(bar0, /disabled=\{busy\(\) \|\| dictating\(\)\}\s+onClick=\{\(e\) => void submit\(e, "yes"\)\}\s*>\s*Approve and turn on/, "on from the start: only off while sending, or while its comment is spoken (#32206)");
  assert.ok(!bar0.includes("aria-disabled") && !bar0.includes("akv-scr"), "no reading gate, no reason line");
  assert.match(view, /return refused\(\) \|\| \(pid \? str\(heldOf\(props\.id, pid\)\.why\) : ""\)/, "the bar reads the refusal as answered() kept it");
  assert.match(bar0, /<Show when=\{scriptWhy\(\)\}>\s*<p class="akq-er" role="alert">/, "G14's refusal is still said over the buttons");
  for (const gone of ["readingReason", "notRead", "readKey", "setRead"]) assert.ok(!view.includes(gone), gone);
  for (const words of ["Watcher", "Check", "Script", "If the script fails", "In short", "Runs on", "Can read", "Waits", "Stops after", "Folder", "Starts", "Check first", "Does", "Limit", "Names only, never values", "No secrets", "It wakes nobody.", "It wakes a new thread with these words:", "It wakes its thread with these words:"]) assert.ok(blocks.includes(words), words);
  assert.ok(blocks.includes('from "../kit/Code"'), "built on the kit's code block (K1)");
  assert.ok(/numbered/.test(blocks), "numbered lines");
  assert.match(blocks, /copyLabel=\{`Copy the \$\{slotSaid\(programName\(p\(\)\)\)\}`\}/, "with Copy");
  for (const gone of ["onRead", "endOnScreen", "rootMargin: margin", "new ResizeObserver(again)", "akv-prog-end", "readingReason"]) assert.ok(!blocks.includes(gone), gone);
  // Never offered on a script approval: "Always", "Answer in words".
  const bar = view.slice(view.indexOf('class="akb akv-scb"'), view.indexOf("<AnswerBar"));
  assert.ok(bar.length > 0 && !bar.includes("Always") && !bar.includes("Answer in words"));
});

test("N3: no ask from a channel is listed, counted, stepped to or swept", () => {
  // One pure guard, kept in focusQueue.ts and re-exported here (Wave N11 follow-up M7).
  const origin = read("asks/AskOrigin.tsx");
  assert.match(origin, /export \{ fromChannel \} from "\.\/focusQueue";/);
  const fq = read("asks/focusQueue.ts");
  assert.match(fq, /export function fromChannel/);
  assert.match(fq, /origin\.kind === "channel"/);
  const needs = read("asks/NeedsYou.tsx");
  assert.match(needs, /listed\(m\.asks\(\)\)/, "the list and its count");
  assert.match(needs, /listed\(m\.asksAway\(\)\.snoozed\)/, "Snoozed");
  assert.match(needs, /listed\(m\.asksAway\(\)\.settled\)/, "Settled");
  // The order and its 3 of 10: what an open ask steps through is the queue's own (`waitingQueueIds`).
  assert.match(read("asks/AskView.tsx"), /inboxOrder\(m, /);
  assert.match(read("asks/inboxOrder.ts"), /waitingQueueIds\(m\.asks\(\), m\.askThreads\(\), /);
  assert.match(read("asks/reviewQueue.ts"), /const listed = asks\.filter\(\(a\) => !fromChannel\(askThreads\.get\(str\(a\.thread\)\)\)\);/, "the order and its 3 of 10");
  // No channel's name is printed anywhere in the Inbox.
  for (const f of ["asks/NeedsYou.tsx", "asks/AskOrigin.tsx"]) assert.ok(!/on_channel|\.channel\)/.test(read(f).replace(/\/\/.*$/gm, "")), f);
});

test("N3: no filter bar above the list, its groups and the keys on the open ask", () => {
  const needs = read("asks/NeedsYou.tsx") + read("asks/noticeDismiss.ts");
  // The top filter bar is gone (owner, 15 Dec 2026): no All / Notices / Blocking / Non-blocking chips, no project pick.
  assert.ok(!needs.includes('class="nfr"'), "no filter bar");
  assert.ok(!needs.includes("ProjectFilter"), "no project pick");
  assert.ok(!needs.includes("All projects"), "no All projects");
  assert.match(needs, /^\s+Notices$/m, "the Notices group's head");
  assert.ok(needs.includes("Clear all"), "Clear all");
  // A notice's words are read whole in its sheet, with Open thread (owner, 16 Dec 2026): nothing folds in the list.
  assert.ok(read("asks/NoticeDetailSheet.tsx").includes("Open thread"), "Open thread");
  for (const words of ["Show all", "Show less"]) assert.ok(!needs.includes(words), `no ${words} in the list`);
  assert.ok(!needs.includes("<kbd>"), "no key hint on the list");
  assert.ok(needs.includes('send("notice.dismiss"'), "a notice is dismissed on the wire");
  assert.match(read("asks/AskView.tsx"), /<ReviewQueueKeys root=/, "the keys on the open ask, in a Quick review or not");
  const keys = read("asks/ReviewQueueBar.tsx");
  assert.ok(keys.includes('<kbd>←</kbd> <kbd>→</kbd>{" "}Move') && keys.includes("<kbd>Enter</kbd> {w()}"), "Move, and what Enter answers");
  // A group shows five rows and "Show N more", never hiding a single row: a group of six shows whole.
  assert.deepEqual(K.folded(6, false, 5, 2), { shown: 6, hidden: 0 });
  assert.deepEqual(K.folded(7, false, 5, 2), { shown: 5, hidden: 2 });
  assert.deepEqual(K.folded(7, true, 5, 2), { shown: 7, hidden: 0 });
  assert.ok(needs.includes("{`Show ${fold().hidden} more`}"));
  // Tick and Snooze are kit icon buttons at --u-tap; the tick keeps its shipped class and its hold.
  assert.ok(needs.includes('class="u-ib ib apr"') && needs.includes('data-hold=""'));
  const css = read("design/asks-focus.css");
  assert.match(css, /@container um-needs \(min-width:900px\)/, "one line from 900px of pane");
  assert.match(css, /minmax\(240px,1fr\)/, "the title gives way first, down to 240px");
  assert.match(css, /-webkit-line-clamp:2/, "the phone's title takes two lines at most");
  assert.match(css, /width:var\(--u-tap\);height:var\(--u-tap\)/, "targets at --u-tap");
});

test("N3: a notice is anyone's but the hub's alerts, named by its first words", () => {
  assert.equal(R.listedNotice({ from: { kind: "thread", thread: "thr_1" }, text: "x" }), true);
  assert.equal(R.listedNotice({ from: { kind: "routine", routine: "rou_1" }, text: "x" }), true);
  assert.equal(R.listedNotice({ from: { kind: "hub" }, text: "x" }), false, "the hub's own alerts stay out");
  assert.equal(R.listedNotice({ from: { kind: "hub" }, text: "x", for_member: true }), true, "the hub's notices for the member are listed");
  assert.equal(R.listedNotice({ from: { kind: "hub" }, text: "x", for_member: true, past: true }), false);
  assert.equal(R.listedNotice({ from: { kind: "member", member: "mem_1" }, text: "x" }), true, "a member's notice is listed");
  assert.equal(R.listedNotice({ from: { kind: "outside", name: "ci" }, text: "x" }), true, "an outside caller's notice is listed");
  assert.equal(R.listedNotice({ from: { kind: "thread", thread: "thr_1" }, text: "x", past: true }), false);
  assert.equal(R.noticeLead({ text: "**Changelog** for 4.2 is [published](https://x.y) now, with notes" }), "Changelog for 4.2 is published now,…");
  assert.equal(R.noticeLead({ text: "Done." }), "Done.");
});

test("N2: the ask stylesheets read the unified tokens, and keep their selectors", () => {
  const files = ["design/ask.css", "design/asks-blocks.css", "design/asks-focus.css", "design/asks-fixes.css", "design/asks-pages.css", "asks/ask-view.css", "asks/ask-origin.css"];
  const legacy = /var\(--(text|text-2|t-ui|t-name|t-read|t-title|t-code|t-time|control|control-g|panel|line|ground|fault|button|on-button|scrim|shade|pd-sans|pd-mono)\)/;
  for (const f of files) {
    const css = read(f);
    assert.ok(!legacy.test(css), `${f}: ${css.match(legacy)?.[0]}`);
    assert.ok(/var\(--u-/.test(css), `${f} reads --u-* tokens`);
  }
  // No row moves by animation: no transition on a row's position.
  const focus = read("design/asks-focus.css");
  assert.ok(!/li\.akr[^{]*\{[^}]*transition/.test(focus));
  // The shipped selectors the tests and the list's guards read stay.
  for (const sel of [".akrl", ".apr", ".akr-no", ".akr-a1", ".akv-sp", ".akb"]) assert.ok(focus.includes(sel), sel);
});

test("P1-1: a G14 refusal is told apart before it is put in plain words, on the path an answer takes", async () => {
  assert.equal(F.ROUTINE_CHANGED(), "This routine changed since it was asked. Read it again.");
  for (const raw of [
    "the routine's programs changed since it was asked: read it again",
    "refused: the SHA-256 of the programs is not the proposal's",
    "sha256 mismatch for the proposed programs",
    "the programs are no longer what was shown",
  ])
    assert.equal(F.refusalWords(raw), F.ROUTINE_CHANGED(), raw);
  // Other refusals keep their own words: nothing else reads as G14.
  assert.equal(F.refusalWords("timed out"), "Not sent: no connection to the hub. Try again.");
  assert.equal(F.refusalWords("the ask is already answered"), "This was already answered.");
  assert.equal(F.refusalWords("something else went wrong"), "Your answer was not sent. Try again.");
  assert.equal(F.isRoutineChangedRefusal("a change to the role"), false);
  // Scoped to a routine and its programs: the same words about anything else are not G14.
  assert.equal(F.isRoutineChangedRefusal("the page changed: read it again"), false);
  assert.equal(F.isRoutineChangedRefusal("the file's sha256 does not match"), false);
  assert.notEqual(F.refusalWords("the page changed: read it again"), F.ROUTINE_CHANGED());
  // The real path: `answered()` (AskCard.tsx) keeps `refusalWords(reason)` with what the part holds (`held.ts`), and the
  // script bar reads it from there.
  const [H, W] = await loadMany(["asks/held", "asks/refusal"], { "../sync": 'const the = () => { throw new Error("no engine in a unit test"); };' });
  H.hold("ask_s", "p1", { why: W.refusalWords("refused: the SHA-256 of the programs is not the proposal's") });
  assert.equal(H.heldOf("ask_s", "p1").why, W.ROUTINE_CHANGED());
});

test("Fix round: a program's block is the hub's alone", () => {
  const sha = "a".repeat(64);
  assert.equal(S.programTitle(`Script (/bin/bash, sha256 ${sha})`), "script");
  assert.equal(S.programTitle(`Watcher (no shell)`), "watcher");
  assert.equal(S.programTitle(`Gate (no shell, in /tmp/x)`), "check");
  assert.equal(S.programTitle(`Script (/bin/sh, sha256 ${sha}), unchanged`), "script");
  // An agent's own code block named "Script" is drawn as any code block.
  assert.equal(S.programTitle("Script"), null);
  assert.equal(S.programTitle("Script to deploy"), null);
  assert.equal(S.programTitle("Gate (bash)"), null);
  // Everything the card says of a program is in its key: a changed folder or check is a new card.
  const a = S.programsOf(routine());
  const b = S.programsOf(routine({ gate: { ...routine().gate, mode: "exit_code" } }));
  assert.notEqual(S.programsKey(a), S.programsKey(b));
  // The same proposal in a new row is the same card: AskView keeps it by its routine, not by the row.
  assert.match(read("asks/AskView.tsx"), /JSON\.stringify\(a\.routine\) === JSON\.stringify\(b\.routine\)/);
});

test("Fix round: notices take the kit's one toast, come back when not dismissed, and are new by revision", () => {
  const needs = read("asks/NeedsYou.tsx") + read("asks/noticeDismiss.ts");
  assert.ok(needs.includes('from "../kit/Toast"') && /toast\(\{\s*id: NOTICE_TOAST,\s*text: noticeToast\(b\),[\s\S]{0,400}label: b\.ids\.length === 1 \? "Undo" : "Undo all",\s*undo: true,/.test(needs), "the kit's toast, with Undo (Option C: at the right, ⌘Z)");
  assert.ok(!/class="akt akno-t"/.test(needs), "no toast of its own");
  assert.ok(needs.includes("TOAST_ACTION_MS"));
  assert.ok(needs.includes("The notice was not dismissed. Check the connection and try again."));
  assert.match(needs, /backInList\(failed\)/, "a refused or failed dismissal brings the notice back");
  assert.match(needs, /madeAt\(n\(\)\) > props\.before\(pid\(\)\)/, "new by revision, as an ask");
  assert.match(needs, /const \{ projectOf: noticeProject, postersIn: postersHeld \} = useNoticeProject\(noticeRows\);/, "one project for a notice (asks/noticeProject.ts)");
  assert.match(needs, /project=\{props\.projectOf\(n\(\)\)\}/, "its mark reads the same");
  assert.match(needs, /<h1 class="tt" tabindex="-1">\s*Inbox\s*<\/h1>/, "the screen is the Inbox (ruling 45), its heading without a count (UX-05)");
  const css = read("design/asks-focus.css");
  assert.ok(!/\.nw>\.l1\{font/.test(css), "every title has one weight");
  assert.match(css, /grid-template-areas:"pi t t bn" ". an who at"/, "two lines under 900px of pane");
  assert.match(css, /li\.akno\{grid-template-columns:minmax\(0,1fr\) var\(--u-tap\) var\(--u-tap\)\}/, "a notice on the asks' three tracks");
  assert.match(css, /\.akno>\.akno-x\{grid-column:3;/, "Dismiss where the tick stands");
  const view = read("asks/ask-view.css");
  assert.ok(!/akv-scr\b/.test(view) && !/akv-prog-end/.test(view), "no reading-rule styles left");
  assert.ok(!/akv-scb \.btn\.pri\[aria-disabled=true\]/.test(view), "Approve is never dimmed for reading");
  assert.match(view, /\.bd \.akv-scx\{margin:0;/, "the helper line keeps its style");
  assert.ok(!/--ux-strip/.test(view));
});

test("Extra round: a notice's Undo stays live while its toast is up, and one toast stands at a time", () => {
  const needs = read("asks/NeedsYou.tsx") + read("asks/noticeDismiss.ts");
  assert.match(needs, /if \(toastUp\(b\)\) return arm\(b, 500\);/, "nothing is sent while the toast with its Undo is up");
  assert.ok(!/:hover, :focus-within/.test(needs), "not only while it is held");
  assert.match(needs, /dropToast\(\);\s*toast\(\{\s*id: NOTICE_TOAST,\s*text: noticeToast\(b\)/, "a notice's toast takes the place of an answer's");
  assert.match(needs, /const toastUp = \(b: Batch\) => batch === b && isToastOpen\(NOTICE_TOAST\);/, "up: the kit says so, by the notices' own id");
  assert.match(needs, /\(\) => currentToast\(\),[\s\S]{0,120}flushNotices\(batch\);\s*dismissToast\(NOTICE_TOAST\);/, "an answer's toast takes the place of a notice's");
  assert.ok(needs.includes(">Nothing in your Inbox<") && !needs.includes("Nothing needs you") && !needs.includes("Nothing matches"));
});

test("Stage 2: the script bar's refusal is declared once and read as answered() kept it", () => {
  const view = read("asks/AskView.tsx");
  const signal = view.indexOf('const [refused, setRefused] = createSignal("")');
  const why = view.indexOf("const scriptWhy = () => {");
  assert.ok(signal >= 0 && why >= 0, "both are there");
  assert.ok(signal < why, "the signal is declared before what reads it");
  assert.equal(view.split('const [refused, setRefused] = createSignal("")').length, 2, "declared once");
});
