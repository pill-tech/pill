// Entity chips say where a task stands (Queued, In progress, Done...) and turn a running thread's ring, live, in a
// member's message (`EntityChip`), an agent's words (`entityMarks` in `Words`) and a reference bar (`SentRef`); and
// one hover card shared by every chip gives a short overview of what it names, for a mouse or the keyboard, never
// for a tap. The pure parts first (`entityMeta`), then the app against a real hub, in Dark and in Light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { openApp } from "./browser.mjs";

const M = await load("attach/entityMeta");
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const RAW_ID = /\b(?:prj|out|itm|thr|ask|pag|wk|rtn|bpo|ntc)_[0-9A-HJKMNP-TV-Z]{26}\b/;

test("a task's status is read as the outcome page sorts it, its ended states first", () => {
  const me = "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV";
  const open = { state: "open", holder: { kind: "agent" } };
  assert.equal(M.taskStatus(open, me), "queued");
  assert.equal(M.taskStatus({ ...open, claim: { thread: "t" } }, me), "in_progress");
  assert.equal(M.taskStatus({ ...open, claim: { thread: "t" }, stuck: { reason: "x" } }, me), "stuck", "stuck before in progress");
  assert.equal(M.taskStatus({ ...open, waits_on: [{ on: { kind: "item" } }] }, me), "waiting");
  assert.equal(M.taskStatus({ ...open, waits_on: [{ on: { kind: "item" }, resolved: { at: 1 } }] }, me), "queued", "a resolved wait no longer holds it");
  for (const kind of ["outside", "system", "time"]) assert.equal(M.taskStatus({ state: "open", holder: { kind } }, me), "waiting", kind);
  assert.equal(M.taskStatus({ state: "open", holder: { kind: "member", member: me } }, me), "you");
  assert.equal(M.taskStatus({ state: "open", holder: { kind: "member", member: "mem_other" } }, me), "queued", "another member's");
  assert.equal(M.taskStatus({ ...open, state: "later", claim: { thread: "t" } }, me), "later");
  assert.equal(M.taskStatus({ ...open, state: "closed", stuck: { reason: "x" } }, me), "closed");
  assert.equal(M.taskStatus({ ...open, state: "dropped" }, me), "dropped");
  // The row wins over the hub's word; with no row, the hub's word; with neither, its state alone.
  assert.equal(M.taskStatusOf({ ...open, claim: { thread: "t" } }, { task_status: "queued" }, me), "in_progress");
  assert.equal(M.taskStatusOf(null, { task_status: "closed" }, me), "closed");
  assert.equal(M.taskStatusOf(undefined, { task_status: "nonsense", state: "dropped" }, me), "dropped");
  assert.equal(M.taskStatusOf(null, null, me), null);
  // Every status has its look: words, a tone, and an outline icon (the ring for in progress).
  for (const [st, look] of Object.entries(M.TASK_LOOK)) {
    assert.ok(look.label && !look.label.includes("·") && !/_/.test(look.label), st);
    assert.ok(look.icon === null ? st === "in_progress" : look.icon.startsWith("i-"), st);
  }
  assert.equal(M.TASK_LOOK.you.label, "On you");
  assert.equal(M.TASK_LOOK.closed.label, "Done");
});

test("a chip's state: a task labelled where it stands, a thread marked only while it runs", () => {
  const st = M.chipState("item", { state: "open", holder: { kind: "agent" }, claim: { thread: "t" } }, null, null);
  assert.deepEqual([st.key, st.look.label, st.look.icon, st.labelled], ["in_progress", "In progress", null, true]);
  assert.equal(M.chipState("task", null, { task_status: "stuck" }, null).key, "stuck");
  const running = M.chipState("thread", { state: "running" }, null, null);
  assert.deepEqual([running.key, running.look.icon, running.labelled], ["running", null, false]);
  assert.equal(M.chipState("thread", { state: "warm" }, null, null), null);
  assert.equal(M.chipState("thread", null, { state: "running" }, null).key, "running");
  assert.equal(M.chipState("outcome", { state: "open" }, null, null), null);
  assert.equal(M.chipLabel("Fix drag", "task", "In progress"), "Fix drag, task, in progress");
  assert.equal(M.chipLabel("Payments", "thread", null), "Payments, thread");
});

