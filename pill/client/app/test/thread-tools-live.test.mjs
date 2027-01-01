// A turn's work as a person watches it, against a real hub and a stand-in node that plays a turn piece by piece and
// holds it open (demo/seed.mjs `liveWork`, `liveAgent`): a run of work opens folded to its line, live or not, and
// folded again whenever the thread is opened anew; opened, every action stays on screen in order while the turn runs,
// never folded back into a lone "Thinking"; a run's line never says a failure, folded or opened, live or after:
// only the failed actions themselves do, once the run is opened (their own outline in the fault colour and Failed);
// opened, an action says why it failed apart from what it printed, what it was given, and stays open as it returns;
// a subagent of the harness's own is a line of its own from its start, moving on as it works; a thread that takes no
// messages keeps its Stop while its subagent works. And a new discussion with Hive opens clean: its pal and name, no
// description.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp, synced } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
/** A command as the member, or (`as`, a thread's id) from that thread's seat. */
const cmd = (hub, name, args, as = null) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub, ...(as ? ["--as-thread-id", as] : [])]).toString());
const rowId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;

const LIVE_ASK = "Show me live work";
const LIVE_AGENT_ASK = "Show me a subagent at work";
/**
 * The first run's line once all four of its actions are in (AN-3): what they did by kind, in the order they came, never
 * the thought, never a count of actions, never a failure. Two of the three commands failed.
 */
const FIRST_RUN = "Ran 3 commands, read a file";
/** The first run's line once a command and the read are in: at least two actions, whichever command came last. */
const GROWN = "/^Ran (tests|[2-9] commands), read a file$/";
const FIRST_REASON = "error: test transcripts::detail failed, to rerun pass `--lib`";
const LINT_REASON = "✖ 1 problem (1 error, 0 warnings)";
const step = (what) => console.log(`step: ${what}`);
const lastAgent = `[...document.querySelectorAll('.th article.ag')].at(-1)`;
/** Screenshots for a visual review, when asked for (`PILL_SHOTS=<dir>`). */
const shoot = async (app, name) => process.env.PILL_SHOTS && (await app.shot(`${process.env.PILL_SHOTS}/${name}.png`));
const lines = `[...${lastAgent}.querySelectorAll('.btw:not(.sab):not(.btw-one) .wl > .al .alt')].map((a) => a.textContent.trim())`;
const lineOf = (text) => `[...${lastAgent}.querySelectorAll('.btw:not(.sab):not(.btw-one) .wl > .al')].find((l) => l.querySelector('.alt')?.textContent === ${JSON.stringify(text)})`;
const liveRuns = (label) => `[...document.querySelectorAll('.live .arun .one')].some((e) => e.textContent === ${JSON.stringify(label)})`;
/**
 * A piece of the open thread's turn has come, by its action's label: what the live end would have drawn. While a
 * sub-agent holds the turn the live end draws nothing and the background group's line says it instead ("Waiting on 1
 * in the background"), so a command that starts then is read from the thread's window, never from the strip.
 */
const pieceCame = (thread, label) => `(__pill.the().thread(${JSON.stringify(thread)})?.pieces ?? []).some((p) => p.entry?.label === ${JSON.stringify(label)})`;
/**
 * Records every run the live strip draws from now on (`window.__liveSeen`), as it is drawn: a command the stand-in
 * holds running for 400ms (demo/seed.mjs `liveWork`) can come and go between two polls of a busy page.
 */
const watchLiveRuns = `(() => {
  window.__liveObs?.disconnect();
  const seen = (window.__liveSeen = []);
  const note = () => { for (const e of document.querySelectorAll('.live .arun .one')) if (!seen.includes(e.textContent)) seen.push(e.textContent); };
  window.__liveObs = new MutationObserver(note);
  window.__liveObs.observe(document.body, { childList: true, subtree: true, characterData: true });
  note();
  return true;
})()`;
const sawLiveRun = (label) => `(window.__liveSeen ?? []).includes(${JSON.stringify(label)})`;
const fold = `${lastAgent}?.querySelector('.btw:not(.sab):not(.btw-one) .wkh .fold')`;
/** The first run's fold as the reader sees it: open or not, its line, whether its list is drawn. */
const runState = `(() => { const a = ${lastAgent}; const f = a?.querySelector('.btw:not(.sab):not(.btw-one) .wkh .fold'); return { expanded: f?.getAttribute('aria-expanded') ?? null, line: f?.querySelector('.wkt')?.textContent ?? null, list: !!a?.querySelector('.btw:not(.sab):not(.btw-one) .wl') }; })()`;
/** The first run's line once both its failures are in (its last action, `sleep 6`, comes after the second). */
const bothFailed = `(${runState}).line === ${JSON.stringify(FIRST_RUN)}`;
/** Every run's fold in the last turn, folded or not. */
const folds = `[...${lastAgent}.querySelectorAll('.btw:not(.sab):not(.btw-one) .wkh .fold')].map((f) => f.getAttribute('aria-expanded'))`;
/** The first run's fold and its list: what the fold says it controls, and the list's own id. */
const controls = `(() => { const a = ${lastAgent}; const f = a?.querySelector('.btw:not(.sab):not(.btw-one) .wkh .fold'); return { controls: f?.getAttribute('aria-controls') ?? null, list: a?.querySelector('.btw:not(.sab):not(.btw-one) .wl')?.id ?? null, owned: !!(f?.getAttribute('aria-controls') && document.getElementById(f.getAttribute('aria-controls'))?.matches('ul.wl')) }; })()`;
/**
 * Everything on the last turn's run lines (`.wkh`) that could say a failure, and the parts of each line: a mark, a
 * banner, the words. None of it, ever: each line is its fold and its time, nothing else.
 */
const summaryNoise = `(() => {
  const a = ${lastAgent}; const rows = [...(a?.querySelectorAll('.btw:not(.sab):not(.btw-one) .wkh') ?? [])];
  return {
    rows: rows.length,
    marks: rows.reduce((n, r) => n + r.querySelectorAll('.wkf, .flt, .bad, use[href="#i-fault"]').length, 0),
    loud: a?.querySelectorAll('.wk2').length ?? 0,
    said: rows.map((r) => r.querySelector('.wkt')?.textContent ?? '').filter((t) => /fail|error/i.test(t)),
    parts: rows.map((r) => [...r.children].map((c) => (c.matches('button.fold.wk') ? 'fold' : c.matches('time.rt') ? 'rt' : c.className || c.tagName))),
  };
})()`;
/** The opened runs' action lines: how each ended, and how it says a failure if it does. */
const actionRows = `[...${lastAgent}.querySelectorAll('.btw:not(.sab):not(.btw-one) .wl > .al[data-state]')].map((l) => { const ic = l.querySelector('.alc svg.flt'); return { text: l.querySelector('.alt')?.textContent.trim(), state: l.dataset.state, icon: ic?.querySelector('use')?.getAttribute('href') ?? null, color: ic ? getComputedStyle(ic).color : null, badge: l.querySelector('.alh .as.st.bad')?.textContent ?? null, marks: l.querySelectorAll('.alh use[href="#i-fault"], .alh .bad').length }; })`;
const FAILED = ["cargo test -p hub", "npm run lint"];

