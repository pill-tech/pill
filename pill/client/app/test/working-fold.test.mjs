// Working threads fold away: in the sidebar a thread with a turn running now, and not pinned, leaves the list for a
// collapsed Working fold above Snoozed and Settled, and comes back to the list once the turn ends: at its top, where the
// member's message that began the turn sent it. Pinned, it stays at the top of the list while it works; so does one that
// needs the member, one holding a draft while another is on screen, and the row being renamed. A project's discussions
// and Home's threads alike.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
/** The demo's discussions asked again and again: never the one a step works on. */
import { BUSY } from "../demo/seed.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const cmdAs = (hub, name, args, thread) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--as-thread-id", thread, "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const waitFor = async (what, ok, ms = 15_000) => {
  const end = Date.now() + ms;
  while (!ok()) {
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
    await sleep(150);
  }
};

/** What asks the stand-in node for a turn played piece by piece and held open (demo/seed.mjs `LIVE_ASK`, held 20 s). */
const LIVE_ASK = "show me live work";
/** As `grouping.ts` reads it: a turn runs now, not one waiting in the queue for a slot. */
const runsNow = (t) => !!t && (t.state === "running" || (!!t.turn && t.state !== "queued"));

/** The sidebar's list, its rows' names and a fold's. The list's rows are drawn a window at a time: few enough here. */
function sidebar(app, list) {
  const ROWS = `${list} li.trw`;
  const FOLD = ".col .tfl[aria-label=Working]";
  const names = (sel) => `[...document.querySelectorAll(${J(sel)})].map((e) => e.textContent)`;
  return {
    ROWS,
    FOLD,
    listed: () => app.run(names(`${ROWS} .row .one`)),
    folded: () => app.run(names(`${FOLD} li.trw .row .one`)),
    count: () => app.run(`Number(document.querySelector(${J(`${FOLD} .rc`)})?.textContent ?? 0)`),
    rowIn: (where, name) => `[...document.querySelectorAll(${J(`${where} li.trw`)})].find((l) => l.querySelector('.row .one')?.textContent === ${J(name)})`,
    /** Every row drawn in the list shows all of its group: its Show N more pressed. */
    showAll: () => app.run(`(() => { const m = document.querySelector(${J(`${list} [data-more-toggle=expand]`)}); if (m) m.click(); return true; })()`),
    open: async () => {
      await app.until(`!!document.querySelector(${J(`${FOLD} .fh`)})`, 30_000);
      if ((await app.run(`document.querySelector(${J(`${FOLD} .fh`)}).getAttribute('aria-expanded')`)) !== "true") await app.run(`document.querySelector(${J(`${FOLD} .fh`)}).click()`);
      await app.until(`document.querySelector(${J(`${FOLD} .fh`)}).getAttribute('aria-expanded') === 'true'`);
    },
  };
}

/** Starts a turn held open in a thread and waits until the hub says it runs. */
async function work(app, thread) {
  cmd(app.hub, "thread.send", { thread, text: LIVE_ASK });
  await waitFor(`a turn running in ${thread}`, () => runsNow(rows(app.hub, "thread").find((t) => t.id === thread)), 30_000);
}

/**
 * Ends the thread's turn and waits until the hub says it ended. A held turn is stopped (`thread.interrupt`, as the
 * member's Stop), not waited out: its `LIVE_HOLD_MS` would cost each test a minute and more past `npm test`'s timeout.
 */
const rest = async (app, thread) => {
  const row = () => rows(app.hub, "thread").find((t) => t.id === thread);
  // Asked again while it still runs, in case a stop is lost and the turn would play its whole hold. The likely way was
  // one landing after the node took the turn and before the demo told it; such a turn is no longer told (`turn` on the
  // stand-in node's `play` and `say`), so this only guards against a stop lost some other way.
  const said = [];
  let asked = 0;
  for (const end = Date.now() + 60_000; runsNow(row()); await sleep(150)) {
    if (Date.now() > end) throw new Error(`not in time: the turn in ${thread} ended: ${J({ said, state: row()?.state, turn: !!row()?.turn })}`);
    if (Date.now() - asked >= 2_000) {
      asked = Date.now();
      said.push(cmd(app.hub, "thread.interrupt", { thread })?.ok ?? "answered");
    }
  }
};

