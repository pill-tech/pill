// Wave C in the page: a routine made and changed through its form (a project's same discussion, a Home routine's
// named thread kept as it was), Run now saying what the run did, Edit only on a routine that starts turns;
// discussions and rail projects put in order by drag and by Alt+Up/Down (said, and the focus kept); an outcome and
// a task dropped on a composer as references, shown as chips and taken off again.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;

/** Until `f` gives something truthy, read from the hub. */
async function eventually(f, what, ms = 10_000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
    await sleep(100);
  }
}

/**
 * In the page: a form row's field (its `select`, `input` or `textarea`) by its label, under `root`: the routine form's
 * row (`PickRow`, `.rt-pick`), named by its own `label` or, for a group, its `.rt-pick-l`.
 */
const FIELD = (root, label, tag) => `[...document.querySelectorAll(${J(root + " .rt-pick")})].find((r) => r.querySelector(':scope > label, :scope > .rt-pick-l')?.textContent.trim() === ${J(label)})?.querySelector(${J(tag)})`;
/** In the page: the button under `root` whose words (or name) are `words`. */
const BUTTON = (root, words) => `[...document.querySelectorAll(${J(root + " button")})].find((b) => b.textContent.trim() === ${J(words)} || b.getAttribute('aria-label') === ${J(words)})`;
/** In the page: sets a field's value as typing or choosing would. */
const SET = (el, value) => `(() => {
  const el = ${el};
  if (!el) return false;
  const proto = el.tagName === 'SELECT' ? HTMLSelectElement.prototype : el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, ${J(value)});
  el.dispatchEvent(new Event(el.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true }));
  return true;
})()`;
/**
 * In the page: a drag from `from` dropped on `to` (in its lower half when `after`), with one DataTransfer as a real
 * drag has, and each event in a task of its own as a real drag's are (a signal set in one is read in the next).
 */
const DRAG = (from, to, after = false) => `(async () => {
  const a = ${from}, b = ${to}, after = ${after ? "true" : "false"};
  if (!a || !b) return false;
  const tick = () => new Promise((r) => setTimeout(r, 30));
  const dt = new DataTransfer();
  const at = () => { const box = b.getBoundingClientRect(); return { clientX: box.left + box.width / 2, clientY: after ? box.bottom - 2 : box.top + 2 }; };
  a.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer: dt }));
  await tick();
  b.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dt, ...at() }));
  b.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, ...at() }));
  await tick();
  b.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, ...at() }));
  await tick();
  b.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt, ...at() }));
  await tick();
  a.dispatchEvent(new DragEvent('dragend', { bubbles: true, cancelable: true, dataTransfer: dt }));
  return true;
})()`;
const ALT = (el, key) => `(() => { const el = ${el}; if (!el) return false; el.focus(); el.dispatchEvent(new KeyboardEvent('keydown', { key: ${J(key)}, altKey: true, bubbles: true, cancelable: true })); return true; })()`;