/** The run's line says no failure: no mark, no banner, no words; only its fold and its time. */
async function quietLine(app, where) {
  const n = await app.run(summaryNoise);
  assert.ok(n.rows > 0, `${where}: a run's line is drawn: ${JSON.stringify(n)}`);
  assert.deepEqual({ marks: n.marks, loud: n.loud, said: n.said }, { marks: 0, loud: 0, said: [] }, `${where}: nothing on the run's line says a failure: ${JSON.stringify(n)}`);
  for (const p of n.parts) assert.deepEqual(p, ["fold", "rt"], `${where}: the run's line is its fold and its time: ${JSON.stringify(n)}`);
}

/** Opened, only the failed actions say so, each its own outline in the fault colour and Failed; the rest say nothing of it. */
async function failedOnTheirRows(app, fault, where) {
  await app.until(`(() => { const r = ${actionRows}; return ${JSON.stringify(FAILED)}.every((t) => r.some((x) => x.text === t && x.state === 'failed' && x.color === ${JSON.stringify(fault)})); })()`, 10_000);
  const rows = await app.run(actionRows);
  for (const r of rows) {
    if (FAILED.includes(r.text)) assert.deepEqual(r, { text: r.text, state: "failed", icon: "#i-fault", color: fault, badge: "Failed", marks: 2 }, `${where}: a failed action says so on its own line`);
    else assert.deepEqual([r.state === "failed", r.icon, r.badge, r.marks], [false, null, null, 0], `${where}: ${r.text} did not fail and says nothing of it: ${JSON.stringify(r)}`);
  }
  assert.ok(rows.some((r) => r.text === "Read crates/hub/src/transcripts.rs" && r.state === "done"), `${where}: a succeeded action is drawn beside them: ${JSON.stringify(rows)}`);
}

/** The run's line laid out: its time at the row's right end, apart from its words, level with their first line, in the pane. */
const lineBox = `(() => {
  const pane = document.querySelector('.th .msgs').getBoundingClientRect();
  return [...${lastAgent}.querySelectorAll('.btw:not(.sab):not(.btw-one) .wkh')].map((h) => {
    const r = h.getBoundingClientRect(); const f = h.querySelector('.fold.wk').getBoundingClientRect(); const t = h.querySelector('.rt').getBoundingClientRect();
    const end = r.right - parseFloat(getComputedStyle(h).paddingRight);
    const first = (e) => { const g = document.createRange(); g.selectNodeContents(e); return g.getClientRects()[0]; };
    // A run too short to time draws an empty time: nothing to level.
    const w = first(h.querySelector('.wkt')); const d = first(h.querySelector('.rt'));
    const gap = d ? w.bottom - d.bottom : null;
    return { timed: !!d, gap, atEnd: Math.abs(t.right - end) <= 1, apart: t.left >= f.right - 0.5, level: gap === null || Math.abs(gap) <= 0.5, inside: r.left >= pane.left - 0.5 && r.right <= pane.right + 0.5 };
  });
})()`;

async function liveThread(app, title, text = LIVE_ASK) {
  const made = await app.run(`__pill.the().send("thread.create", { project: null, title: ${JSON.stringify(title)}, harness: "claude-code" }).answer`);
  assert.equal(made.ok, true, JSON.stringify(made));
  const thread = made.output.row.id;
  await app.until(`!!__pill.the().row('thread', ${JSON.stringify(thread)})`);
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
  await app.until(`!!document.querySelector('#th-title')`, 15_000);
  await app.run(watchLiveRuns);
  const sent = await app.run(`__pill.the().send("thread.send", { thread: ${JSON.stringify(thread)}, text: ${JSON.stringify(text)} }).answer`);
  assert.equal(sent.ok, true, JSON.stringify(sent));
  return thread;
}

/** Leave the thread for another screen and open it again, as a reader does. */
async function reopen(app, thread) {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.until(`!document.querySelector('#th-title')`, 15_000);
  // Made anew, not the pane kept for coming back to (shell/keptPanes.ts), which stands as it was left.
  await app.run(`__pill.line.hubSwitched().then(() => true)`);
  await app.until(`!document.querySelector('[data-parked]')`, 5_000);
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
  await app.until(`!!document.querySelector('#th-title') && !!${fold}`, 15_000);
}

/** A real tap on the element `expr` names, as a finger gives it (Chrome focuses the button first, then presses it). */
async function tap(app, expr) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
  // Enabling touch flips `@media (pointer: coarse)`, growing touch targets and triggering sticky-bottom scroll
  // on the next frame; settle layout and center the target after coarse-pointer styles apply before measuring.
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  await app.run(`((${expr}).scrollIntoView({ block: "center" }), true)`);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  const at = await app.run(`(() => { const b = (${expr}).getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; })()`);
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}