test("a thread's kind, live state and label; an outcome's counts across its parts", () => {
  const hive = { project_role: "hive" };
  const workhorse = { project_role: "workhorse", name: "workhorse" };
  assert.equal(M.threadKindOf({ project: null }, null), "thread");
  assert.equal(M.threadKindOf({ project: "p", role: "r" }, hive), "discussion");
  assert.equal(M.threadKindOf({ project: "p", role: "r" }, workhorse), "worker");
  assert.equal(M.threadKindOf({ project: "p", origin: { kind: "member" } }, null), "discussion");
  assert.equal(M.threadKindLabel("worker", "workhorse"), "Workhorse thread");
  assert.equal(M.threadKindLabel("discussion", "hive"), "Discussion");
  assert.equal(M.threadLive("running", true), "running");
  assert.equal(M.threadLive("warm", true), "needs");
  assert.deepEqual(M.THREAD_LOOK.needs, { label: "Waiting on you", tone: "attention", icon: "i-ask" }, "UX-49: never the retired Needs you");
  assert.equal(M.threadLive("archived"), "archived");
  assert.equal(M.threadLive("asleep"), "quiet");
  assert.equal(M.lastAt({ last_turn: { at: 5 }, last_at: 9 }), 5);
  assert.equal(M.lastAt({ last_at: 9 }), 9);

  const items = [
    { outcome: "o", state: "open", holder: { kind: "agent" }, claim: { thread: "t" } },
    { outcome: "o", state: "open", holder: { kind: "agent" } },
    { outcome: "part", state: "open", holder: { kind: "member", member: "me" } },
    { outcome: "part", state: "later", holder: { kind: "agent" } },
    { outcome: "o", state: "open", holder: { kind: "agent" }, stuck: { reason: "x" } },
    { outcome: "part", state: "closed", holder: { kind: "agent" } },
    { outcome: "o", state: "dropped", holder: { kind: "agent" } },
    { outcome: "elsewhere", state: "closed", holder: { kind: "agent" } },
  ];
  const c = M.outcomeCounts(items, new Set(["o", "part"]), "me");
  assert.deepEqual(c, { in_progress: 1, queued: 1, waiting: 2, stuck: 1, closed: 1, dropped: 1 });
  const cells = M.countCells(c);
  assert.deepEqual(cells.map((x) => x.label), ["In progress", "Queued", "Waiting", "Stuck", "Closed", "Dropped"]);
  assert.equal(cells.find((x) => x.key === "stuck").strong, true, "stuck stands out when there is any");
  assert.deepEqual(M.countCells(M.NO_COUNTS), [], "no tasks: no cells (the card says so)");
  assert.equal(M.countCells({ ...M.NO_COUNTS, closed: 2 }).some((x) => x.key === "dropped"), false, "Dropped only when there is any");
});

