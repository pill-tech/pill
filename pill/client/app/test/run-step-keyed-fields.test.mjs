// What an action was given, its fields, keyed by name (Slice 5 follow-up, P2-1): read again while it runs, a field
// keeps its node, and what the reader selected in it stays selected. In a real headless Chrome against a real hub:
// - a running sub-agent opened as a thread (RunView): it reads its detail again every RUN_REFRESH_MS, each read a new
//   trace (a new `[name, value]` pair per field), more steps streaming in; the opened step's fields (RunStep) keep
//   their nodes and the selection across several reads;
// - an action opened in its turn (ActionBody): read again as it ends, its fields keep their nodes and the selection.
// Unkeyed, `<For>` keys each pair by reference: every read drew every field again and dropped the selection.

import { test } from "node:test";
import assert from "node:assert/strict";

const J = JSON.stringify;
const stepLog = (what) => console.log(`step: ${what}`);

/**
 * Stand-ins in the page, as `peer-consult-wireup` has them: pieces injected into a thread's read (`__inject`, said
 * again with `__poke`), and an action's detail by its piece's seq (`__detail`), each read a fresh copy, as the hub
 * sends one, and counted (`__reads`).
 */
const STAND_INS = `(() => {
  const p = __pill.the();
  const inject = (window.__inject = {}), details = (window.__detail = {}), watchers = (window.__watchers = {}), reads = (window.__reads = {});
  const add = (w) => (w && inject[w.thread] ? { ...w, pieces: [...w.pieces, ...inject[w.thread]] } : w);
  const thread = p.thread.bind(p); p.thread = (t) => add(thread(t));
  const watchThread = p.watchThread.bind(p);
  p.watchThread = (t, fn, l) => {
    const again = () => { const w = thread(t); if (w) fn(add(w)); };
    (watchers[t] ??= new Set()).add(again);
    const stop = watchThread(t, (w) => fn(add(w)), l);
    return typeof stop === 'function' ? () => { watchers[t]?.delete(again); stop(); } : stop;
  };
  window.__poke = (t) => { for (const f of watchers[t] ?? []) f(); return true; };
  const detail = p.detail.bind(p);
  p.detail = (t, seq) => {
    if (!(seq in details)) return detail(t, seq);
    reads[seq] = (reads[seq] ?? 0) + 1;
    return Promise.resolve(structuredClone(details[seq]));
  };
  return true;
})()`;

/** Selects all of `sel`'s first match's words, keeps every field's node of `fields` (`window.__kept`), and says what was selected. */
const selectIn = (fields, sel) => `(() => {
  window.__kept = [...document.querySelectorAll(${J(fields)})];
  const el = document.querySelector(${J(sel)});
  if (!el) return null;
  const r = document.createRange();
  r.selectNodeContents(el);
  const s = getSelection();
  s.removeAllRanges();
  s.addRange(r);
  window.__selected = el;
  return s.toString();
})()`;

/** Whether the fields kept are the ones drawn now, and the selection still in the one selected. */
const keptNow = (fields) => `(() => {
  const now = [...document.querySelectorAll(${J(fields)})];
  const s = getSelection();
  return {
    kept: window.__kept.length,
    same: now.length === window.__kept.length && now.every((el, i) => el === window.__kept[i]),
    connected: window.__kept.every((el) => el.isConnected),
    texts: now.map((el) => el.textContent),
    selected: s.toString(),
    inField: s.rangeCount === 1 && window.__selected.isConnected && window.__selected.contains(s.anchorNode) && window.__selected.contains(s.focusNode),
  };
})()`;