test("live work: every action stays on screen, a run's line never says a failure, only its failed actions do", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const thread = await liveThread(app, "Live work");

    step("the run's actions gather folded to its line, its line keeping up and never saying a failure");
    // The command runs: the live strip draws it, however briefly it runs.
    await app.until(sawLiveRun("cargo test -p hub"), 45_000).catch(async (e) => {
      throw new Error(`${e.message}\nthe live strip drew: ${JSON.stringify(await app.run(`window.__liveSeen`))}`);
    });
    // It returns, failed, and the next starts: its run's line keeps up, folded, its list not drawn, no failure on it.
    await app.until(`${GROWN}.test((${runState}).line ?? '')`, 15_000);
    const folded = await app.run(runState);
    assert.equal(folded.expanded, "false", `folded by default while live: ${JSON.stringify(folded)}`);
    assert.equal(folded.list, false, `no list drawn while folded: ${JSON.stringify(folded)}`);
    assert.ok(/, read a file$/.test(folded.line ?? ""), JSON.stringify(folded));
    assert.ok(!/Thought|action|·/.test(folded.line ?? ""), `the line says what it did, by kind: ${JSON.stringify(folded)}`);
    await quietLine(app, "live, folded, one failed");
    // More come while it stays folded, a second failure among them: its line keeps up, and still says none.
    await app.until(bothFailed, 15_000);
    const grown = await app.run(runState);
    assert.deepEqual([grown.expanded, grown.list], ["false", false], `still folded as it grows: ${JSON.stringify(grown)}`);
    await quietLine(app, "live, folded, two failed");
    await shoot(app, "1440-ink-live");

    step("the reader opens the run, folds it, opens it again: the fold names the list it opens, only while it is drawn");
    assert.deepEqual(await app.run(controls), { controls: null, list: null, owned: false }, "folded: no list, nothing named");
    await app.run(`${fold}.click()`);
    await app.until(`${fold}.getAttribute('aria-expanded') === 'true' && (${lines}).includes('cargo test -p hub')`);
    const named = await app.run(controls);
    assert.ok(named.controls && named.controls === named.list && named.owned, `opened: the fold controls its list: ${JSON.stringify(named)}`);
    await app.run(`${fold}.click()`);
    await app.until(`${fold}.getAttribute('aria-expanded') === 'false' && !${lastAgent}.querySelector('.btw:not(.sab):not(.btw-one) .wl')`);
    assert.deepEqual(await app.run(controls), { controls: null, list: null, owned: false }, "folded again: nothing named");
    await app.run(`${fold}.click()`);
    await app.until(`${fold}.getAttribute('aria-expanded') === 'true' && !!${lastAgent}.querySelector('.btw:not(.sab):not(.btw-one) .wl')`);
    assert.equal((await app.run(controls)).owned, true);
    // Watched until the last command runs: it stays open, and at every look nothing seen before is gone.
    let seen = [];
    for (const end = Date.now() + 15_000; Date.now() < end; await new Promise((r) => setTimeout(r, 100))) {
      assert.equal(await app.run(`${fold}.getAttribute('aria-expanded')`), "true", "an opened run stays open as the turn streams");
      const now = await app.run(lines);
      for (const l of seen) assert.ok(now.includes(l), `"${l}" went from the screen mid-turn: ${JSON.stringify(now)}`);
      seen = now;
      // The last command has come (the subagent's last step comes just before it).
      if (await app.run(`${liveRuns("cargo build")} || ${pieceCame(thread, "cargo build")} || (${lastAgent}.querySelector('.hb.sab .hb-l')?.textContent ?? '').includes('Search for TODO')`)) break;
    }
    for (const l of ["cargo test -p hub", "Read crates/hub/src/transcripts.rs", "npm run lint", "sleep 6"]) assert.ok(seen.includes(l), `${l}: ${JSON.stringify(seen)}`);
    assert.ok(seen.some((l) => l.startsWith("Checking the build")), JSON.stringify(seen));
    assert.equal(await app.run(`!!__pill.the().row('thread', ${JSON.stringify(thread)})?.turn || __pill.the().row('thread', ${JSON.stringify(thread)})?.state === 'running'`), true, "all of it while the turn runs");
    // The run whose one line is the live strip's draws no fold of its own.
    assert.equal(await app.run(`[...${lastAgent}.querySelectorAll('.wkh .wkt')].length`), 1, "no empty fold for the run the strip draws");

    // Opened at once, while its six seconds still run (a busy page can spend them on the checks below): pressed in the
    // same look that finds it running.
    step("a line opened while it runs stays open as it returns");
    await app.until(`(() => { const l = ${lineOf("sleep 6")}; if (l?.dataset.state !== 'running') return false; l.querySelector('.alh').click(); return true; })()`);
    await app.until(`${lineOf("sleep 6")}?.querySelector('.ald-s')?.textContent === 'Running'`, 10_000);
    await app.until(`${lineOf("sleep 6")}?.dataset.state === 'done'`, 15_000);
    await app.until(`${lineOf("sleep 6")}?.querySelector('.ald-s')?.textContent === 'Done'`, 10_000);
    assert.equal(await app.run(`${lineOf("sleep 6")}.hasAttribute('data-open')`), true, "still open");

    step("opened while live: only the failed actions say so, on their own lines; the run's line still says nothing");
    await failedOnTheirRows(app, "rgb(255, 92, 108)", "live, opened, Dark");
    await quietLine(app, "live, opened");
    // Tabbing on from the fold reaches no mark of a failure: the next stop is the run's first line.
    await app.run(`${fold}.focus()`);
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    assert.equal(await app.run(`!!document.activeElement?.matches('.btw:not(.sab):not(.btw-one) .wl > .al > .alh') && !document.activeElement.closest('.wkh')`), true, "the fold's next stop is the run's first line");

    step("the subagent: a work card of its own, live, with what it does now and what failed");
    await app.until(`${lastAgent}.querySelector('.hb.sab .hb-l')?.textContent.includes('Search for TODO')`, 15_000);
    const agent = await app.run(`(() => { const l = ${lastAgent}.querySelector('.hb.sab'); return { task: l.querySelector('.hb-w b')?.textContent, state: l.dataset.state, steps: l.querySelector('.hb-t')?.textContent, running: !!l.querySelector('.hb-t .run.mv') }; })()`);
    assert.deepEqual(agent, { task: "Scan the repo for TODOs", state: "running", steps: "3 steps, 1 failed", running: true });
    // Its prompt is read where its run opens, as a thread of its own (U2-B): checked at the end, once this thread is read.

    step("opened: why it failed, apart from what it printed, and the command it ran");
    await app.run(`${lineOf("cargo test -p hub")}.querySelector('.alh').click()`);
    await app.until(`!!${lineOf("cargo test -p hub")}?.querySelector('.ald-err')`, 10_000);
    const opened = await app.run(`(() => { const d = ${lineOf("cargo test -p hub")}.querySelector('.ald'); return { icon: d.querySelector('.ald-err use')?.getAttribute('href'), head: d.querySelector('.ald-err b')?.textContent, why: d.querySelector('.ald-err p')?.textContent, cmd: d.querySelector('.ald-cmd')?.textContent, out: d.querySelector('.ald-o')?.textContent, kind: d.textContent.includes('exec') }; })()`);
    assert.deepEqual(opened, { icon: "#i-fault", head: "Failed, exit code 101", why: FIRST_REASON, cmd: "cargo test -p hub", out: `running 12 tests\ntest live ... ok\n${FIRST_REASON}`, kind: false });

    step("the file it read: what it returned laid out, not escaped JSON, and no failure in it");
    await app.run(`${lineOf("Read crates/hub/src/transcripts.rs")}.querySelector('.alh').click()`);
    await app.until(`${lineOf("Read crates/hub/src/transcripts.rs")}?.querySelector('.ald-o')?.textContent.includes('"lines": 2406')`, 10_000);
    const read = await app.run(`(() => { const l = ${lineOf("Read crates/hub/src/transcripts.rs")}; return { lead: l.querySelector('.ald-lead')?.textContent ?? null, file: l.querySelector('.ald-file .ald-fp')?.textContent, chip: l.querySelector('.alh .alf')?.getAttribute('aria-label'), status: l.querySelector('.ald-s')?.textContent, err: !!l.querySelector('.ald-err') }; })()`);
    // Its path is the drawer's file bar now, and the line's file a chip (action-file-open): never said twice.
    assert.deepEqual(read, { lead: null, file: "crates/hub/src/transcripts.rs", chip: "Open crates/hub/src/transcripts.rs", status: "Done", err: false });
    await shoot(app, "1440-ink-opened");

    step("the turn ends: the run the reader opened stays open, the one they never touched stays folded, no line says a failure, the subagent's line stays");
    await app.until(`!__pill.the().row('thread', ${JSON.stringify(thread)})?.turn && __pill.the().row('thread', ${JSON.stringify(thread)})?.state !== 'running'`, 45_000);
    await app.until(`!document.querySelector('.live')`, 10_000);
    const after = await app.run(`(() => { const a = ${lastAgent}; const runs = [...a.querySelectorAll('.btw:not(.sab):not(.btw-one)')]; const ones = [...a.querySelectorAll('.btw.btw-one')]; return { line: runs.map((r) => r.querySelector('.wkt')?.textContent), open: runs.map((r) => !!r.querySelector('.wl')), one: ones.map((r) => ({ fold: !!r.querySelector('.wkh, .fold.wk'), rows: [...r.querySelectorAll('.wl.wl-one > .al .alt')].map((t) => t.textContent.trim()) })), agent: a.querySelector('.hb.sab')?.dataset.state }; })()`);
    assert.ok(after.agent, "the subagent's line stays with its turn");
    assert.deepEqual(after.line, [FIRST_RUN], JSON.stringify(after));
    assert.deepEqual(after.open, [true], "the fold the reader opened stays open");
    // The run of one action after the subagent is that action's own line: no "Ran 1 action" fold around it.
    assert.deepEqual(after.one, [{ fold: false, rows: ["cargo build"] }], JSON.stringify(after));
    assert.deepEqual(await app.run(folds), ["true"]);
    await quietLine(app, "ended, one opened");
    await failedOnTheirRows(app, "rgb(255, 92, 108)", "ended, opened, Dark");

    step("opened again, the thread draws every run folded to its line, none saying a failure");
    await reopen(app, thread);
    // One fold: the run of one action after the subagent is its own line (AN-3), drawn as well.
    await app.until(`(${folds}).length === 1 && !!${lastAgent}.querySelector('.btw.btw-one')`, 10_000);
    assert.deepEqual(await app.run(folds), ["false"], "every run folded on a fresh open");
    assert.equal(await app.run(`!!${lastAgent}.querySelector('.btw:not(.sab):not(.btw-one) .wl')`), false, "no list drawn");
    await quietLine(app, "ended, reopened, folded");
    const ended = await app.run(lineBox);
    console.log(`level at 1440: ${JSON.stringify(ended.map((b) => b.gap))}`);
    assert.ok(ended.some((b) => b.timed), `a timed run was measured: ${JSON.stringify(ended)}`);
    assert.ok(ended.every((b) => b.atEnd && b.apart && b.level && b.inside), `the run's time at its line's end, on its words' baseline: ${JSON.stringify(ended)}`);

    step("light mode: folded, no failure on the line; opened, the failed actions in Paper's fault colour, and why");
    await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', 'paper'); return true; })()`);
    await quietLine(app, "ended, Paper, folded");
    await shoot(app, "1440-paper-ended");
    await app.run(`${fold}.click()`);
    await app.until(`${fold}.getAttribute('aria-expanded') === 'true' && !!${lastAgent}.querySelector('.btw:not(.sab):not(.btw-one) .wl')`);
    await failedOnTheirRows(app, "rgb(192, 24, 42)", "ended, opened, Paper");
    await quietLine(app, "ended, Paper, opened");
    await app.run(`${lineOf("npm run lint")}.querySelector('.alh').click()`);
    await app.until(`${lineOf("npm run lint")}?.querySelector('.ald-err p')?.textContent === ${JSON.stringify(LINT_REASON)}`, 10_000);
    assert.equal(await app.run(`${lineOf("npm run lint")}.querySelector('.ald-err b')?.textContent`), "Failed, exit code 1");
    assert.equal(await app.run(`getComputedStyle(${lineOf("npm run lint")}.querySelector('.ald-err > .ic')).color`), "rgb(192, 24, 42)");
    await shoot(app, "1440-paper-ended-open");

    step("the subagent's card opens its run as a thread: its prompt, and no line that only says its title again");
    // U2-B (spec 7.2, T8): the card's face opens the run at …/in/<run>, its prompt under "Asked by"; the inline
    // Details and its input fields ("Subagent type") are retired with the inspector. No "Open thread" button in its
    // foot, nor "Waiting on it" (#31596).
    assert.equal(await app.run(`document.querySelectorAll('.th .mc-open').length`), 0, "no Open thread button");
    assert.match(await app.run(`${lastAgent}.querySelector('.mc[data-kind=subagent] .mc-hit')?.getAttribute('aria-label') ?? ''`), /^Open thread: .*Scan the repo for TODOs/);
    await app.run(`${lastAgent}.querySelector('.mc[data-kind=subagent] .mc-hit').click()`);
    await app.until(`location.hash.includes('/in/') && document.querySelector('.th-run #th-run-title')?.textContent === 'Scan the repo for TODOs'`, 10_000);
    await app.until(`document.querySelector('.th-run-flow .run-asked .sys-body')?.textContent.trim() === 'Find every TODO in src and say which are stale.'`, 10_000);
    assert.equal(await app.run(`document.querySelector('.th-run-flow .run-asked').textContent.includes('Scan the repo for TODOs')`), false, "no line says its title again");
    await app.run(`document.querySelector('.th-run .u-cr-it[data-parent]>.u-cr-a').click()`);
    await app.until(`!location.hash.includes('/in/') && !!document.querySelector('#th-title')`, 10_000);
  } finally {
    await app.close();
  }
});