test("a card's words: times, schedules, states, and no raw id or mid-dot", () => {
  const now = Date.UTC(2026, 11, 9, 12, 0, 0);
  assert.equal(M.agoWords(now - 10_000, now), "just now");
  assert.equal(M.agoWords(now - 4 * 60_000, now), "4 min ago");
  assert.equal(M.agoWords(now - 3 * 3_600_000, now), "3 h ago");
  assert.equal(M.agoWords(now - 2 * 86_400_000, now), "2 d ago");
  assert.match(M.agoWords(now - 30 * 86_400_000, now), /^\d{1,2} [A-Z][a-z]{2,3}$/);
  assert.equal(M.agoWords(0, now), "");
  assert.equal(M.scheduleWords({ kind: "every", interval: 86_400_000 }), "Every day");
  assert.equal(M.scheduleWords({ kind: "every", interval: 2 * 3_600_000 }), "Every 2 h");
  assert.equal(M.scheduleWords({ kind: "at", at: { times: [540], days: ["mon", "fri"] } }), "Mon, Fri at 09:00");
  assert.equal(M.scheduleWords({ kind: "manual" }), "By hand");
  assert.equal(M.scheduleWords({ kind: "at", at: { times: [480] } }), "Daily at 08:00");
  assert.equal(M.scheduleWords({ kind: "on", event: "item.closed" }), "On item.closed");
  assert.equal(M.projectStateLabel("paused"), "Paused");
  assert.equal(M.outcomeStateLabel("done"), "Closed");
  assert.equal(M.askStateLabel("open"), "Waiting on you");
  assert.equal(M.routineStateLabel("on"), "On");
  assert.equal(M.wikiStateLabel({ pinned: true, version: 3 }), "Pinned");
  assert.equal(M.wikiStateLabel({ stale: true, pinned: true }), "Stale");
  assert.equal(M.wikiStateLabel({ version: 4 }), "v4");
  const id = "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV";
  assert.equal(M.cleanWords(`Waits on ${id} · then   ships`, (x) => (x === id ? "Fix drag" : "")), "Waits on Fix drag then ships");
  assert.equal(M.cleanWords(`See thr_01ARZ3NDEKTSV4RRFFQ69G5FAW now`), "See now");
  // Any of the record's ids, not only the chips' kinds: a rule's, a channel's, a sandbox's.
  for (const raw of ["rul_01ARZ3NDEKTSV4RRFFQ69G5FAV", "bch_01ARZ3NDEKTSV4RRFFQ69G5FAV", "sbx_01ARZ3NDEKTSV4RRFFQ69G5FAV", "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV"]) {
    assert.equal(M.cleanWords(`Under ${raw} today`), "Under today", raw);
  }
  // Markdown's marks go, their words stay; an id dropped from code ticks leaves no empty ticks.
  assert.equal(M.cleanWords("**Branch** `feat/x` on [main](https://example.com) with ~~old~~ notes"), "Branch feat/x on main with old notes");
  assert.equal(M.cleanWords("Reviewed `itm_01ARZ3NDEKTSV4RRFFQ69G5FAV` today"), "Reviewed today");
  assert.equal(M.cleanWords("## Results\n- one\n2. two\n> quoted"), "Results one two quoted");
  assert.equal(M.cleanWords("| step | result |\n|---|---|\n| build | exit 0 |"), "step result build exit 0");
  assert.equal(M.cleanWords("A well-known co-op - not a list"), "A well-known co-op - not a list");
  for (const label of Object.values(M.KIND_LABEL)) assert.ok(!label.includes("_"), label);
});