// As the lines open to now, and to a native drawer (thread/actionUi) where the hub offers one.
for (const native of [false, true]) test(`a field of what an action was given keeps its node and the selection as it is read again: RunStep and ActionBody${native ? ", drawn natively" : ""}`, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { withHubEnv } = await import("./integrations-live-node.mjs");
  const app = await withHubEnv({ PILL_HUB_FEATURES: native ? "native_action_ui" : "-native_action_ui" }, () => openApp({ width: 1440, height: 900, signal: t.signal }));
  /** Where a field's value is drawn, what an answer is, and how many fields the search has: a native one leaves its glob to Raw. */
  const [FIELD, ANSWER, LEAST] = native ? [".na-fact .na-v", ".na-lines", 1] : [".ald-in dd", ".ald-o", 2];
  try {
    await app.listen();
    await app.run(STAND_INS);
    const make = async (title) => {
      const out = await app.run(`__pill.the().send("thread.create", ${J({ project: null, title, harness: "claude-code" })}).answer`);
      assert.equal(out.ok, true, J(out));
      return out.output.row.id;
    };
    const A = await make("Gateway search");
    const R = await make("Gateway scan");
    await app.until(`!!__pill.the().row('thread', ${J(A)}) && !!__pill.the().row('thread', ${J(R)})`, 15_000);
    const at = Date.now() - 60_000;
    const started = (seq) => ({ seq, at, block: seq, turn: { mark: "started", harness: "claude-code", model: "claude-opus-5-5" } });
    const SEARCH = { kind: "search", pattern: "network_tag", path: "crates/gateway", glob: "**/*.rs" };

    stepLog("ActionBody: an action opened in its turn, read again as it ends");
    const SEARCHED = { kind: "action", label: "Search network_tag", state: "running" };
    const READING = { kind: "action", label: "Read gateway notes", state: "running" };
    await app.run(`(window.__detail[930002] = ${J({ tool: "Grep", input: SEARCH })}, window.__detail[930003] = ${J({ tool: "Read", input: { kind: "readFile", path: "NOTES.md" } })}, true)`);
    await app.run(
      `(window.__inject[${J(A)}] = ${J([started(930001), { seq: 930002, at: at + 1000, block: 930002, open: true, entry: SEARCHED }, { seq: 930003, at: at + 2000, block: 930003, open: true, entry: READING }])}, true)`,
    );
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(A)} } })`);
    await app.until(`!!document.querySelector('#th-title') && !!document.querySelector('[data-work="b930002"], [data-work]')`, 20_000);
    // The run of work folded to its line: opened, then the search's own line.
    const line = `[...document.querySelectorAll('[data-work] .wl > .al')].find((li) => li.textContent.includes('network_tag'))`;
    if (!(await app.run(`!!(${line})`))) await app.run(`document.querySelector('[data-work] .fold.wk').click()`);
    await app.until(`!!(${line})`, 10_000);
    await app.run(`(${line}).querySelector(':scope > .alh').click()`);
    const aFields = `[data-work] .al[data-open] ${FIELD}`;
    await app.until(`[...document.querySelectorAll(${J(aFields)})].some((dd) => dd.textContent === 'crates/gateway')`, 10_000);
    assert.equal(await app.run(`window.__reads[930002]`), 1);
    const aSel = `[...document.querySelectorAll(${J(aFields)})].find((dd) => dd.textContent === 'crates/gateway')`;
    await app.run(`(window.__sel = ${aSel}, window.__sel.dataset.sel = '1', true)`);
    assert.equal(await app.run(selectIn(aFields, `${aFields}[data-sel]`)), "crates/gateway");
    // It ends: said again, done, and its detail read again (with what it returned), by the newest piece's seq.
    await app.run(`(window.__detail[930004] = ${J({ tool: "Grep", input: SEARCH, output: "crates/gateway/src/lib.rs:12: network_tag" })}, true)`);
    await app.run(`(window.__inject[${J(A)}].push(${J({ seq: 930004, at: at + 3000, block: 930002, entry: { ...SEARCHED, state: "done" } })}), window.__poke(${J(A)}))`);
    await app.until(`window.__reads[930004] >= 1 && !!document.querySelector('[data-work] .al[data-open][data-state="done"] ${ANSWER}')`, 10_000);
    await new Promise((r) => setTimeout(r, 300));
    const a = await app.run(keptNow(aFields));
    assert.ok(a.kept >= LEAST, J(a));
    assert.deepEqual([a.same, a.connected], [true, true], `the same field nodes, read again: ${J(a)}`);
    assert.deepEqual([a.selected, a.inField], ["crates/gateway", true], `the selection kept: ${J(a)}`);

    stepLog("RunStep: a running sub-agent opened as a thread, read again every RUN_REFRESH_MS as steps stream in");
    const AGENT = { kind: "action", label: "Agent: Scan the gateway", state: "running", subagent: { id: "sa_keyed_fields", task: "Scan the gateway", steps: 1, failed: 0, state: "running", last: "Search network_tag" } };
    const trace = [{ kind: "tool_call", callId: "c1", label: "Search network_tag", tool: "Grep", input: SEARCH, at: at + 2000 }];
    const detailOf = (steps) => ({ tool: "Agent", input: { description: "Scan the gateway", prompt: "Scan the gateway for network_tag" }, subagent_trace: steps });
    await app.run(`(window.__detail[931002] = ${J(detailOf(trace))}, true)`);
    await app.run(`(window.__inject[${J(R)}] = ${J([started(931001), { seq: 931002, at: at + 1000, block: 931002, open: true, entry: AGENT }])}, true)`);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(R)}, run: "sa_keyed_fields" } })`);
    await app.until(`!!document.querySelector('#th-run-title')`, 20_000);
    // One step: drawn as its own line. Opened, it keeps the list open as more come.
    const step = `[...document.querySelectorAll('#run-steps > .al')].find((li) => li.textContent.includes('network_tag'))`;
    if (!(await app.run(`!!document.querySelector('#run-steps')`))) await app.run(`[...document.querySelectorAll('button.fold.wk')].find((b) => !b.closest('[data-work]'))?.click()`);
    await app.until(`!!(${step})`, 10_000);
    await app.run(`(${step}).querySelector(':scope > .alh').click()`);
    const rFields = `#run-steps .al[data-open] ${FIELD}`;
    await app.until(`[...document.querySelectorAll(${J(rFields)})].some((dd) => dd.textContent === 'crates/gateway')`, 10_000);
    const rSel = `[...document.querySelectorAll(${J(rFields)})].find((dd) => dd.textContent === 'crates/gateway')`;
    await app.run(`(window.__sel = ${rSel}, window.__sel.dataset.sel = '1', true)`);
    assert.equal(await app.run(selectIn(rFields, `${rFields}[data-sel]`)), "crates/gateway");
    const before = await app.run(`window.__reads[931002]`);
    // It works on: another step streams in after the next read; every read a new trace.
    const more = [...trace, { kind: "tool_call", callId: "c2", label: "Read gateway notes", tool: "Read", input: { kind: "readFile", path: "NOTES.md" }, at: at + 3000 }];
    await app.until(`window.__reads[931002] >= ${before + 1}`, 10_000);
    await app.run(`(window.__detail[931002] = ${J(detailOf(more))}, true)`);
    // Several refresh ticks, the run still running throughout.
    await app.until(`window.__reads[931002] >= ${before + 4} && document.querySelectorAll('#run-steps > .al').length >= 2`, 15_000);
    const r = await app.run(keptNow(rFields));
    assert.ok(r.kept >= LEAST, J(r));
    assert.deepEqual([r.same, r.connected], [true, true], `the same field nodes across RunView's reads: ${J(r)}`);
    assert.deepEqual([r.selected, r.inField], ["crates/gateway", true], `the selection kept across RunView's reads: ${J(r)}`);
    assert.equal(await app.run(`!!document.querySelector('#run-steps .al[data-state="running"]')`), true, "still running");

    const errors = app.said.filter((s) => s.level === "error");
    assert.deepEqual(errors, [], `no console errors: ${J(errors)}`);
  } finally {
    await app.close();
  }
});