test("routines are made and changed through their form, keep where they go, and say what a run did", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const nightly = rows(app.hub, "routine").find((r) => r.name === "Nightly QA run");
    assert.ok(nightly, "the seeded routine");
    assert.equal(nightly.does.to.kind, "same_thread");
    // A routine's page (`#/runs/<routine>`, UNIFIED_SPEC 7.11): its top row ("Run now", "Edit", "More") and its
    // ledger; "Edit" opens its form as a page of its own (`.rt-formpg`), saved by the button at its foot.
    const PAGE = ".main .rt-pg";
    const FORM = ".main .rt-formpg";

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs", id: ${J(nightly.id)} } })`);
    await app.until(`!!document.querySelector(${J(PAGE + " .rt-acts")}) && !!(${BUTTON(PAGE + " .rt-acts", "Edit")})`);
    // Edit: its form says where it goes, the same discussion, and keeps that on Save.
    await app.run(`(${BUTTON(PAGE + " .rt-acts", "Edit")}).click()`);
    await app.until(`!!document.querySelector(${J(FORM)})`);
    const goesTo = await app.until(`(() => { const s = ${FIELD(FORM, "Goes to", "select")}; return s && { value: s.value, said: s.selectedOptions[0]?.textContent }; })()`);
    assert.deepEqual(goesTo, { value: "same_thread", said: "The same discussion" });
    assert.ok(await app.run(SET(FIELD(FORM, "Name", "input"), "Nightly QA")));
    await app.run(`(${BUTTON(FORM + " .rt-foot", "Save")}).click()`);
    const changed = await eventually(() => rows(app.hub, "routine").find((r) => r.id === nightly.id && r.name === "Nightly QA"), "the routine renamed");
    assert.deepEqual(changed.does.to, { kind: "same_thread" }, "where it goes is as it was");

    // Run now: the run's row in the ledger says what it did, never Nothing new.
    await app.until(`!document.querySelector(${J(FORM)}) && !!(${BUTTON(PAGE + " .rt-acts", "Run now")})`);
    await app.run(`(${BUTTON(PAGE + " .rt-acts", "Run now")}).click()`);
    const run = await eventually(() => rows(app.hub, "run").find((r) => r.routine === nightly.id && r.ended), "the run ended");
    assert.equal(run.result, "ok", JSON.stringify(run));
    assert.match(run.summary, /^(Started|Sent to) /, "the run's summary");
    const RUN = `${PAGE} .rt-led .rt-run[data-k="${run.id}"] .rt-ro`;
    const last = await app.until(`(() => { const t = document.querySelector(${J(RUN)})?.textContent ?? ''; return /Started|Sent to/.test(t) && t; })()`).catch(async (e) => {
      const seen = await app.run(`({ cell: document.querySelector(${J(RUN)})?.textContent, why: document.querySelector(${J(PAGE + " .rt-led")})?.textContent })`);
      throw new Error(`${e.message}; the cell said ${J(seen)}; the hub's runs: ${J(rows(app.hub, "run").filter((r) => r.routine === nightly.id))}; the routine: ${J(rows(app.hub, "routine").find((r) => r.id === nightly.id))}`);
    });
    assert.doesNotMatch(last, /Nothing new/);
    assert.match(last, new RegExp(run.summary));

    // A routine that does not start turns is not changed into one: no Edit on its page.
    const check = cmd(app.hub, "routine.create", { scope: { kind: "project", project }, name: "Health check", when: { kind: "manual" }, does: { kind: "check", name: "health" } }).result.output.row.id;
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs", id: ${J(check)} } })`);
    await app.until(`location.hash.endsWith(${J("/runs/" + check)}) && !!(${BUTTON(PAGE + " .rt-acts", "Run now")})`);
    const buttons = await app.run(`[...document.querySelectorAll(${J(PAGE + " .rt-acts button")})].map((b) => b.textContent.trim())`);
    assert.ok(buttons.includes("Run now") && !buttons.includes("Edit"), JSON.stringify(buttons));

    // A new one, to the same discussion.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs" } })`);
    await app.until(`!!(${BUTTON(".main", "New routine")})`);
    await app.run(`(${BUTTON(".main", "New routine")}).click()`);
    await app.until(`!!document.querySelector(${J(FORM)}) && !!(${FIELD(FORM, "Goes to", "select")})`);
    assert.ok(await app.run(SET(FIELD(FORM, "Name", "input"), "Weekly notes")));
    assert.ok(await app.run(SET(FIELD(FORM, "Instructions", "textarea"), "Write up the week.")));
    assert.ok(await app.run(SET(FIELD(FORM, "Goes to", "select"), "same_thread")));
    await app.run(`(${BUTTON(FORM + " .rt-foot", "Make routine")}).click()`);
    const made = await eventually(() => rows(app.hub, "routine").find((r) => r.name === "Weekly notes"), "the new routine");
    assert.deepEqual(made.does.to, { kind: "same_thread" });
    assert.equal(made.does.text, "Write up the week.");

    // At Home, a routine named to one thread keeps it when only its name changes.
    const weekend = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project);
    assert.ok(weekend, "the Weekend plans thread");
    const home = cmd(app.hub, "routine.create", { scope: { kind: "workspace" }, name: "Plan the weekend", when: { kind: "manual" }, does: { kind: "turn", text: "Plan it.", to: { kind: "thread", thread: weekend.id } } }).result.output.row.id;
    await app.run(`__pill.go({ project: null, screen: { kind: "runs", id: ${J(home)} } })`);
    await app.until(`location.hash.endsWith(${J("/runs/" + home)}) && !!(${BUTTON(PAGE + " .rt-acts", "Edit")})`);
    await app.run(`(${BUTTON(PAGE + " .rt-acts", "Edit")}).click()`);
    // Outside a project its thread is one of "Goes to"'s choices, by its title.
    const thread = await app.until(`(() => { const s = ${FIELD(FORM, "Goes to", "select")}; return s && s.selectedOptions[0]?.textContent === 'Weekend plans' && { value: s.value, said: s.selectedOptions[0].textContent }; })()`);
    assert.deepEqual(thread, { value: "thread", said: "Weekend plans" }, "the thread by its title, not New each run");
    assert.ok(await app.run(SET(FIELD(FORM, "Name", "input"), "Weekend")));
    await app.run(`(${BUTTON(FORM + " .rt-foot", "Save")}).click()`);
    const kept = await eventually(() => rows(app.hub, "routine").find((r) => r.id === home && r.name === "Weekend"), "the Home routine renamed");
    assert.deepEqual(kept.does.to, { kind: "thread", thread: weekend.id }, "still the named thread");
  } finally {
    await app.close();
  }
});