/** The middle of the first element the expression finds. */
const centre = (app, expression) => app.run(`(() => { const e = ${expression}; e.scrollIntoView({ block: "center" }); const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);

/** A mouse moved onto the element (and kept there). */
async function hover(app, expression) {
  const at = await centre(app, expression);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
}

/** The mouse moved off to an empty corner. */
const away = (app) => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 890 });

/** A finger's tap at the middle of the element. */
async function tap(app, expression) {
  const at = await centre(app, expression);
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}

/** A box as wide as the screen, padded as a thread's pane is: where a reference bar is drawn at a viewport's width. */
const WIDE = `(document.querySelector('#hwide') ?? (() => { const b = document.createElement('div'); b.id = 'hwide'; b.className = 'th'; b.style.cssText = 'position:fixed;top:80px;left:0;right:0;z-index:5;padding:12px 16px'; document.body.append(b); return b; })())`;

/** Words drawn where a test reads them: a thread's box (`.th`, so its files open), fixed in view above the app. */
const BOX = `(document.querySelector('#hbox') ?? (() => { const b = document.createElement('div'); b.id = 'hbox'; b.className = 'th'; b.style.cssText = 'position:fixed;top:120px;left:420px;width:520px;z-index:5;padding:12px;background:#888'; document.body.append(b); return b; })())`;

const CARD = `document.querySelector('[data-slot=hover-card-content].ehc[data-open]')`;
const cardText = `(${CARD})?.textContent ?? ''`;
/**
 * How the open card's title and two-line clamps compute: the title 600 and wrapping, in the facts' colour (`--text`,
 * not the labels' `--text-2`); any clamp that does not wrap is listed.
 */
const typeOf = `(() => { const c = ${CARD}; const t = getComputedStyle(c.querySelector('.eht')); const dd = c.querySelector('.ehf dd'); const dt = c.querySelector('.ehf dt'); const text = dd ? t.color === getComputedStyle(dd).color && (!dt || t.color !== getComputedStyle(dt).color) : t.color !== getComputedStyle(c.querySelector('.ehk')).color; return { title: { weight: t.fontWeight, space: t.whiteSpace, text }, clamps: [...c.querySelectorAll('.ehl2, .ehl3')].filter((e) => getComputedStyle(e).whiteSpace !== 'normal').map((e) => e.className + ': ' + getComputedStyle(e).whiteSpace) }; })()`;

test("chips show live state in a message, in an agent's words and in a reference bar; one card previews each, never for a tap", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const outcome = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
    const discussion = rows(app.hub, "thread").find((t) => t.title === "Client address in the dashboard");
    assert.ok(outcome && discussion, "the lean seed's outcome and discussion");
    const project = outcome.project;
    const projectName = rows(app.hub, "project").find((p) => p.id === project).name;
    const task = cmd(app.hub, "item.file", { project, outcome: outcome.id, title: "Wire the hover card", closes_on: { kind: "manual" } }).result.output.item;
    const done = cmd(app.hub, "item.file", { project, outcome: outcome.id, title: "Read the hover docs", closes_on: { kind: "manual" } }).result.output.item;
    assert.ok(cmd(app.hub, "item.close", { item: done, proof: { kind: "manual", note: "Read the whole page" } }).ok);
    assert.ok(cmd(app.hub, "wiki.write", { project, slug: "hover-cards", title: "Hover cards", summary: "How chips preview what they name", body: "One card.", change_summary: "Written" }).ok);
    const wiki = rows(app.hub, "wiki_page").find((w) => w.slug === "hover-cards").id;
    const routine = cmd(app.hub, "routine.create", { scope: { kind: "project", project }, name: "Morning sweep", when: { kind: "every", interval: 86_400_000 }, does: { kind: "turn", text: "Sweep" } }).result.output;
    const routineId = typeof routine === "string" ? routine : (routine.routine ?? routine.id ?? rows(app.hub, "routine").find((r) => r.name === "Morning sweep").id);
    cmd(app.hub, "board.create_channel", { project, path: "waves/hover" });
    assert.ok(cmd(app.hub, "board.task_create", { project, channel: "waves/hover", text: "Chip hover ready\nThe card shows each task's state." }).ok);
    const postRow = rows(app.hub, "board_post").find((p) => p.path === "waves/hover");
    const post = postRow.id;
    // The hub keeps a board task's state as `TaskState` (waiting, ready, claimed, ...): the card says it in the board's words.
    const TASK_WORDS = { waiting: "Waiting", ready: "Ready", claimed: "Claimed", blocked: "Held", completed: "Done", failed: "Failed", canceled: "Canceled" };
    const postState = TASK_WORDS[postRow.task?.state];
    assert.ok(postState, `a board task's state: ${J(postRow.task)}`);
    const raised = cmd(app.hub, "ask.raise", { thread: discussion.id, title: "Which delay?", context: "The card opens after a pause; pick how long.", blocking: false, parts: [{ id: "d", kind: "choice", question: "Which delay?", required: true, options: [{ id: "a", label: "Short", consequence: "." }, { id: "b", label: "Long", consequence: "." }] }] });
    const ask = raised.result.output.ask.id;

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(discussion.id)} } })`);
    await app.until(`!!document.querySelector('.th')`);

    step("an agent's words and a member's message each draw the task's chip, Queued");
    const said = `Working on ${task}, then ${done}. See ${discussion.id}, ${outcome.id}, ${project}, ${ask}, ${wiki}, ${routineId} and ${post}.`;
    await app.run(`(() => { const th = ${BOX}; const w = document.createElement('div'); w.id = 'hw'; th.append(w); window.__hw = __pillWords.mount(w, { text: ${J(said)}, thread: ${J(discussion.id)} }); const s = document.createElement('div'); s.id = 'hs'; th.append(s); window.__hs = __pillSent.mount(s, ${J(`Look at [[pill:ref:item:${task}]] now`)}, [{ kind: "task", id: ${J(task)}, title: "Wire the hover card", project: ${J(project)}, project_name: ${J(projectName)} }]); const i = document.createElement('div'); i.id = 'hi'; th.append(i); window.__hi = __pillSent.mount(i, ${J(`Also ${task} and ${done}`)}); return true; })()`);
    const wordsChip = (id) => `document.querySelector('#hw .ech[data-entity=${id}]')`;
    const sentChip = `document.querySelector('#hs .utx .ech[data-entity=${task}]')`;
    const barChip = `document.querySelector('#hs .acb[data-entity=${task}]')`;
    // A member's message naming the tasks by their bare ids: no link of the hub's (`sure`), so a chip only once it resolves.
    const idChip = (id) => `document.querySelector('#hi .utx .ech[data-entity=${id}]')`;
    await app.until(`${wordsChip(task)}?.dataset.state === 'queued' && ${sentChip}?.dataset.state === 'queued' && ${barChip}?.dataset.state === 'queued'`, 20_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`document.querySelector('#hw').innerHTML + ' || ' + document.querySelector('#hs').innerHTML`)}`);
    });
    const chipFacts = (sel) => app.run(`(() => { const c = ${sel}; return { label: c.querySelector('.echs')?.textContent ?? '', aria: c.getAttribute('aria-label'), title: c.hasAttribute('title'), ring: !!c.querySelector('.run.mv'), icon: c.querySelector('svg use')?.getAttribute('href') ?? '' }; })()`);
    for (const sel of [wordsChip(task), sentChip, barChip]) {
      const f = await chipFacts(sel);
      assert.equal(f.label, "Queued", J(f));
      assert.equal(f.title, false, "no browser tooltip over the card");
      assert.equal(f.icon, "#i-clock", J(f));
    }
    assert.equal((await chipFacts(wordsChip(task))).aria, "Wire the hover card, task, queued");
    await app.until(`${wordsChip(done)}?.dataset.state === 'closed'`, 20_000);
    assert.equal((await chipFacts(wordsChip(done))).label, "Done");
    step("an id-only chip in a member's message: the task's title and Queued; a closed task's title and Done");
    await app.until(`${idChip(task)}?.dataset.state === 'queued' && ${idChip(done)}?.dataset.state === 'closed'`, 20_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`document.querySelector('#hi').innerHTML`)}`);
    });
    const idText = (id) => app.run(`${idChip(id)}?.querySelector('.echt')?.textContent ?? ''`);
    assert.equal(await idText(task), "Wire the hover card");
    assert.equal(await idText(done), "Read the hover docs");
    assert.equal((await chipFacts(idChip(done))).label, "Done");
    assert.ok(!RAW_ID.test(await app.run(`document.querySelector('#hi').textContent`)), "no raw id where a chip stands");

    step("claimed, every chip says In progress at once, with the ring");
    assert.ok(cmd(app.hub, "item.claim", { item: task, thread: discussion.id, lease: 3_600_000 }).ok);
    await app.until(`${wordsChip(task)}?.dataset.state === 'in_progress' && ${sentChip}?.dataset.state === 'in_progress' && ${barChip}?.dataset.state === 'in_progress' && ${idChip(task)}?.dataset.state === 'in_progress'`, 20_000);
    for (const sel of [wordsChip(task), sentChip, barChip, idChip(task)]) {
      const f = await chipFacts(sel);
      assert.equal(f.ring, true, J(f));
      assert.equal(f.label, "In progress", J(f));
    }

    step("hovering the task opens one card: its kind, project, state and who has it");
    await hover(app, wordsChip(task));
    await app.until(`(${cardText}).includes('Wire the hover card')`, 5_000);
    const taskCard = await app.run(cardText);
    for (const words of ["Task", projectName, "In progress", "Companion app v1"]) assert.ok(taskCard.includes(words), `${words}: ${taskCard}`);
    assert.equal(await app.run(`document.querySelectorAll('[data-slot=hover-card-content].ehc').length`), 1, "one card for every chip");
    assert.ok(!RAW_ID.test(taskCard) && !taskCard.includes("·"), taskCard);
    const box = await app.run(`(() => { const c = ${CARD}; const s = getComputedStyle(c); return { w: c.getBoundingClientRect().width, radius: s.borderTopLeftRadius, bg: s.backgroundColor }; })()`);
    assert.ok(box.w >= 280 && box.w <= 320, J(box));
    assert.equal(box.radius, "12px");

    step("closed, the chips say Done and the card says when and with what proof");
    assert.ok(cmd(app.hub, "item.close", { item: task, proof: { kind: "manual", note: "Shipped in the morning build" } }).ok);
    await app.until(`${wordsChip(task)}?.dataset.state === 'closed' && ${sentChip}?.dataset.state === 'closed' && ${barChip}?.dataset.state === 'closed' && ${idChip(task)}?.dataset.state === 'closed'`, 20_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`JSON.stringify([${wordsChip(task)}, ${sentChip}, ${barChip}, ${idChip(task)}].map((c) => c ? c.dataset.state ?? null : 'gone'))`)}`);
    });
    assert.equal(await idText(task), "Wire the hover card", "the id-only chip keeps its title once the row has left");
    assert.equal((await chipFacts(idChip(task))).label, "Done");
    await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.until(`!${CARD}`, 3_000);
    await away(app);
    await new Promise((r) => setTimeout(r, 300));
    await hover(app, wordsChip(task));
    await app.until(`(${cardText}).includes('Shipped in the morning build')`, 5_000).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(cardText)}`); });
    assert.ok((await app.run(cardText)).includes("Done"));

    step("Escape closes it; moving away closes it");
    await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.until(`!${CARD}`, 3_000);
    await hover(app, wordsChip(discussion.id));
    await app.until(`(${cardText}).includes(${J(discussion.title)})`, 5_000);
    const threadCard = await app.run(cardText);
    assert.ok(/Discussion|thread/i.test(threadCard), threadCard);
    assert.ok(/Last message|Started|No messages yet/.test(threadCard), threadCard);
    assert.ok(!/claude-|gpt-|gemini-/.test(threadCard), `a model in words, never its id: ${threadCard}`);
    // The title is the card's own (600, --text, up to two lines): the app's scoped one-line grey `.l2` never reaches it.
    assert.deepEqual(await app.run(typeOf), { title: { weight: "600", space: "normal", text: true }, clamps: [] }, "the thread card's title and clamps");
    await away(app);
    await app.until(`!${CARD}`, 3_000);

    step("a chip taken from under the mouse (its message redrawn) says no pointerout: its card still closes");
    await app.run(`(() => { const c = ${wordsChip(discussion.id)}.cloneNode(true); c.id = 'hgone'; ${BOX}.append(c); return true; })()`);
    await hover(app, `document.querySelector('#hgone')`);
    await app.until(`(${cardText}).includes(${J(discussion.title)})`, 5_000);
    await app.run(`(document.querySelector('#hgone').remove(), true)`);
    await away(app);
    await app.until(`!${CARD}`, 3_000);

    step("focus moving anywhere else (a field, a dialog) closes the card, so it never keeps Escape from it");
    await hover(app, wordsChip(discussion.id));
    await app.until(`!!${CARD}`, 5_000);
    await app.run(`(() => { const f = document.createElement('input'); f.id = 'hfocus'; f.setAttribute('aria-label', 'Elsewhere'); document.body.append(f); f.focus(); return true; })()`);
    await app.until(`!${CARD}`, 3_000);
    await app.run(`(document.querySelector('#hfocus').remove(), true)`);
    await away(app);

    step("every other kind: an outcome's counts, a project's work, an ask, a wiki page, a routine, a board post");
    const kinds = [
      [outcome.id, ["Outcome", "Companion app v1", "Closed"]],
      [project, ["Project", projectName, "Open outcomes"]],
      [ask, ["Ask", "Which delay?", "Waiting on you"]],
      [wiki, ["Wiki", "Hover cards", "How chips preview what they name"]],
      [routineId, ["Routine", "Morning sweep", "Every day"]],
      [post, ["Board", "waves/hover", "Chip hover ready", postState]],
    ];
    for (const [id, want] of kinds) {
      await app.until(`!!${wordsChip(id)}`, 10_000).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(`document.querySelector('#hw').innerHTML`)}`); });
      await hover(app, wordsChip(id));
      await app.until(`(() => { const t = ${cardText}; return ${J(want)}.every((w) => t.includes(w)); })()`, 8_000).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(cardText)}`); });
      const text = await app.run(cardText);
      assert.ok(!RAW_ID.test(text) && !text.includes("·"), `${id}: ${text}`);
      const type = await app.run(typeOf);
      assert.deepEqual(type.title, { weight: "600", space: "normal", text: true }, `${id}: its title: ${J(type)}`);
      assert.deepEqual(type.clamps, [], `${id}: every two-line clamp wraps: ${J(type)}`);
      assert.equal(await app.run(`${wordsChip(id)}.hasAttribute('title')`), false);
    }
    await away(app);
    await app.until(`!${CARD}`, 3_000);

    step("a tap opens what the chip names and never the card");
    const before = await app.run(`location.hash`);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await tap(app, wordsChip(project));
    await new Promise((r) => setTimeout(r, 700));
    assert.equal(await app.run(`!!${CARD}`), false, "no card for a touch");
    await app.until(`location.hash !== ${J(before)} && !location.hash.includes('/t/')`, 5_000).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(`location.hash`)}`); });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });

    step("in Light, the card is the light surface");
    await app.run(`(window.__hw.stop(), window.__hs(), window.__hi(), true)`);
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper#/p/${project}/t/${discussion.id}` });
    await app.until(`typeof __pill !== 'undefined' && document.querySelector('.scr')?.dataset.mode === 'paper' && !!document.querySelector('.th')`, 20_000);
    await app.run(`(() => { const w = document.createElement('div'); w.id = 'hw'; ${BOX}.append(w); window.__hw = __pillWords.mount(w, { text: ${J(`Done: ${task}`)}, thread: ${J(discussion.id)} }); return true; })()`);
    await app.until(`${wordsChip(task)}?.dataset.state === 'closed'`, 20_000);
    await hover(app, wordsChip(task));
    await app.until(`(${cardText}).includes('Wire the hover card')`, 5_000);
    const light = await app.run(`getComputedStyle(${CARD}).backgroundColor`);
    assert.notEqual(light, box.bg, `Light's surface (${light}) is not Dark's (${box.bg})`);
    await away(app);

    step("at 834 and on a phone, a long task's chip in a reference bar keeps its state whole, inside the bar");
    const long = cmd(app.hub, "item.file", { project, outcome: outcome.id, title: "Wire the hover card to every chip in every thread and reference bar", closes_on: { kind: "manual" } }).result.output.item;
    assert.ok(cmd(app.hub, "item.stuck", { item: long, reason: "The ref bar is narrow on a phone." }).ok);
    for (const [w, h] of [[834, 1194], [390, 844]]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 2, mobile: w <= 600 });
      await app.run(`(() => { window.__hs?.(); document.querySelector('#hs')?.remove(); const s = document.createElement('div'); s.id = 'hs'; ${WIDE}.append(s); window.__hs = __pillSent.mount(s, "See these", [{ kind: "task", id: ${J(long)}, title: "Wire the hover card to every chip in every thread and reference bar", project: ${J(project)}, project_name: ${J(projectName)} }, { kind: "task", id: ${J(done)}, title: "Read the hover docs", project: ${J(project)}, project_name: ${J(projectName)} }]); return true; })()`);
      const bar = (id) => `document.querySelector('#hs .acb[data-entity=${id}]')`;
      await app.until(`${bar(long)}?.dataset.state === 'stuck' && ${bar(done)}?.dataset.state === 'closed'`, 20_000).catch(async (e) => {
        throw new Error(`${e.message}: ${w}: ${await app.run(`JSON.stringify([...document.querySelectorAll('#hs .acb')].map((b) => [b.dataset.entity, b.dataset.state ?? null, b.textContent]))`)}`);
      });
      const fit = await app.run(`(() => {
        const vw = document.documentElement.clientWidth, out = [];
        if (document.documentElement.scrollWidth > vw + 1) out.push('the page scrolls sideways by ' + (document.documentElement.scrollWidth - vw));
        for (const [id, want] of [[${J(long)}, 'Stuck'], [${J(done)}, 'Done']]) {
          const b = document.querySelector('#hs .acb[data-entity=' + id + ']'), li = b.closest('li'), s = b.querySelector('.echs');
          const lr = li.getBoundingClientRect(), sr = s.getBoundingClientRect();
          if (s.textContent !== want) out.push(id + ' says ' + s.textContent);
          if (s.scrollWidth > s.clientWidth + 1 || sr.width < 10) out.push(want + ' cut: ' + sr.width);
          if (sr.right > lr.right + 0.5 || sr.left < lr.left - 0.5) out.push(want + ' outside its pill: ' + sr.left + '..' + sr.right + ' of ' + lr.left + '..' + lr.right);
          if (lr.right > vw + 0.5) out.push(want + "'s pill ends past the screen: " + lr.right + '/' + vw);
          if (b.scrollWidth > b.clientWidth + 1) out.push(want + "'s pill overflows by " + (b.scrollWidth - b.clientWidth));
        }
        return out;
      })()`);
      assert.deepEqual(fit, [], `${w}: ${J(fit)}`);
    }
  } finally {
    await app.close();
  }
});