for (const [width, height] of [[834, 1112], [390, 844]]) {
  test(`live work at ${width}px, Dark and Light: the run's line says no failure, opened its failed actions do, a real tap says why, nothing spills`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      const thread = await liveThread(app, `Live work ${width}`);
      // U2-A's one card shell (R3): on the phone the sub-agent is one link into it, no body; the card on wider screens.
      const subagent = width <= 600 ? ".mc.mc-link[data-kind=subagent]" : ".hb.sab";
      // The subagent comes after both failures: by then the run has both.
      await app.until(`${bothFailed} && !!${lastAgent}.querySelector(${JSON.stringify(subagent)})`, 45_000);
      const live = `!!__pill.the().row('thread', ${JSON.stringify(thread)})?.turn || __pill.the().row('thread', ${JSON.stringify(thread)})?.state === 'running'`;

      step(`${width}px: the run is folded to its line, nothing on it says a failure`);
      const folded = await app.run(runState);
      assert.equal(folded.expanded, "false", `folded by default while live at ${width}px: ${JSON.stringify(folded)}`);
      assert.equal(folded.list, false, JSON.stringify(folded));
      assert.equal(folded.line, FIRST_RUN, JSON.stringify(folded));
      await quietLine(app, `${width}px live, folded`);

      step(`${width}px: opened, then the thread left and opened again while it runs: folded again`);
      await app.run(`${fold}.click()`);
      await app.until(`${fold}.getAttribute('aria-expanded') === 'true' && !!${lastAgent}.querySelector('.btw:not(.sab):not(.btw-one) .wl')`);
      await reopen(app, thread);
      assert.equal(await app.run(live), true, "the turn still runs");
      const again = await app.run(runState);
      assert.deepEqual([again.expanded, again.list], ["false", false], `folded on a fresh open while live: ${JSON.stringify(again)}`);
      await app.until(`${bothFailed} && !!${lastAgent}.querySelector(${JSON.stringify(subagent)})`, 15_000);

      for (const [mode, fault] of [["ink", "rgb(255, 92, 108)"], ["paper", "rgb(192, 24, 42)"]]) {
        step(`${width}px ${mode}: folded`);
        await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${JSON.stringify(mode)}); return true; })()`);
        await quietLine(app, `${width}px ${mode}, folded`);
        const box = await app.run(`(() => {
          const pane = document.querySelector('.th .msgs').getBoundingClientRect();
          const rows = [...${lastAgent}.querySelectorAll('.wkh, .wl > .al, .sab .al, .mc-link')].map((e) => e.getBoundingClientRect());
          return { spill: rows.filter((r) => r.right > pane.right + 0.5 || r.left < pane.left - 0.5).length, scrollX: document.querySelector('.th .msgs').scrollWidth - document.querySelector('.th .msgs').clientWidth, line: ${lineBox} };
        })()`);
        assert.ok(box.spill === 0 && box.scrollX <= 0, `nothing spills at ${width}px ${mode}: ${JSON.stringify(box)}`);
        console.log(`level at ${width}px ${mode}: ${JSON.stringify(box.line.map((b) => b.gap))}`);
        assert.ok(box.line.some((b) => b.timed), `a timed run was measured at ${width}px ${mode}: ${JSON.stringify(box)}`);
        assert.ok(box.line.every((b) => b.atEnd && b.apart && b.level && b.inside), `the run's time at its line's end, apart from its words, at ${width}px ${mode}: ${JSON.stringify(box)}`);
        await shoot(app, `${width}-${mode}-live`);

        step(`${width}px ${mode}: opened, only the failed actions say so, and its lines fit`);
        await app.run(`${fold}.click()`);
        await app.until(`${fold}.getAttribute('aria-expanded') === 'true' && ${lastAgent}.querySelectorAll('.btw:not(.sab):not(.btw-one) .wl > .al').length > 0`);
        await failedOnTheirRows(app, fault, `${width}px ${mode}, opened`);
        await quietLine(app, `${width}px ${mode}, opened`);
        const opened = await app.run(`(() => {
          const pane = document.querySelector('.th .msgs').getBoundingClientRect();
          const rows = [...${lastAgent}.querySelectorAll('.wkh, .wl > .al, .sab .al, .mc-link')].map((e) => e.getBoundingClientRect());
          return { spill: rows.filter((r) => r.right > pane.right + 0.5 || r.left < pane.left - 0.5).length, scrollX: document.querySelector('.th .msgs').scrollWidth - document.querySelector('.th .msgs').clientWidth };
        })()`);
        assert.ok(opened.spill === 0 && opened.scrollX <= 0, `nothing spills opened at ${width}px ${mode}: ${JSON.stringify(opened)}`);
        await shoot(app, `${width}-${mode}-live-open`);
        await app.run(`${fold}.click()`);
        await app.until(`${fold}.getAttribute('aria-expanded') === 'false' && !${lastAgent}.querySelector('.btw:not(.sab):not(.btw-one) .wl')`);
      }

      step(`${width}px: a real tap on a failed action, once the run is opened, says why`);
      await app.run(`${fold}.click()`);
      await app.until(`!!${lineOf("cargo test -p hub")}`);
      await app.run(`(${lineOf("cargo test -p hub")}.scrollIntoView({ block: "center" }), true)`);
      await tap(app, `${lineOf("cargo test -p hub")}.querySelector('.alh')`);
      await app.until(`${lineOf("cargo test -p hub")}?.querySelector('.ald-err p')?.textContent === ${JSON.stringify(FIRST_REASON)}`, 10_000);
      await new Promise((r) => setTimeout(r, 800));
      const err = await app.run(`(() => { const l = ${lineOf("cargo test -p hub")}; const pane = document.querySelector('.th .msgs').getBoundingClientRect(); const r = l.querySelector('.ald-err').getBoundingClientRect(); return { open: l.hasAttribute('data-open'), head: l.querySelector('.ald-err b')?.textContent, inside: r.left >= pane.left - 0.5 && r.right <= pane.right + 0.5, color: getComputedStyle(l.querySelector('.ald-err > .ic')).color }; })()`);
      assert.deepEqual(err, { open: true, head: "Failed, exit code 101", inside: true, color: "rgb(192, 24, 42)" }, `the tap opened it and it stayed: ${JSON.stringify(err)}`);
      await quietLine(app, `${width}px paper, a failed action opened`);
      await shoot(app, `${width}-paper-failed-open`);
    } finally {
      await app.close();
    }
  });
}

test("an opened run stays open when the reader scrolls it out of the drawn turns and back", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    step("a thread long enough that a turn at its end is no longer drawn from its top");
    const msgs = `document.querySelector('.th .msgs')`;
    const said = (n) => `(() => { const me = [...document.querySelectorAll('.th article.me')].at(-1); const ag = ${lastAgent}; return !!me && me.textContent.includes(${JSON.stringify(`Gateway question ${n}`)}) && !!ag && !!(me.compareDocumentPosition(ag) & Node.DOCUMENT_POSITION_FOLLOWING) && ag.textContent.includes('Dev shows it once its gateway restarts.'); })()`;
    const thread = await liveThread(app, "Long live work", "Gateway question 1");
    // What the thread is doing, for a timeout's message: whether its turn never came, never ended or never took it.
    const doing = () => app.run(`JSON.stringify({ shown: [...document.querySelectorAll('.th article.me')].slice(-2).map((m) => m.textContent.slice(0, 80)), agents: [...document.querySelectorAll('.th article.ag')].slice(-2).map((a) => a.dataset.k + ': ' + a.textContent.slice(0, 120)), drawn: [...(document.querySelector('.th .msgs')?.querySelectorAll(':scope > [data-k]') ?? [])].map((n) => n.dataset.k + (n.classList.contains('me') ? '*' : '')).slice(-8), scroll: ((m) => m && [m.scrollTop, m.scrollHeight, m.clientHeight])(document.querySelector('.th .msgs')), pieces: ((w) => w && { n: w.pieces.length, last: w.pieces.slice(-3).map((p) => p.entry?.kind + ':' + String(p.entry?.text ?? p.entry?.label ?? '').slice(0, 40)) })(__pill.the().thread(${JSON.stringify(thread)})), queued: document.querySelector('.qs')?.textContent ?? null, thread: ((r) => r && { state: r.state, turn: r.turn ?? null, queued: (r.queued ?? []).map((m) => m.by?.kind) })(__pill.the().row('thread', ${JSON.stringify(thread)})) })`);
    const ended = `!__pill.the().row('thread', ${JSON.stringify(thread)})?.turn && __pill.the().row('thread', ${JSON.stringify(thread)})?.state !== 'running'`;
    /** Question n answered, then its turn over: the next question is sent to a thread at rest, never queued behind it. */
    const answered = async (n) => {
      await app.until(said(n), 30_000).catch(async (e) => assert.fail(`question ${n} not answered: ${e.message.slice(0, 200)}\n${await doing()}`));
      await app.until(ended, 15_000).catch(async (e) => assert.fail(`question ${n}'s turn never ended: ${e.message.slice(0, 200)}\n${await doing()}`));
    };
    await answered(1);
    let n = 1;
    while ((await app.run(`${msgs}.scrollHeight`)) < 5000 && n < 16) {
      n++;
      const sent = await app.run(`__pill.the().send("thread.send", { thread: ${JSON.stringify(thread)}, text: ${JSON.stringify(`Gateway question ${n}`)} }).answer`);
      assert.equal(sent.ok, true, JSON.stringify(sent));
      await answered(n);
    }
    assert.ok((await app.run(`${msgs}.scrollHeight`)) >= 5000, `the thread grew past 5000px in ${n} turns`);

    step("live work at its end, its run opened by the reader");
    // The finished turns' runs have lines of their own: wait for the new turn, never one of them.
    const before = await app.run(`${lastAgent}?.dataset.k ?? null`);
    const live = `!!__pill.the().row('thread', ${JSON.stringify(thread)})?.turn || __pill.the().row('thread', ${JSON.stringify(thread)})?.state === 'running'`;
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${JSON.stringify(thread)}, text: ${JSON.stringify(LIVE_ASK)} }).answer`);
    assert.equal(sent.ok, true, JSON.stringify(sent));
    await app.until(`${lastAgent}?.dataset.k !== ${JSON.stringify(before)} && ${GROWN}.test((${runState}).line ?? '')`, 45_000);
    assert.equal(await app.run(live), true, "the turn waited for is the live one");
    assert.equal((await app.run(runState)).expanded, "false", "folded by default");
    const key = await app.run(`${lastAgent}.dataset.k`);
    assert.notEqual(key, before, "the live turn, not a finished one");
    await app.run(`${fold}.click()`);
    await app.until(`${fold}.getAttribute('aria-expanded') === 'true' && !!${lastAgent}.querySelector('.btw:not(.sab):not(.btw-one) .wl')`);

    step("scrolled up until the live turn is no longer drawn, then back to the end: still open");
    const turn = `document.querySelector(${JSON.stringify(`.th article.ag[data-k="${key}"]`)})`;
    await app.until(`(${msgs}.scrollTop = 0, !${turn})`, 10_000);
    assert.equal(await app.run(live), true, "the turn still runs while it is out of sight");
    await app.until(`(${msgs}.scrollTop = ${msgs}.scrollHeight, !!${turn}?.querySelector('.btw:not(.sab):not(.btw-one) .wkh .fold'))`, 10_000);
    const back = await app.run(`(() => { const f = ${turn}.querySelector('.btw:not(.sab):not(.btw-one) .wkh .fold'); return { expanded: f.getAttribute('aria-expanded'), list: !!${turn}.querySelector('.btw:not(.sab):not(.btw-one) .wl'), controls: f.getAttribute('aria-controls') === ${turn}.querySelector('.btw:not(.sab):not(.btw-one) .wl')?.id }; })()`);
    assert.deepEqual(back, { expanded: "true", list: true, controls: true }, `the run the reader opened is open again when drawn again: ${JSON.stringify(back)}`);
    assert.equal(await app.run(live), true, "checked while the turn still runs");
  } finally {
    await app.close();
  }
});

test("opening a run near the end of a thread held at its end keeps the pressed row where it was", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    step("a thread taller than its pane, ending in a finished run of work, held at its end");
    const msgs = `document.querySelector('.th .msgs')`;
    const thread = await liveThread(app, "Anchor on open", LIVE_ASK);
    const idle = `!__pill.the().row('thread', ${JSON.stringify(thread)})?.turn && __pill.the().row('thread', ${JSON.stringify(thread)})?.state !== 'running'`;
    await app.until(`${GROWN}.test((${runState}).line ?? '')`, 45_000);
    await app.until(idle, 45_000);
    let n = 0;
    while ((await app.run(`${msgs}.scrollHeight - ${msgs}.clientHeight`)) < 400 && n < 12) {
      n++;
      const sent = await app.run(`__pill.the().send("thread.send", { thread: ${JSON.stringify(thread)}, text: ${JSON.stringify(`Gateway question ${n}`)} }).answer`);
      assert.equal(sent.ok, true, JSON.stringify(sent));
      await app.until(`[...document.querySelectorAll('.th article.ag')].at(-1)?.textContent.includes('Dev shows it once its gateway restarts.')`, 30_000);
      await app.until(idle, 15_000);
    }
    // The last run of work, as the end shows it: one more live turn, waited for to finish.
    const before = await app.run(`${lastAgent}?.dataset.k ?? null`);
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${JSON.stringify(thread)}, text: ${JSON.stringify(LIVE_ASK)} }).answer`);
    assert.equal(sent.ok, true, JSON.stringify(sent));
    await app.until(`${lastAgent}?.dataset.k !== ${JSON.stringify(before)} && ${GROWN}.test((${runState}).line ?? '')`, 45_000);
    await app.until(idle, 45_000);
    await app.until(`${msgs}.scrollHeight - ${msgs}.scrollTop - ${msgs}.clientHeight < 2 && ${msgs}.scrollHeight - ${msgs}.clientHeight > 300`, 10_000);
    assert.equal((await app.run(runState)).expanded, "false", "folded by default");

    step("the run opened: its row stays put, its lines open under it");
    const top = `Math.round(${fold}.getBoundingClientRect().top)`;
    const was = await app.run(top);
    await app.run(`${fold}.click()`);
    await app.until(`${fold}.getAttribute('aria-expanded') === 'true' && !!${lastAgent}.querySelector('.btw:not(.sab):not(.btw-one) .wl')`);
    // A few frames for the end held, the list measured and anything that would follow the end.
    await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 300))))`);
    const now = await app.run(top);
    assert.ok(Math.abs(now - was) <= 2, `the pressed row stayed at ${was}px, not flung to ${now}px`);
    const headerBottom = await app.run(`Math.round(document.querySelector('.th .thh, .th header')?.getBoundingClientRect().bottom ?? 0)`);
    assert.ok(now > headerBottom, `the row is below the header (${now} > ${headerBottom})`);
  } finally {
    await app.close();
  }
});

test("a thread that takes no messages keeps its Stop while its subagent works", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const parent = await app.run(`__pill.the().send("thread.create", { project: null, title: "Parent of a helper", harness: "claude-code" }).answer`);
    assert.equal(parent.ok, true, JSON.stringify(parent));
    const from = parent.output.row.id;
    // A helper of it (made by the member: a thread's seat makes none), sent to from its parent's seat. It is read,
    // never messaged: no composer.
    const made = cmd(app.hub, "thread.create", { project: null, title: "Helper at work", harness: "claude-code", parent: { thread: from, as: "helper" } });
    assert.equal(made.ok, true, JSON.stringify(made));
    const helper = rowId(made);
    assert.ok(helper, JSON.stringify(made));
    await synced(app, helper);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(helper)} } })`);
    await app.until(`!!document.querySelector('#th-title') && __pill.the().row('thread', ${JSON.stringify(helper)})?.title === 'Helper at work'`, 15_000);
    const sent = cmd(app.hub, "thread.send", { thread: helper, text: LIVE_AGENT_ASK }, from);
    assert.equal(sent.ok, true, JSON.stringify(sent));
    assert.equal(await app.run(`!!document.querySelector('.th #msg')`), false, "no composer: its Stop is the background group's");

    step("its subagent is the last line, at work: Stop is there, and it stops the thread");
    await app.until(`${lastAgent}?.querySelector('.hb.sab')?.dataset.state === 'running'`, 45_000);
    await app.until(`parseInt(${lastAgent}.querySelector('.hb.sab .hb-t')?.textContent ?? '0') >= 1`, 15_000);
    // Under U2-A's one card shell (T1) the turn's last line is the sub-agent's card in its shell.
    assert.equal(await app.run(`!!${lastAgent}.lastElementChild?.matches('.mc[data-kind=subagent]') && !!${lastAgent}.lastElementChild.querySelector(':scope > .mc-b > .hb.sab')`), true, "the subagent is the turn's last line");
    // The sub-agent holds the turn: the background group's one line says so and holds the Stop beside it (never in the
    // line's button), and the live end draws nothing, no Thinking under a subagent at work.
    const trayStop = `document.querySelector('.th-foot .tray-bar > .tray-stop')`;
    await app.until(`${trayStop}?.textContent.trim() === 'Stop'`, 10_000);
    assert.equal(await app.run(`document.querySelector('.th-foot .tray-n')?.textContent.trim()`), "Waiting on 1 in the background");
    assert.equal(await app.run(`!!document.querySelector('.th-foot .tray-h .tray-stop, .th-foot .tray-h button')`), false, "no button in a button");
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.th .msgs .live')].map((e) => e.textContent.trim())`), [], "nothing at the live end while it waits on the group");
    // The interrupt waits here until the press has been looked at (`__letStop`): a fast hub ends the turn within the two
    // frames below, and its Stop is gone before it is read.
    await app.run(`(() => { const p = __pill.the(); const was = p.send.bind(p); window.__sent = []; const looked = new Promise((r) => (window.__letStop = r)); p.send = (n, a, o) => (window.__sent.push([n, a?.thread]), n === 'thread.interrupt' ? { answer: looked.then(() => was(n, a, o).answer) } : was(n, a, o)); return true; })()`);
    // Read two frames after the press, the interrupt not sent yet: it rests at once and says so. Pressed, the
    // group no longer waits ("Stopping" comes first, 7.2): its Stop goes, the focus on the group's line, and the live
    // strip draws "Stopping" with its own Stop, resting.
    const pressed = await app.run(`(async () => {
      const b = ${trayStop};
      b.focus();
      b.click();
      // The press hands the focus to the group's line at once (\`Tray\`), before the interrupt's way round.
      const pressedFocus = document.activeElement?.className ?? '';
      await new Promise(requestAnimationFrame);
      await new Promise(requestAnimationFrame);
      const now = [...document.querySelectorAll('.live .tk .btn')];
      const s = now.length === 1 ? now[0] : null;
      const base = { trayStop: !!${trayStop}, focus: pressedFocus, focusAfter: document.activeElement?.className ?? '' };
      // "Stopping" is the strip's words (its pulse, or its Stop's own label while a subagent's card is the last line).
      const said = [...document.querySelectorAll('.live .tk .pls')].map((e) => e.textContent.trim()).concat(s ? [s.textContent.trim()] : []);
      return s ? { ...base, stopping: said.includes('Stopping'), disabled: s.disabled, busy: s.getAttribute('aria-busy') } : { ...base, buttons: now.map((x) => x.textContent.trim()) };
    })()`);
    assert.deepEqual(pressed, { trayStop: false, focus: "tray-h", focusAfter: "tray-h", stopping: true, disabled: true, busy: "true" });
    await app.run(`(document.querySelector('.live .tk .btn')?.click(), true)`);
    assert.deepEqual(await app.run(`window.__sent.filter(([n]) => n === 'thread.interrupt')`), [["thread.interrupt", helper]], "a second press asks nothing");
    await app.run(`(window.__letStop(), true)`);

    step("stopped: its subagent's call, never returned, ends failed with the turn: nothing left at work in the background");
    // The node closes a stopped turn's calls that never returned as failed before it says the turn ended
    // (`entries.rs` `end_turn`): no sub-agent orbits on past a Stop, neither in its card nor in the background group.
    const sab = `${lastAgent}?.querySelector('.hb.sab')`;
    await app.until(`${sab}?.dataset.state === 'failed'`, 30_000);
    await app.until(`!${lastAgent}.querySelector('.run.mv') && !document.querySelector('.tray')`, 10_000);
    const stopped = await app.run(`(() => ({ state: ${sab}?.dataset.state, spinners: ${lastAgent}.querySelectorAll('.run.mv').length, tray: document.querySelectorAll('.tray .tray-r').length, background: !!document.querySelector('.tray') }))()`);
    assert.deepEqual(stopped, { state: "failed", spinners: 0, tray: 0, background: false }, JSON.stringify(stopped));
  } finally {
    await app.close();
  }
});