test("discussions and projects are put in order by drag and by Alt+Up and Down", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // A project of its own whose discussions never run a turn: the seeded projects' discussions keep changing under a
    // test (a busy one's next turn, a helper's end waking its discussion, the board's agents), each taking a row out of
    // the list for Working or bringing one back, so an order read before a move was not the order the move was made in.
    const project = madeId(cmd(app.hub, "project.create", { name: "Put in order" }));
    assert.ok(project, "a project made");
    const made = ["First", "Second", "Third", "Fourth"].map((title) => madeId(cmd(app.hub, "thread.create", { project, title, harness: "claude-code" })));
    assert.ok(made.every(Boolean), "its discussions made");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const LIST = `[...document.querySelectorAll('section[aria-label="Discussions"] li.trw[data-thread-id]')].map((li) => li.dataset.threadId)`;
    const ROW = (id) => `document.querySelector('section[aria-label="Discussions"] li.trw[data-thread-id="${id}"] .row')`;
    const LI = (id) => `document.querySelector('section[aria-label="Discussions"] li.trw[data-thread-id="${id}"]')`;
    const first = await app.until(`(() => { const l = ${LIST}; return l.length === ${made.length} && l; })()`);
    assert.deepEqual([...first].sort(), [...made].sort(), "the list holds the project's discussions alone");

    // Alt+Down moves the focused discussion one place, says so, and keeps the focus on it.
    const moving = first[0];
    assert.ok(await app.run(ALT(ROW(moving), "ArrowDown")));
    const after = await app.until(`(() => { const l = ${LIST}; return l[1] === ${J(moving)} && l; })()`);
    assert.equal(after[0], first[1]);
    assert.equal(await app.until(`document.activeElement?.closest('li.trw')?.dataset.threadId === ${J(moving)}`), true, "the focus stays on it");
    // Said by the app's announcer, outside the column (which holds no live region, so it goes inert behind a modal).
    const said = await app.run(`document.querySelector('[data-announcer=polite]')?.textContent`);
    assert.match(said, new RegExp(`moved to 2 of ${made.length}$`), "its place among all the project's discussions");
    assert.doesNotMatch(said, /thr_|[—–·]/, "plain words");
    // Alt+Up puts it back.
    assert.ok(await app.run(ALT(ROW(moving), "ArrowUp")));
    await app.until(`${LIST}[0] === ${J(moving)}`);

    // Dragged below the third, it goes third.
    const third = first[2];
    assert.ok(await app.run(DRAG(LI(moving), LI(third), true)));
    await app.until(`${LIST}[2] === ${J(moving)}`);
    const rank = (id) => String(rows(app.hub, "thread").find((t) => t.id === id)?.rank ?? "");
    // The list shows the move as it is sent (`thread.reorder`); the record has it once the hub has written it.
    await eventually(() => rank(moving) > rank(third), "the record keeps the order");

    // The rail: Alt+Down, then a drag.
    const RAIL = `[...document.querySelectorAll('.rail button[data-project]')].map((b) => b.dataset.project)`;
    const BTN = (id) => `document.querySelector('.rail button[data-project="${id}"]')`;
    const rail = await app.until(`(() => { const l = ${RAIL}; return l.length >= 3 && l; })()`);
    const top = rail[0];
    assert.ok(await app.run(ALT(BTN(top), "ArrowDown")));
    await app.until(`${RAIL}[1] === ${J(top)}`);
    assert.equal(await app.until(`document.activeElement?.dataset.project === ${J(top)}`), true, "the focus stays on the project");
    assert.match(await app.run(`document.querySelector('[data-announcer=polite]')?.textContent`), new RegExp(`moved to 2 of ${rail.length}$`));
    const end = rail[rail.length - 1];
    assert.ok(await app.run(DRAG(BTN(top), BTN(end), true)));
    await app.until(`(() => { const l = ${RAIL}; return l[l.length - 1] === ${J(top)}; })()`);
  } finally {
    await app.close();
  }
});