test("an id-only chip a hover card read live stays hidden once the hub says it is gone, past the resolver's minute", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const outcome = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
    const discussion = rows(app.hub, "thread").find((t) => t.title === "Client address in the dashboard");
    assert.ok(outcome && discussion, "the lean seed's outcome and discussion");
    const project = outcome.project;
    // A board post: the device's copy never keeps a row of one, so only the hub ever says what it is.
    cmd(app.hub, "board.create_channel", { project, path: "waves/gone" });
    assert.ok(cmd(app.hub, "board.task_create", { project, channel: "waves/gone", text: "Gone soon\nThe hub stops resolving this post." }).ok);
    const post = rows(app.hub, "board_post").find((p) => p.path === "waves/gone").id;
    // The hub's answers for the post, until it is made to leave the post out (deleted, or sealed away from the member).
    await app.run(`(() => { const p = __pill.the(); const o = p.read.bind(p); window.__goneIds = []; window.__realNow = Date.now; window.__skew = 0; Date.now = () => window.__realNow() + window.__skew; p.read = (n, a) => (n === 'entities.resolve' && (a?.ids ?? []).some((i) => window.__goneIds.includes(i)) ? o(n, a).then((r) => { const e = { ...(r?.entities ?? {}) }; for (const i of window.__goneIds) delete e[i]; return { ...r, entities: e }; }) : o(n, a)); return true; })()`);
    try {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(discussion.id)} } })`);
      await app.until(`!!document.querySelector('.th')`);
      const mount = `(() => { window.__hg?.(); document.querySelector('#hg')?.remove(); const s = document.createElement('div'); s.id = 'hg'; ${BOX}.append(s); window.__hg = __pillSent.mount(s, ${J(`See ${post} for it`)}); return true; })()`;
      const chip = `document.querySelector('#hg .utx .ech[data-entity=${post}]')`;

      step("named by its bare id: a chip with the post's title, from the hub's answer");
      await app.run(mount);
      await app.until(`!!${chip}`, 20_000).catch(async (e) => {
        throw new Error(`${e.message}: ${await app.run(`document.querySelector('#hg')?.innerHTML ?? 'none'`)}`);
      });
      const live = await app.run(`${chip}.querySelector('.echt').textContent`);
      assert.ok(live && !RAW_ID.test(live), `a title, not the raw id: ${live}`);

      step("a hover card reads it live, asked after the chip's read");
      await hover(app, chip);
      await app.until(`(${cardText}).length > 0 && __pillEntities.entityDetail(${J(post)})?.title === ${J(live)}`, 10_000);
      await away(app);

      step("the hub leaves it out; a minute on, the chip drawn anew asks and is hidden, never the card's title");
      await app.run(`(window.__goneIds.push(${J(post)}), window.__skew = 61_000, true)`);
      assert.equal(await app.run(`__pillEntities.entityOf(${J(post)}) === undefined`), true, "the resolver's fresh answer lapsed");
      await app.run(mount);
      await app.until(`__pillEntities.entityOf(${J(post)}) === null && !${chip}`, 15_000).catch(async (e) => {
        throw new Error(`${e.message}: ${await app.run(`JSON.stringify({ known: __pillEntities.entityOf(${J(post)}) ?? 'undefined', html: document.querySelector('#hg')?.innerHTML ?? 'none' })`)}`);
      });
      assert.ok((await app.run(`document.querySelector('#hg').textContent`)).includes(post), "its words, as written");

      step("another minute on, the hub's null lapsed too and every chip redrawn: never a chip of it again");
      await app.run(`(() => { window.__chipBack = false; window.__chipObs = new MutationObserver(() => { if (${chip}) window.__chipBack = true; }); window.__chipObs.observe(document.body, { childList: true, subtree: true }); window.__skew = 122_000; return true; })()`);
      assert.equal(await app.run(`__pillEntities.entityOf(${J(post)}) === undefined`), true, "the hub's no has lapsed");
      assert.equal(await app.run(`__pillEntities.entityDetail(${J(post)})?.title ?? null`), live, "the card still keeps its live answer");
      await app.run(`__pillEntities.resolveIds([${J(discussion.id)}, ${J(outcome.id)}]).then(() => true)`);
      await new Promise((r) => setTimeout(r, 1000));
      assert.deepEqual(await app.run(`({ back: window.__chipBack, chip: !!${chip} })`), { back: false, chip: false });
    } finally {
      await app.run("(window.__chipObs?.disconnect(), window.__hg?.(), window.__realNow && (Date.now = window.__realNow), true)").catch(() => {});
    }
  } finally {
    await app.close();
  }
});