test("the composer's Stop answers at once: it rests and says Stopping, a second press asks nothing, a reopen keeps it", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const thread = await liveThread(app, "Stopped from the composer");
    const stop = `document.querySelector('.th form.comp .sendc .ib.tn:not(.snd)')`;
    // The live strip says Stopping in its pulse (`.tk .pls`), or, while an action runs, in words beside that action
    // (`.arun .q`: a thread with a composer has no second Stop there). The turn plays action after action (demo/seed.mjs
    // `liveWork`), so which of the two is drawn depends on the moment it is read: either one is the strip saying it.
    const stopping = `[...document.querySelectorAll('.live .pls, .live .btn, .live .arun .q')].some((e) => e.textContent.trim() === 'Stopping')`;
    await app.until(`${stop}?.getAttribute('aria-label') === 'Stop'`, 30_000);
    // The interrupt is kept here, never sent: the turn runs on, so only a reopen could take Stopping away.
    await app.run(`(() => { const p = __pill.the(); const was = p.send.bind(p); window.__sent = []; p.send = (n, a, o) => (n === 'thread.interrupt' ? (window.__sent.push([n, a?.thread]), { answer: new Promise(() => {}) }) : was(n, a, o)); return true; })()`);

    step("pressed: Stop rests and says Stopping at once, and the live line says it too");
    const pressed = await app.run(`(async () => {
      const b = ${stop};
      b.click();
      await new Promise(requestAnimationFrame);
      return { label: b.getAttribute('aria-label'), disabled: b.disabled, busy: b.getAttribute('aria-busy'), live: ${stopping} };
    })()`);
    assert.deepEqual(pressed, { label: "Stopping", disabled: true, busy: "true", live: true });
    await app.run(`(${stop}.click(), true)`);
    assert.deepEqual(await app.run(`window.__sent`), [["thread.interrupt", thread]], "a second press asks nothing");

    step("left and opened again while the turn runs: still Stopping");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!document.querySelector('#th-title')`, 15_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
    await app.until(`!!document.querySelector('#th-title') && !!${stop}`, 15_000);
    // Read once the reopened pane has drawn its live end, never at a fixed delay that races it; a pane that never says
    // Stopping again still fails, with what it drew instead.
    const backNow = `({ label: ${stop}?.getAttribute('aria-label'), disabled: ${stop}?.disabled, live: ${stopping}, running: __pill.the().row('thread', ${JSON.stringify(thread)})?.state === 'running' })`;
    await app.until(`(() => { const b = ${backNow}; return b.label === 'Stopping' && b.disabled === true && b.live && b.running; })()`, 10_000).catch(() => null);
    const back = await app.run(backNow);
    assert.deepEqual(back, { label: "Stopping", disabled: true, live: true, running: true }, `.live: ${await app.run(`document.querySelector('.th .msgs .live')?.outerHTML ?? null`)}`);
    assert.equal((await app.run(`window.__sent`)).length, 1);

    step("the turn ends: no Stop and no Stopping");
    await app.until(`!${stop} && !(${stopping})`, 60_000);
  } finally {
    await app.close();
  }
});

test("a new discussion with Hive opens clean: its pal and its name, never Hive's description", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const hive = rows(app.hub, "role").find((r) => (r.project_role === "hive" || r.name === "hive") && r.scope?.kind === "project");
    assert.ok(hive, "a project's Hive");
    const found = { project: hive.scope.project, role: hive.id, text: hive.text ?? "" };
    // A member's thread in a project names no role: it is a discussion with the project's Hive.
    const made = await app.run(`__pill.the().send("thread.create", { project: ${JSON.stringify(found.project)}, title: "" }).answer`);
    assert.equal(made.ok, true, JSON.stringify(made));
    const thread = made.output.row.id;
    await synced(app, thread);
    await app.run(`__pill.go({ project: ${JSON.stringify(found.project)}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
    await app.until(`!!document.querySelector('.desk .desk-intro .desk-name')`, 20_000);
    assert.equal(await app.run(`document.querySelector('.desk .desk-intro .desk-name').textContent`), "Hive");
    assert.equal(await app.run(`document.querySelectorAll('.desk .desk-why').length`), 0, "no Hive description");
    assert.equal(await app.run(`document.querySelector('.desk').textContent.includes('Plans the work and hands it out.')`), false);
    const first = String(found.text).trim().split("\n")[0];
    if (first) assert.equal(await app.run(`document.querySelector('.desk').textContent.includes(${JSON.stringify(first)})`), false, "nor its role's own words");
  } finally {
    await app.close();
  }
});