test("an outcome and a task dropped on a composer are references: chips in its words, taken off again", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const outcome = rows(app.hub, "outcome").find((o) => o.project === project && o.state === "open");
    assert.ok(outcome, "an open outcome");
    // A drop on the composer puts the reference in its words, a chip in place (Wave 4).
    const CHIPS = `[...document.querySelectorAll('.main form.comp #msg .ich .icht, .main .acs .chr .acw')].map((e) => e.textContent.trim())`;
    const COMP = `document.querySelector('.main form.comp')`;
    const OUT = `[...document.querySelectorAll('.main .gl-ro')].find((li) => li.textContent.includes(${J(outcome.title)}))`;

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!!(${OUT}) && !!(${COMP})`);
    assert.ok(await app.run(DRAG(OUT, COMP)));
    await app.until(`${CHIPS}.includes(${J(outcome.title)})`);
    assert.equal(await app.run(`!!document.querySelector('.col .ndl')`), false, "no second draft row in the column while the project's composer is on screen");
    await app.run(`document.querySelector(${J(`.main [aria-label="Remove the reference to ${outcome.title}"]`)}).click()`);
    await app.until(`!${CHIPS}.includes(${J(outcome.title)})`);

    // A task's row on its outcome, dropped on the project's composer.
    // Opened at the task, so the group that holds it is open.
    const task = rows(app.hub, "item").find((i) => i.project === project && i.outcome && i.state === "open");
    assert.ok(task, "an open task in an outcome");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(task.outcome)}, item: ${J(task.id)} } })`);
    const TASK = `[...document.querySelectorAll('.main li[draggable="true"]')].find((li) => { const l1 = li.querySelector(':scope > button.ar .l1'); return (l1?.querySelector('.tkt') ?? l1)?.textContent === ${J(task.title)}; })`;
    await app.until(`!!(${TASK})`);
    await app.run(`(() => { const dt = new DataTransfer(); (${TASK}).dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer: dt })); window.__dt = dt; })()`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!!(${COMP})`);
    await app.run(`(() => { const c = ${COMP}; const dt = window.__dt; c.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt })); c.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt })); })()`);
    await app.until(`${CHIPS}.includes(${J(task.title)})`);
    const icon = await app.run(`[...document.querySelectorAll('.main #msg .ich, .main .acs .chr')].find((c) => c.textContent.includes(${J(task.title)}))?.querySelector('use')?.getAttribute('href')`);
    assert.match(String(icon), /i-allow/, "a task's chip");
    await app.run(`document.querySelector(${J(`.main [aria-label="Remove the reference to ${task.title}"]`)}).click()`);
    await app.until(`!${CHIPS}.includes(${J(task.title)})`);
  } finally {
    await app.close();
  }
});