/** Each test's own limit: the seed's first turns alone may take 90 s, so more room than `npm test`'s 180 s default. */
const TIMEOUT = { timeout: 300_000 };

/** A key pressed as a person does (the focused element takes it). */
const KEYS = { Enter: 13, F2: 113 };
async function key(app, k) {
  const base = { key: k, code: k, windowsVirtualKeyCode: KEYS[k], nativeVirtualKeyCode: KEYS[k] };
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...base, ...(k === "Enter" ? { text: "\r", unmodifiedText: "\r" } : {}) });
  if (k === "Enter") await app.send("Input.dispatchKeyEvent", { type: "char", ...base, text: "\r", unmodifiedText: "\r" });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
}

/** Types into the composer on screen as a person does: each change an input event. */
const typeDraft = (text) => `(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(text)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;

/** A row's marks, read in one look: the running mark, the needs-you mark, its time and its Draft. */
/** Chooses `label` in a row's `···` menu (the row's one action on hover or focus). */
async function rowMenu(app, li, label) {
  await app.run(`(${li}).querySelector('.ra .row-more').click()`);
  await app.until(`[...document.querySelectorAll('.rmn:popover-open .mi')].some((m) => m.textContent.trim() === ${J(label)})`);
  await app.run(`[...document.querySelectorAll('.rmn:popover-open .mi')].find((m) => m.textContent.trim() === ${J(label)}).click()`);
}
const marksOf = (li) => `((l) => l && { id: l.dataset.threadId ?? null, run: !!l.querySelector(':scope>.row>.mk .run.mv'), ny: !!l.querySelector(':scope>.row .mk.ny'), at: !!l.querySelector(':scope>.tr-at'), draft: !!l.querySelector(':scope>.row .dft'), pinned: [...l.querySelectorAll(':scope>.row .sr')].some((e) => e.textContent === ', pinned'), editing: l.dataset.editing === 'true', field: !!l.querySelector(':scope>input.row-rn') })(${li})`;

/** The walk through, the same for a project's discussions and Home's threads. */
async function walk(app, { list, title, id, project, hive }) {
  const s = sidebar(app, list);
  const row = (t) => rows(app.hub, "thread").find((x) => x.id === t);
  const inList = (name) => `[...document.querySelectorAll(${J(`${s.ROWS} .row .one`)})].some((e) => e.textContent === ${J(name)})`;
  await s.showAll();
  await app.until(inList(title), 20_000);
  const before = await s.listed();

  step(`${list}: a turn running moves an unpinned thread into a collapsed Working fold, out of the list`);
  await work(app, id);
  await app.until(`Number(document.querySelector(${J(`${s.FOLD} .rc`)})?.textContent ?? 0) > 0 && !(${inList(title)})`, 20_000);
  assert.ok(!(await s.listed()).includes(title), `not in the list while it works: ${J(await s.listed())}`);
  const fold = await app.run(`(() => { const f = document.querySelector(${J(s.FOLD)}); const b = f.querySelector('.fh'); return { expanded: b.getAttribute('aria-expanded'), name: b.textContent, chev: !!b.querySelector('.chv'), prev: f.previousElementSibling?.getAttribute('aria-label') ?? null }; })()`);
  assert.equal(fold.expanded, "false", `collapsed at first: ${J(fold)}`);
  assert.ok(fold.chev && /^Working\d+$/.test(fold.name), J(fold));
  assert.equal(fold.prev, list.includes("Discussions") ? "Discussions" : "Threads", `right under the list: ${J(fold)}`);
  // Never more than the hub's working threads of this list (unpinned, running now, not snoozed or settled, listed).
  const hubWorking = () =>
    rows(app.hub, "thread").filter(
      (t) =>
        (project ? t.project === project && hive.has(t.role) : !t.project && t.origin?.kind !== "channel") &&
        t.origin?.hidden !== true &&
        t.origin?.kind !== "routine" &&
        t.parent?.as !== "helper" &&
        runsNow(t) &&
        t.pinned !== true &&
        t.state !== "archived" &&
        !(Number(t.snoozed_until ?? 0) > Date.now()),
    ).length;
  let n = 0;
  for (const end = Date.now() + 15_000; Date.now() < end; await sleep(200)) if ((n = await s.count()) >= 1 && n <= hubWorking()) break;
  assert.ok(n >= 1 && n <= hubWorking(), `Working counts ${n}, the hub has ${hubWorking()} working`);

  step(`${list}: opened, it draws a row for each it counts; ours has its actions, its weight, the running mark and no thread id`);
  await s.open();
  await app.until(`!!(${s.rowIn(s.FOLD, title)})`);
  for (const end = Date.now() + 10_000; Date.now() < end; await sleep(200)) if ((await s.folded()).length === (await s.count())) break;
  assert.equal((await s.folded()).length, await s.count(), "a row drawn for each counted");
  const r = await app.run(`(() => { const l = ${s.rowIn(s.FOLD, title)}; return { id: l.dataset.threadId ?? null, rowId: l.dataset.rowId, reading: l.dataset.reading, menu: l.querySelector('.ra .row-more')?.getAttribute('aria-label') ?? null, settle: l.querySelector('.ra .stl')?.getAttribute('aria-label') ?? null, run: !!l.querySelector(':scope>.row>.mk .run.mv'), other: !!l.querySelector(':scope>.row>.mk:not(:has(.run))'), at: !!l.querySelector(':scope>.tr-at'), keys: l.querySelector('.row')?.getAttribute('aria-keyshortcuts') ?? null, w: getComputedStyle(l.querySelector('.row .one')).fontWeight }; })()`);
  assert.equal(r.id, null, J(r));
  assert.equal(r.rowId, id, J(r));
  // Not on screen while it runs: running, with new lines or not.
  assert.ok(r.reading === "running" || r.reading === "running-new", J(r));
  assert.equal(r.w, { running: "500", "running-new": "600" }[r.reading], J(r));
  // Only a running thread is in Working (one that needs the member or is stuck stays in the list, and one waiting for
  // a slot is not running): the running mark where the time would be, and no other mark.
  assert.equal(r.run, true, `the running mark: ${J(r)}`);
  assert.equal(r.other, false, `no other mark: ${J(r)}`);
  assert.equal(r.at, false, `no time beside the running mark: ${J(r)}`);
  // Its one action on hover or focus: the `···` menu (Settle, Snooze, Pin, Copy ID and the rest are its).
  assert.equal(r.menu, `More actions for ${title}`, J(r));
  assert.equal(r.settle, `Settle ${title}`, J(r));
  if (r.keys !== null) assert.ok(!/Alt\+Arrow/.test(r.keys), `not put in order from the fold: ${J(r)}`);

  step(`${list}: a click opens it, and it shows as the one open`);
  await app.run(`(${s.rowIn(s.FOLD, title)}).querySelector('.row').click()`);
  await app.until(`(${s.rowIn(s.FOLD, title)})?.querySelector('.row')?.getAttribute('aria-current') === 'true'`, 10_000);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);

  step(`${list}: pinned while it runs, it leaves Working for the top of the list at once, with its running mark`);
  if (!runsNow(row(id))) await work(app, id);
  await app.until(`!!(${s.rowIn(s.FOLD, title)})`, 15_000);
  await rowMenu(app, s.rowIn(s.FOLD, title), "Pin");
  await waitFor("pinned", () => row(id)?.pinned === true);
  await app.until(`!!(${s.rowIn(list, title)}) && !(${s.rowIn(s.FOLD, title)})`, 10_000);
  assert.ok(!(await s.folded()).includes(title), "not in Working once pinned");
  const pinnedRow = await app.run(`(() => { const l = ${s.rowIn(list, title)}; return l && { id: l.dataset.threadId ?? null, pinned: [...l.querySelectorAll(':scope>.row .sr')].some((e) => e.textContent === ', pinned') }; })()`);
  assert.equal(pinnedRow?.id, id, J(pinnedRow));
  assert.equal(pinnedRow?.pinned, true, J(pinnedRow));
  // Among the pinned, at the top: no unpinned row above it.
  const above = await app.run(`(() => { const ls = [...document.querySelectorAll(${J(s.ROWS)})]; const at = ls.indexOf(${s.rowIn(list, title)}); return ls.slice(0, at).filter((l) => !([...l.querySelectorAll(':scope>.row .sr')].some((e) => e.textContent === ', pinned'))).length; })()`);
  assert.equal(above, 0, "pinned rows first");
  // Pinned and running, in the list: the running mark where its time would be (read while the hub says it runs).
  if (!runsNow(row(id))) await work(app, id);
  const pm = await app.until(`(() => { const m = ${marksOf(s.rowIn(list, title))}; return m?.run && m; })()`, 15_000);
  assert.equal(pm.at, false, `no time beside the running mark: ${J(pm)}`);
  assert.equal(pm.pinned, true, J(pm));

  step(`${list}: unpinned while it runs, it goes back into Working`);
  if (!runsNow(row(id))) await work(app, id);
  await rowMenu(app, s.rowIn(list, title), "Unpin");
  await waitFor("unpinned", () => row(id)?.pinned !== true);
  // The turn is held open 20 s; one that ended meanwhile is asked again, still unpinned, and folds away all the same.
  if (!runsNow(row(id))) await work(app, id);
  await app.until(`!!(${s.rowIn(s.FOLD, title)}) && !(${inList(title)})`, 15_000);

  step(`${list}: the turn ended, it is back in the list, at its top`);
  await rest(app, id);
  await app.until(inList(title), 15_000);
  assert.ok(!(await s.folded()).includes(title), "not in Working once its turn ended");
  const after = await s.listed();
  // The member's message (`work`) sent it to the top of its list (crates/record `bump_for_member_message`; none is pinned
  // here to stay above it), and the rest keep their order. The rows that were not working before and are not now, less
  // the busy discussions: the demo writes to those as the member too.
  const steady = (l) => l.filter((x) => before.includes(x) && after.includes(x) && !BUSY.includes(x));
  assert.deepEqual(steady(after), [title, ...steady(before).filter((x) => x !== title)], `at the top, the rest in their order: ${J({ before, after })}`);

  step(`${list}: needing the member while it runs, it stays in the list with the needs-you mark; answered, it folds away`);
  await work(app, id);
  await app.until(`!!(${s.rowIn(s.FOLD, title)})`, 15_000);
  const raised = cmdAs(app.hub, "ask.raise", { thread: id, title: "Working fold check: which one?", context: "The launch checklist names two venues for Friday's dinner and the events team books only one, so the turn waits for your pick before it writes the invitations.", parts: [{ kind: "choice", question: "Which one?", options: [{ id: "a", label: "The harbour hall", consequence: "Seats forty, booked for 19:00." }, { id: "b", label: "The rooftop", consequence: "Seats twenty-five, weather permitting." }] }] }, id);
  assert.ok(raised.ok !== false, J(raised).slice(0, 400));
  const ask = rows(app.hub, "ask").find((a) => a.thread === id && a.title === "Working fold check: which one?" && a.state === "open");
  assert.ok(ask, "the ask is open");
  const ny = await app.until(`(() => { const m = ${marksOf(s.rowIn(list, title))}; return m?.ny && m; })()`, 15_000);
  assert.ok(runsNow(row(id)), "still running while it needs the member");
  assert.ok(!(await s.folded()).includes(title), `not in Working while it needs the member: ${J(ny)}`);
  assert.equal(ny.id, id, `a row of the list: ${J(ny)}`);
  const withdrawn = cmd(app.hub, "ask.withdraw", { ask: ask.id, note: "Not needed." });
  assert.ok(withdrawn.ok !== false, J(withdrawn).slice(0, 400));
  if (!runsNow(row(id))) await work(app, id);
  await app.until(`!!(${s.rowIn(s.FOLD, title)}) && !(${inList(title)})`, 15_000);
  await rest(app, id);
  await app.until(inList(title), 15_000);

  step(`${list}: holding a draft while another is on screen, it stays in the list with Draft while it runs`);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`);
  await app.until(`!!document.querySelector('#msg')`, 15_000);
  await app.run(typeDraft("A reply to finish later"));
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
  await app.until(`(${marksOf(s.rowIn(list, title))})?.draft === true`, 10_000);
  await work(app, id);
  // Given time to fold away, it stays: its Draft shows in the list.
  await sleep(1500);
  const dm = await app.run(marksOf(s.rowIn(list, title)));
  assert.ok(runsNow(row(id)), "still running");
  assert.ok(dm?.draft && dm.run, `in the list with Draft and the running mark: ${J(dm)}`);
  assert.ok(!(await s.folded()).includes(title), "not in Working while it holds a draft off screen");
  // Opened, its draft is on screen: it folds away like any working thread; typing in it keeps it there.
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`);
  await app.until(`!!(${s.rowIn(s.FOLD, title)}) && !(${inList(title)})`, 15_000);
  await app.run(typeDraft("A reply to finish later, and more"));
  await sleep(500);
  assert.ok(!(await s.listed()).includes(title), "typing in the open thread keeps it in Working");
  await app.run(typeDraft(""));
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
  await rest(app, id);
  await app.until(inList(title), 15_000);

  step(`${list}: settled from Working, it goes to Settled; snoozed from Working, to Snoozed`);
  await work(app, id);
  await s.open();
  await app.until(`!!(${s.rowIn(s.FOLD, title)})`, 10_000);
  // Desktop: the row's tick is a swiped row's alone (hidden here); Settle is the `···` menu's (D-1).
  await rowMenu(app, s.rowIn(s.FOLD, title), "Settle");
  await waitFor("settled", () => row(id)?.state === "archived");
  await app.until(`!(${s.rowIn(s.FOLD, title)}) && Number(document.querySelector('.col .tfl[aria-label=Settled] .rc')?.textContent ?? 0) > 0`, 10_000);
  await app.run(`(() => { const b = document.querySelector('.col .tfl[aria-label=Settled] .fh'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
  await app.until(`!!(${s.rowIn(".col .tfl[aria-label=Settled]", title)})`, 10_000);
  cmd(app.hub, "thread.unarchive", { thread: id });
  await app.until(inList(title), 15_000);

  await work(app, id);
  await app.until(`!!(${s.rowIn(s.FOLD, title)})`, 20_000);
  await app.run(`(${s.rowIn(s.FOLD, title)}).querySelector('.ra .row-more').click()`);
  await app.until(`!!document.querySelector('.rmn:popover-open .rmn-sub')`);
  await app.run(`document.querySelector('.rmn:popover-open .rmn-sub').click()`);
  await app.until(`!!document.querySelector('.snz:popover-open')`);
  await app.run(`[...document.querySelectorAll('.snz:popover-open .mi')].find((m) => m.firstElementChild.textContent === '1 hour').click()`);
  await waitFor("snoozed", () => Number(row(id)?.snoozed_until ?? 0) > Date.now());
  await app.until(`!(${s.rowIn(s.FOLD, title)}) && Number(document.querySelector('.col .tfl[aria-label=Snoozed] .rc')?.textContent ?? 0) > 0`, 10_000);
  await app.run(`(() => { const b = document.querySelector('.col .tfl[aria-label=Snoozed] .fh'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
  await app.until(`!!(${s.rowIn(".col .tfl[aria-label=Snoozed]", title)})`, 10_000);
  cmd(app.hub, "thread.snooze", { thread: id, until: null });
  await app.until(`!(${s.rowIn(".col .tfl[aria-label=Snoozed]", title)})`, 10_000);

  step(`${list}: renamed in the list as a turn starts, the row stays put mid-rename and the new name is kept`);
  await rest(app, id);
  await app.until(inList(title), 15_000);
  await app.run(`(${s.rowIn(list, title)}).querySelector(':scope>.row').focus()`);
  await key(app, "F2");
  const FIELD = `document.querySelector(${J(`${s.ROWS}>input.row-rn`)})`;
  await app.until(`!!${FIELD} && document.activeElement === ${FIELD}`, 10_000);
  await work(app, id);
  await sleep(1500);
  assert.ok(runsNow(row(id)), "running mid-rename");
  assert.ok(await app.run(`!!${FIELD} && document.activeElement === ${FIELD} && ${FIELD}.closest('li').dataset.rowId === ${J(id)}`), "the field stays in the list, focused");
  assert.ok(!(await s.folded()).includes(title), "not in Working mid-rename");
  // The name in the field all selected (F2), typed over as a person does.
  const renamed = `${title} (renamed)`;
  await app.run(`(${FIELD}.select(), true)`);
  await app.send("Input.insertText", { text: renamed });
  await key(app, "Enter");
  await waitFor("renamed in the record", () => row(id)?.title === renamed);
  // Renamed, the row is a working thread like any other: it folds away while its turn runs.
  if (!runsNow(row(id))) await work(app, id);
  await app.until(`!!(${s.rowIn(s.FOLD, renamed)}) && !(${inList(renamed)})`, 15_000);
  cmd(app.hub, "thread.rename", { thread: id, title });
  await rest(app, id);
}

test("a project's discussions: working ones fold into Working unless pinned, and come back when the turn ends", TIMEOUT, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const LIST = ".col section[aria-label=Discussions]";
    const hive = new Set(rows(app.hub, "role").filter((r) => r.project_role === "hive").map((r) => r.id));
    // The seed's first turns over (each one running sits in Working), the busy discussions aside: they never rest long.
    const firstTurns = () => rows(app.hub, "thread").filter((t) => t.project === project && hive.has(t.role) && t.origin?.hidden !== true && t.parent?.as !== "helper" && !BUSY.includes(t.title) && runsNow(t));
    await waitFor("the seed's first turns over", () => firstTurns().length === 0, 90_000);
    await app.until(`document.querySelectorAll(${J(`${LIST} li.trw`)}).length >= 3`, 20_000);
    // A quiet discussion the demo does not keep busy, listed now: its own turns are the only ones it takes. One with no
    // open ask (it would stay in the list, needing the member), not waiting for a slot.
    const listed = await app.run(`[...document.querySelectorAll(${J(`${LIST} li.trw .row .one`)})].map((e) => e.textContent)`);
    const asking = new Set(rows(app.hub, "ask").filter((a) => a.state === "open").map((a) => a.thread));
    const quiet = rows(app.hub, "thread").find((t) => t.project === project && hive.has(t.role) && listed.includes(t.title) && !BUSY.includes(t.title) && !runsNow(t) && t.pinned !== true && t.state !== "queued" && !asking.has(t.id) && !t.quiet?.stuck_at);
    assert.ok(quiet, `a quiet discussion among ${J(listed)}`);

    step("the demo's busy discussions, running, sit in Working, not the list");
    await waitFor("a busy discussion running", () => rows(app.hub, "thread").some((t) => t.project === project && BUSY.includes(t.title) && runsNow(t) && t.pinned !== true), 60_000);
    await app.until(`Number(document.querySelector('.col .tfl[aria-label=Working] .rc')?.textContent ?? 0) > 0`, 15_000);

    await walk(app, { list: LIST, title: quiet.title, id: quiet.id, project, hive });
  } finally {
    await app.close();
  }
});

test("Home's threads: working ones fold into Working unless pinned, and Home's own pane still lists them", TIMEOUT, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    const LIST = ".col section[aria-label=Threads]";
    await app.until(`document.querySelectorAll(${J(`${LIST} li.trw`)}).length >= 1`, 20_000);
    // The seed's Home thread runs on Codex, whose provider the seed switches off: a Home thread of its own, on the
    // model Hive runs on, in the same place.
    const weekend = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project);
    assert.ok(weekend, "the seed's Home thread");
    const made = cmd(app.hub, "thread.create", { title: "Working fold check", harness: "claude-code", model: "Sonnet 5.5", ...(weekend.place ? { place: weekend.place } : {}) });
    const madeId = made?.result?.output?.row?.id ?? made?.output?.row?.id ?? made?.result?.row?.id ?? made?.row?.id;
    assert.ok(madeId, `a Home thread made: ${J(made).slice(0, 400)}`);
    await app.until(`[...document.querySelectorAll(${J(`${LIST} li.trw .row .one`)})].some((e) => e.textContent === 'Working fold check')`, 20_000);
    const home = rows(app.hub, "thread").find((t) => t.id === madeId);

    step("Home's pane keeps a working thread in its list, in the member's order");
    const PANE = `[...document.querySelectorAll('.htl .ht-name')].map((e) => e.textContent)`;
    await app.until(`${PANE}.includes(${J(home.title)})`, 15_000);
    const pane = await app.run(PANE);
    await work(app, home.id);
    await app.until(`!!document.querySelector('.col .tfl[aria-label=Working] .rc')`, 15_000);
    assert.deepEqual(await app.run(PANE), pane, "the same threads in the same order while it works");
    await rest(app, home.id);

    await walk(app, { list: LIST, title: home.title, id: home.id, project: null, hive: new Set() });
  } finally {
    await app.close();
  }
});
