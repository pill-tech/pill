// A chip of an ask opens that ask on a screen of its own (`#/p/<project>/needs/<ask>`), answered or not: what it
// asked (a question in words too), every option with the one chosen marked, what was answered and its comment, and
// "Not answered" for an optional part left blank, with nothing left to type in. The copy lets an answered or
// withdrawn ask go, so it is read from the hub (`record.rows`). Back returns to the thread the chip was pressed in
// (the browser's Back too); opened by its address, Back goes to the Inbox. An open ask is answered there and stays,
// showing the answer, with no blank screen between; answered while the record cannot be read, nothing is answerable
// and it says so until it is read. A closed ask read before shows at once and is read again behind it. A Home ask
// opens on Home, and another project's in that project. Every kind of part reads on it. An ask that is not there says
// so. An answer given before the screen opened (the line down) shows it read only, saying it is on its way, until the
// hub has it; a refused answer makes it answerable again; an ask gone while it settles is not found; an ask that is not
// the member's says why it is only read. An ask the device's copy never held (the line behind while it was raised),
// answered on its screen, one part or several in one step, shows as the hub took it: nothing answerable from the hub's
// yes until the record is read again, and a read that fails says so and is tried again when the line is back. A chip of
// a thread the hub no longer has stays its words, a minute on too. At 1440, 834 and 390, in Dark and in Light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp as openDemo } from "./browser.mjs";
import { bareControls } from "./controls.mjs";
import { hubPid } from "./hub-pid.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
/** A command as the member; refused, what the hub said, as `{ ok: false, said }`. */
const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    return { ok: false, said: `${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 1500) };
  }
};
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
/**
 * The demo as this file needs it: room on This Mac for the discussions it makes beside the seed's own first turns.
 * An ask answered here wakes its discussion, and that turn, with the member's message after it, must not wait for a
 * slot longer than a chip is looked for. More than `WAKE_ROOM` (test/browser.mjs), less than the rich seed's 96; set
 * inside `openApp`'s start, so a refused one stops the demo and Chrome before it is thrown.
 */
const ROOM = 64;
const openApp = ({ signal, ...opts }) => openDemo({ ...opts, room: ROOM, signal });
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await new Promise((r) => setTimeout(r, 120));
  }
};

const CONTEXT = "The spring launch needs a venue and a name before Friday, when the events team closes bookings.";
const MISSING = "ask_01ARZ3NDEKTSV4RRFFQ69G5FA9";

/** An ask raised in `thread` by the member, by its title: its row once the hub has it. */
function raise(hub, thread, title, parts) {
  const out = cmd(hub, "ask.raise", { thread, title, context: CONTEXT, parts });
  assert.ok(out.ok !== false, J(out).slice(0, 400));
  const ask = rows(hub, "ask").find((a) => a.title === title);
  assert.ok(ask, `${title} raised`);
  return ask.id;
}
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);
const answer = (hub, ask, part, value, note) => {
  const out = cmd(hub, "ask.answer", { ask, part, value, ...(note ? { note } : {}) });
  assert.ok(out.ok !== false, J(out).slice(0, 400));
};

/** The three asks every run needs: one answered (two parts answered, an optional one left blank), one withdrawn, one open. */
function seedAsks(hub, project, tag) {
  // A discussion of the project's, the member's own: it takes messages, so a chip can be sent in it.
  const made = cmd(hub, "thread.create", { project, title: `Launch planning ${tag}`, harness: "claude-code" });
  assert.ok(made.ok !== false, J(made).slice(0, 400));
  const thread = rows(hub, "thread").find((t) => t.project === project && t.title === `Launch planning ${tag}`)?.id;
  assert.ok(thread, "a discussion of the project");
  const answered = raise(hub, thread, `Plan the launch ${tag}`, [
    {
      id: "venue",
      kind: "choice",
      question: "Which venue for the launch?",
      options: [
        { id: "hall", label: "The old hall", consequence: "Seats 200, costs more." },
        { id: "roof", label: "The roof terrace", consequence: "Cheaper, weather permitting." },
      ],
      recommended: "hall",
    },
    { id: "extra", kind: "text", question: "Anything to tell the caterers?", required: false },
    { id: "name", kind: "text", question: "What should the evening be called?" },
  ]);
  answer(hub, answered, "venue", { kind: "chosen", options: ["roof"] }, "Cheaper, and the view is better.");
  answer(hub, answered, "name", { kind: "text", text: "Harbour Nights\nA spring launch on the water" });
  assert.equal(askRow(hub, answered)?.state, "answered", "every required part answered");

  const withdrawn = raise(hub, thread, `Book a photographer ${tag}`, [{ id: "who", kind: "choice", question: "Which photographer?", options: [{ id: "ana", label: "Ana", consequence: "Portraits, booked for the evening." }, { id: "ben", label: "Ben", consequence: "Candid shots, half the evening." }] }]);
  const w = cmd(hub, "ask.withdraw", { ask: withdrawn, note: "The venue includes one." });
  assert.ok(w.ok !== false, J(w).slice(0, 400));
  assert.equal(askRow(hub, withdrawn)?.state, "withdrawn");

  const open = raise(hub, thread, `Pick the release day ${tag}`, [
    { id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }], recommended: "fri" },
  ]);
  return { thread, answered, withdrawn, open };
}

const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
/** The sidebar's one Back (desktop and iPad), beside which an ask draws no Back of its own (#38479). */
const SB = "document.querySelector('.app.r27 > .sh > .sh-back')";
const inputs = (id) => `${view(id)}.querySelectorAll('input:not([type=hidden]), textarea, select, [contenteditable=true], [contenteditable=""]').length`;
const noOverflow = `(() => { const d = document.documentElement; const m = document.querySelector('.main.akv'); return d.scrollWidth <= innerWidth + 1 && (!m || m.scrollWidth <= m.clientWidth + 1); })()`;
const chip = (id) => `document.querySelector(${J(`.th .me .ech[data-entity="${id}"]`)})`;
/**
 * What the hub's row of a `kind` says (`said`), for a failure to say alongside what the page had. Read with a time
 * limit, and never thrown from: a test can fail while it holds the hub paused (`SIGSTOP`), and a read left waiting on it
 * would hold the whole file, its timeout and its `finally` (which lets the hub go) with it. Not read, why (`unread`), and
 * the failure is still said.
 */
const hubRow = (hub, kind, id, said) => {
  try {
    const out = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub], { timeout: 5_000, stdio: ["ignore", "pipe", "pipe"] }).toString());
    if (!Array.isArray(out?.result)) return { unread: `no rows: ${J(out).slice(0, 160)}` };
    const row = out.result.map((r) => r?.row).find((r) => r?.id === id);
    if (!row) return { unread: `no such ${kind}` };
    return said(row);
  } catch (err) {
    return { unread: String(err?.message ?? err).slice(0, 200) };
  }
};
/** The hub's row of a thread, said when a chip is out of reach. */
const hubThread = (hub, id) => hubRow(hub, "thread", id, (row) => ({ state: row.state, turn: row.turn ?? null, last_turn: row.last_turn ?? null, queued: Array.isArray(row.queued) ? row.queued.length : 0 }));
/** The hub's row of an ask, said when its screen does not come to show it as it ended. */
const hubAsk = (hub, id) => hubRow(hub, "ask", id, (row) => ({ state: row.state, rev: row.rev ?? null, parts: (row.parts ?? []).map((p) => ({ id: p.id, answered: !!p.answer })) }));
/**
 * Waits until a chip of `id` is drawn in the open thread and brings it into view. The thread draws only the turns
 * near what is on screen (a virtual list): an agent's reply or an ask's card below the message can take it out of the
 * page, so the list is scrolled up until the chip is drawn, as the reader scrolls (a wheel first, so the thread lets go
 * of its end), and from the end again once it reaches the top. Each step waits a moment (`REACH_STEP_MS`) for the list
 * to draw where it now is, as a reader's eye does: a step on every look can leave a slow page no time to draw the turns
 * at the end before it is scrolled away from them again. `press`: pressed in the same look that finds it, since the
 * list can draw the turn again (a new chip) between two looks.
 */
const REACH_STEP_MS = 250;
const reach = (app, id, press = false) =>
  app.until(`(() => { const c = ${chip(id)}; if (c) return c.scrollIntoView({ block: 'center' }), ${press ? "c.click(), " : ""}true; const m = document.querySelector('.th .msgs'); const now = performance.now(); if (m && !(now - (window.__reachStep ?? -Infinity) < ${REACH_STEP_MS})) { window.__reachStep = now; m.dispatchEvent(new WheelEvent('wheel', { deltaY: -300, bubbles: true })); m.scrollTop = m.scrollTop <= 0 ? m.scrollHeight : Math.max(0, m.scrollTop - 300); } return false; })()`, 30_000).catch(async (e) => {
    // Whether a message naming it is drawn, as a chip anywhere or as its words, and what is known of it: which of the
    // two (the list, or the chip) kept it out of reach. With them, the turns the list draws (`turns`: each its key, a
    // message `*`, an empty one `0`), and the open thread as the copy (`row`) and the hub (`hub`) have it: whether its
    // message was not in the list at all, or a turn still running kept it from the transcript.
    const why = await app.run(`(() => { const id = ${J(id)}; const m = document.querySelector('.th .msgs'); const r = (() => { try { return globalThis.__pill?.the?.()?.row?.('thread', decodeURIComponent(location.hash.split('/t/')[1] ?? '')) ?? null; } catch { return null; } })(); return { drawn: [...document.querySelectorAll('.th .me')].some((m) => m.textContent.includes(id)), chip: !!document.querySelector(${J(`.ech[data-entity="${id}"]`)}), chips: [...document.querySelectorAll(${J(`.ech[data-entity="${id}"]`)})].map((c) => (c.closest('[data-k]')?.dataset.k ?? '-') + ' ' + String(c.closest('article, .live, .desk, form')?.className ?? c.parentElement?.className).slice(0, 40)), mes: [...document.querySelectorAll('.th .me')].map((x) => (x.dataset.k ?? '-') + ': ' + x.textContent.slice(0, 140)), known: ((k) => (k === undefined ? 'undefined' : k))(globalThis.__pillEntities?.entityOf(id)), scroll: (({ scrollTop, scrollHeight, clientHeight }) => ({ scrollTop, scrollHeight, clientHeight }))(m ?? {}), turns: [...(m?.querySelectorAll(':scope > [data-k]') ?? [])].map((n) => n.dataset.k + (n.classList.contains('me') ? '*' : n.classList.contains('me-nil') ? '0' : '')), row: r ? { id: r.id, state: r.state, turn: r.turn ?? null, queued: (r.queued ?? []).length } : null, tail: m?.innerText.slice(-400) ?? 'no thread' }; })()`).catch(() => ({}));
    const hub = why.row?.id ? hubThread(app.hub, why.row.id) : null;
    // What the page said went wrong meanwhile (a halted reactive system leaves the copy's rows behind the hub's).
    const errors = app.said.filter((x) => x.level === "error").map((x) => String(x.text).slice(0, 300)).slice(0, 4);
    throw new Error(`${e.message}: ${J({ ...why, hub, errors })}`);
  });
/** Brings a chip of `id` into view and presses it. */
const press = (app, id) => reach(app, id, true);
/** Every word under an element, a shadow root's too (a diff draws its lines in one). */
const deepText = (el) => `((root) => { const out = []; const walk = (n) => { if (!n) return; if (n.nodeType === 3) out.push(n.textContent); if (n.shadowRoot) walk(n.shadowRoot); for (const c of n.childNodes) walk(c); }; walk(root); return out.join(''); })(${el})`;
/** What the page said that went wrong, past what a test's own network leaves. */
const pageErrors = (app) => app.said.filter((s) => s.level === "error" && !/favicon|ERR_|net::/i.test(s.text));

/**
 * The hub's record, as the page reads it, said here per ask (`window.__rowsFor[id]`): `fail` rejects as an offline read
 * does, `none` finds nothing, `hold` never answers (a read the line lost), a row is what the record says; unset, the hub
 * answers. Every id the page asks the hub to resolve is noted in `window.__resolveAsked`.
 */
const stubReads = `(() => { const p = __pill.the(); if (p.__stub) return true; const o = p.read.bind(p); p.__stub = true; window.__rowsFor = {}; window.__resolveAsked = []; p.read = (n, a) => { if (n === 'entities.resolve') window.__resolveAsked.push(...(a?.ids ?? [])); const s = n === 'record.rows' ? window.__rowsFor[a?.id] : undefined; if (s === 'fail') return Promise.reject(new Error('offline')); if (s === 'none') return Promise.resolve({ rows: [] }); if (s === 'hold') return new Promise(() => {}); if (s) return Promise.resolve({ rows: [s] }); return o(n, a); }; return true; })()`;

/**
 * The record reads the page made, by name and id. While `window.__holdRows` is set, each `record.rows` read waits
 * until `letRows` lets it go: the test sees what the screen drew before the hub's answer, however slow the page is.
 */
const spyReads = `(() => { const p = __pill.the(); if (p.__readSpy) return true; const o = p.read.bind(p); p.__readSpy = true; window.__reads = []; window.__heldRows = []; p.read = (n, a) => { window.__reads.push([n, a]); return n === 'record.rows' && window.__holdRows ? new Promise((r) => window.__heldRows.push(r)).then(() => o(n, a)) : o(n, a); }; return true; })()`;
/** Lets every held `record.rows` read go, and holds none after it. */
const letRows = `(window.__holdRows = false, window.__heldRows.splice(0).forEach((go) => go()), true)`;

test("route: an ask opened on its own is in the address", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const R = "__pillRoute";
    const id = "ask_01J0000000000000000000ABCD";
    assert.equal(await app.run(`${R}.hashOf({ project: null, screen: { kind: "needs", ask: ${J(id)} } })`), `#/inbox/${id}`, "written as the Inbox (ruling 45)");
    assert.equal(await app.run(`${R}.hashOf({ project: "prj_x", screen: { kind: "needs", ask: ${J(id)} } })`), `#/p/prj_x/inbox/${id}`);
    assert.equal(await app.run(`${R}.hashOf({ project: "prj_x", screen: { kind: "needs" } })`), "#/p/prj_x/inbox");
    assert.equal(await app.run(`${R}.hashOf({ project: null, screen: { kind: "needs", ask: "a b/c" } })`), "#/inbox/a%20b%2Fc", "encoded");
    assert.deepEqual(await app.run(`${R}.parseHash(${J(`#/inbox/${id}`)})`), { project: null, screen: { kind: "needs", ask: id } });
    assert.deepEqual(await app.run(`${R}.parseHash(${J(`#/needs/${id}`)})`), { project: null, screen: { kind: "needs", ask: id } });
    assert.deepEqual(await app.run(`${R}.parseHash(${J(`#/p/prj_x/needs/${id}`)})`), { project: "prj_x", screen: { kind: "needs", ask: id } });
    assert.deepEqual(await app.run(`${R}.parseHash("#/p/prj_x/needs")`), { project: "prj_x", screen: { kind: "needs" } });
    assert.deepEqual(await app.run(`${R}.parseHash("#/needs/a%20b%2Fc")`), { project: null, screen: { kind: "needs", ask: "a b/c" } });
    assert.deepEqual(await app.run(`${R}.parseHash("#/needs/%")`), { project: null, screen: { kind: "needs", ask: "%" } }, "a broken encoding never throws");
    for (const [hash, want] of [
      ["#/t/%", { project: null, screen: { kind: "thread", id: "%" } }],
      ["#/p/%25x%/wiki/%E0", { project: "%25x%", screen: { kind: "wiki", slug: "%E0" } }],
      ["#/board/%/%", { project: null, screen: { kind: "board", channel: "%", post: "%" } }],
      ["#/c/%/%", { project: null, screen: { kind: "chat", channel: "%", contact: "%" } }],
      ["#/o/%/i/%", { project: null, screen: { kind: "outcome", id: "%", item: "%" } }],
      ["#/runs/%", { project: null, screen: { kind: "runs", id: "%" } }],
      ["#/settings/%", { project: null, screen: { kind: "settings-page", path: ["%"], unknown: true } }],
      // A project's settings, whatever tab followed, are its page in Settings now (Settings 1, `route.ts` `moved`).
      ["#/p/prj_x/settings/%", { project: null, screen: { kind: "settings-page", area: "projects", path: ["prj_x"] } }],
      ["#/assistant/approved/%", { project: null, screen: { kind: "assistant", tab: "approved", sel: "%" } }],
    ])
      assert.deepEqual(await app.run(`${R}.parseHash(${J(hash)})`), want, `${hash}: a broken encoding is kept as written`);
    step("a broken address typed while the app runs: going elsewhere in the app still works");
    await app.run(`location.hash = "#/t/%"; true`);
    await app.until(`__pillRoute.place().screen.id === "%"`);
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } }); true`);
    await app.until(`location.hash === "#/inbox" && __pillRoute.place().screen.kind === "needs"`);

    step("what the ask's screen says: a spend's amount, the options chosen, when it was answered");
    const V = "__pillAskView";
    assert.ok((await app.run(`${V}.spendAmount(18400, "AED")`)).includes("184.00"), "AED in fils");
    assert.ok((await app.run(`${V}.spendAmount(1999, "usd")`)).includes("19.99"), "a currency in lower case");
    const yen = await app.run(`${V}.spendAmount(500, "JPY")`);
    assert.ok(yen.includes("500") && !yen.includes("5.00"), `a currency with no minor units: ${yen}`);
    assert.equal(await app.run(`${V}.spendAmount("18400", "AED")`), "", "no amount");
    assert.deepEqual(await app.run(`${V}.chosenOf({ answer: { value: { kind: "chosen", options: ["a", "b"] } } })`), ["a", "b"]);
    assert.deepEqual(await app.run(`${V}.chosenOf({ answer: { value: { kind: "text", text: "a" } } })`), []);
    assert.deepEqual(await app.run(`${V}.chosenOf({})`), []);
    const when = await app.run(`(() => {
      const now = new Date(2026, 11, 9, 12, 0).getTime();
      const at = (y, m, d) => new Date(y, m, d, 9, 14).getTime();
      return { today: ${V}.answeredAt(at(2026, 11, 9), now), earlier: ${V}.answeredAt(at(2026, 11, 8), now), lastYear: ${V}.answeredAt(at(2025, 11, 8), now), none: ${V}.answeredAt(undefined, now) };
    })()`);
    assert.equal(when.today, "09:14", "today: the time alone");
    assert.ok(/Dec/.test(when.earlier) && /\b8\b/.test(when.earlier) && when.earlier.endsWith("09:14") && !when.earlier.includes("2026"), `another day: ${when.earlier}`);
    assert.ok(when.lastYear.includes("2025") && when.lastYear.endsWith("09:14"), `another year: ${when.lastYear}`);
    assert.equal(when.none, "");
    assert.equal(await app.run(`${V}.readOnlyWhy({ for_hive: "thr_x" })`), "Hive answers this one");
    assert.equal(await app.run(`${V}.readOnlyWhy({ on_channel: { channel: "chn_x" } })`), "", "a legacy channel ask is answered here");
    assert.equal(await app.run(`${V}.readOnlyWhy({ held: true })`), "On hold until its project resumes");
    assert.equal(await app.run(`${V}.readOnlyWhy({})`), "");
  } finally {
    await app.close();
  }
});

test("a chip of an answered, a withdrawn and an open ask opens the ask itself, and Back returns", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const t = seedAsks(app.hub, project, "(1440)");
    await app.run(spyReads);

    step("a message in the thread names the three asks: each a chip");
    // Sent as the member, through the hub, before the thread is opened: it is in the thread's window when it is drawn.
    const sent = cmd(app.hub, "thread.send", { thread: t.thread, text: `Earlier: ${t.answered}, ${t.withdrawn} and ${t.open}.` });
    assert.ok(sent.ok !== false, J(sent).slice(0, 400));
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(t.thread)} } })`);
    await app.until(`!!document.querySelector('.th .comp')`, 20_000);
    for (const id of [t.open, t.withdrawn, t.answered]) await reach(app, id);
    const threadHash = `#/p/${project}/t/${t.thread}`;
    assert.equal(await app.run("location.hash"), threadHash);

    step("an answered ask: its own screen, read from the hub");
    await app.run(`window.__reads.length = 0; true`);
    await press(app, t.answered);
    await app.until(`location.hash === ${J(`#/p/${project}/inbox/${t.answered}`)}`);
    await app.until(`!!${view(t.answered)}?.querySelector('.akv-a') && ${view(t.answered)}.querySelectorAll('.akv-pt').length === 3`, 15_000);
    assert.equal(await app.run(`__pill.the().row("ask", ${J(t.answered)}) ?? null`), null, "the copy holds open asks only");
    assert.ok(
      (await app.run(`window.__reads.filter(([n, a]) => n === 'record.rows' && a.collection === 'asks' && a.id === ${J(t.answered)}).length`)) >= 1,
      "read from the hub's record",
    );
    const answered = await app.run(`(() => { const v = ${view(t.answered)}; const part = (id) => v.querySelector('[data-part="' + id + '"]'); return {
      title: v.querySelector('h1')?.textContent.trim(),
      state: v.querySelector('.akv-st')?.textContent.trim(),
      from: v.querySelector('.akv-from')?.textContent.trim() ?? '',
      text: v.textContent,
      chosen: [...v.querySelectorAll('.akv-o[data-chosen]')].map((o) => o.querySelector('b').textContent.trim()),
      options: [...part('venue').querySelectorAll('.akv-o b')].map((b) => b.textContent.trim()),
      check: !!v.querySelector('.akv-o[data-chosen] .akv-ck'),
      venueQ: part('venue').querySelector('.akv-q')?.textContent.trim(),
      venueDec: part('venue').querySelector('.dec b')?.textContent.trim(),
      note: part('venue').querySelector('.anote-s')?.textContent ?? '',
      extraQ: part('extra').querySelector('.akv-q')?.textContent.trim(),
      extraNa: part('extra').querySelector('.akv-na')?.textContent.trim(),
      nameQ: part('name').querySelector('.akv-q')?.textContent.trim(),
      nameA: part('name').querySelector('.akv-dec')?.textContent ?? '',
      nameBreaks: part('name').querySelectorAll('.akv-dec .dec-w br').length,
      inPane: !!v.querySelector('.akv-bk'),
      backName: document.querySelector('.app.r27 > .sh > .sh-back')?.getAttribute('aria-label'),
      buttons: [...v.querySelectorAll('.acts .btn')].map((b) => b.textContent.trim()),
    }; })()`);
    assert.equal(answered.title, "Plan the launch (1440)");
    assert.ok(answered.from.endsWith("Hive in Launch planning (1440)"), `who asked, and in which thread: ${answered.from}`);
    assert.equal(await app.run(`!!${view(t.answered)}.querySelector('.akv-from .akp .akp-i')`), true, "its project, by its icon");
    assert.equal(answered.state, "Answered");
    assert.ok(answered.text.includes(CONTEXT), "its context");
    assert.equal(answered.venueQ, "Which venue for the launch?");
    assert.deepEqual(answered.options, ["The old hall", "The roof terrace"], "every option as it was offered");
    assert.deepEqual(answered.chosen, ["The roof terrace"], "the option chosen marked");
    assert.ok(answered.check, "with a check");
    assert.equal(answered.venueDec, "The roof terrace");
    assert.ok(answered.note.includes("Cheaper, and the view is better."), `its comment: ${answered.note}`);
    assert.equal(answered.extraQ, "Anything to tell the caterers?", "a question in words is shown");
    assert.equal(answered.extraNa, "Not answered", "an optional part left blank");
    assert.equal(answered.nameQ, "What should the evening be called?");
    assert.ok(answered.nameA.includes("Harbour Nights") && answered.nameA.includes("A spring launch on the water"), `the words answered, whole: ${answered.nameA}`);
    assert.equal(answered.nameBreaks, 1, "its two lines kept apart");
    assert.deepEqual(answered.buttons, [], "nothing to answer with");
    assert.equal(await app.run(inputs(t.answered)), 0, "nothing to type in");
    // Back names where it lands: the thread the chip was pressed in, by its title (never a bare "Back"). Beside the
    // sidebar's own Back (`.sh-back`) the ask draws none of its own (#38479): the sidebar's is the one.
    assert.equal(answered.inPane, false, "no in-pane Back beside the sidebar's");
    assert.ok(answered.backName && answered.backName !== "Back" && answered.backName !== "Back to Inbox" && answered.backName.startsWith("Back to "), `Back names the thread: ${answered.backName}`);
    assert.deepEqual(await app.run(bareControls), [], "a bare control on the ask's screen");
    assert.ok(await app.run(noOverflow), "nothing runs off the side");
    if (SHOTS) await app.shot(join(SHOTS, "ask-answered-1440-ink.png"));

    step("its thread's link opens the thread as a new entry: the browser's Back returns to the ask, never past it");
    await app.run(`${view(t.answered)}.querySelector('.akv-from a').click(); true`);
    await app.until(`location.hash === ${J(threadHash)} && !document.querySelector('.main.akv') && !!document.querySelector('.th .comp')`, 15_000);
    // The thread's own new entry, stamped with this session's stack: nothing rewound through the history behind it.
    assert.equal(await app.run("history.state?.pillAt ?? location.hash"), threadHash, "the entry is the thread's");
    assert.equal(await app.run("typeof history.state?.pillIdx"), "number", "an entry of the session's stack");
    await app.run("history.back(), true");
    await app.until(`location.hash === ${J(`#/p/${project}/inbox/${t.answered}`)} && !!${view(t.answered)}?.querySelector('.akv-a')`, 15_000);
    assert.equal(await app.run(`${SB}?.getAttribute('aria-label')`), answered.backName, "Back again: Back still returns to the thread");

    step("Back returns to the thread the chip was pressed in");
    await app.run(`${SB}.click(); true`);
    await app.until(`location.hash === ${J(threadHash)} && !document.querySelector('.main.akv') && !!document.querySelector('.th .comp')`, 15_000);

    step("a withdrawn ask: its question, Withdrawn, nothing to answer; the browser's Back returns too");
    await press(app, t.withdrawn);
    await app.until(`!!${view(t.withdrawn)}?.querySelector('.akv-a')`, 15_000);
    const withdrawn = await app.run(`(() => { const v = ${view(t.withdrawn)}; return { state: v.dataset.state, badge: v.querySelector('.akv-st')?.textContent.trim(), note: v.querySelector('.akv-wd')?.textContent ?? '', q: v.querySelector('.akv-q')?.textContent.trim(), chosen: v.querySelectorAll('.akv-o[data-chosen]').length, options: v.querySelectorAll('.akv-o').length, na: v.querySelectorAll('.akv-na').length, buttons: v.querySelectorAll('.acts .btn').length }; })()`);
    // Withdrawn by a member's own `ask.withdraw`: a dismissal, so it reads "Dismissed" (Wave 3 N1).
    assert.deepEqual(withdrawn, { state: "withdrawn", badge: "Dismissed", note: withdrawn.note, q: "Which photographer?", chosen: 0, options: 2, na: 0, buttons: 0 });
    assert.ok(withdrawn.note.includes("The venue includes one."), `why it was withdrawn: ${J(withdrawn)}`);
    assert.equal(await app.run(inputs(t.withdrawn)), 0);
    await app.run("history.back(), true");
    await app.until(`location.hash === ${J(threadHash)} && !document.querySelector('.main.akv') && !!document.querySelector('.th .comp')`, 15_000);

    step("opened by its address from the Inbox: kept from before, beside the Inbox's list, and Close goes back to the list alone");
    assert.ok(await app.run(`!!__pillAskRows.keptAsk(${J(t.answered)})`), "a closed ask read once is kept");
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } }); true`);
    await app.until(`location.hash === '#/inbox' && [...document.querySelectorAll('.main h1')].some((h) => h.textContent.includes('Inbox'))`, 15_000);
    await app.run(`window.__reads.length = 0; location.hash = ${J(`#/needs/${t.answered}`)}; true`);
    await app.until(`!!${view(t.answered)}?.querySelector('.akv-a')`, 15_000);
    assert.equal(await app.run(`${view(t.answered)}.querySelector('.akv-o[data-chosen] b')?.textContent.trim()`), "The roof terrace", "shown at once from what was kept");
    await app.until(`window.__reads.filter(([n, a]) => n === 'record.rows' && a.id === ${J(t.answered)}).length === 1`, 10_000);
    // At this width an ask opened from the Inbox stands beside its list (`inboxBeside`): nothing to go back to, it closes.
    // The Back to Inbox of a screen with no room for both is read at 834 and 390 below.
    await app.until(`!!${view(t.answered)}?.querySelector('.akv-x')`, 10_000);
    const beside = await app.run(`(() => { const v = ${view(t.answered)}; return { close: v.querySelector('.akv-x').getAttribute('aria-label'), back: !!v.querySelector('.akv-bk'), list: [...document.querySelectorAll('.main h1')].some((h) => h.textContent.includes('Inbox')) }; })()`);
    assert.deepEqual(beside, { close: "Close", back: false, list: true });
    await app.run(`${view(t.answered)}.querySelector('.akv-x').click(); true`);
    await app.until(`location.hash === '#/inbox' && !document.querySelector('.main.akv') && [...document.querySelectorAll('.main h1')].some((h) => h.textContent.includes('Inbox'))`, 15_000);

    step("an ask that is not there");
    await app.run(`location.hash = ${J(`#/needs/${MISSING}`)}; true`);
    await app.until(`!!${view(MISSING)}?.querySelector('.akv-nf')`, 15_000);
    const missing = await app.run(`(() => { const v = ${view(MISSING)}; return { said: v.querySelector('.akv-nf .nil')?.textContent.trim(), button: v.querySelector('.akv-nf .btn')?.textContent.trim() }; })()`);
    assert.deepEqual(missing, { said: "Ask not found", button: "Back to Inbox" });
    await app.run(`${view(MISSING)}.querySelector('.akv-nf .btn').click(); true`);
    await app.until(`location.hash === '#/inbox' && !document.querySelector('.main.akv')`, 15_000);

    step("an open ask: answered on its own screen, and it stays, showing the answer");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(t.thread)} } })`);
    await press(app, t.open);
    await app.until(`location.hash === ${J(`#/p/${project}/inbox/${t.open}`)} && !!${view(t.open)}?.querySelector('.akv-a .aop')`, 15_000);
    const opened = await app.run(`(() => { const v = ${view(t.open)}; return { state: v.dataset.state, badge: !!v.querySelector('.akv-st'), q: v.querySelector('.akv-q')?.textContent.trim(), rows: [...v.querySelectorAll('.aop-o b')].map((b) => b.textContent.trim()), choose: [...v.querySelectorAll('.acts .btn')].map((b) => b.textContent.trim()), head: [...v.querySelectorAll('.akv-acts .btn')].map((b) => b.textContent.trim()), copy: v.querySelector('.akv-acts .cpi')?.getAttribute('aria-label') }; })()`);
    // Answer in words is a row of its own; the recommendation arrives picked and names the filled button.
    assert.deepEqual(opened, { state: "open", badge: false, q: "Which day do we ship?", rows: ["Friday", "Monday", "Answer in words"], choose: ["Friday"], head: ["Open thread"], copy: "Copy ask ID" });
    assert.deepEqual(await app.run(bareControls), [], "a bare control while it is answered");
    if (SHOTS) await app.shot(join(SHOTS, "ask-open-1440-ink.png"));
    // From here on, any moment the ask's screen shows no ask is a blank flash.
    await app.run(`(() => { window.__blank = 0; const look = () => { const v = document.querySelector('.main.akv'); if (!v || !v.querySelector('.akv-a .akv-pt')) window.__blank++; }; window.__blankObs = new MutationObserver(look); window.__blankObs.observe(document.body, { childList: true, subtree: true, attributes: true }); return true; })()`);
    await app.run(`[...${view(t.open)}.querySelectorAll('.aop-o')].find((o) => o.textContent.includes('Monday')).querySelector('input').click(); true`);
    await app.run(`${view(t.open)}.querySelector('.akb .btn.pri').click(); true`);
    await waitFor("the open ask answered", () => askRow(app.hub, t.open)?.state === "answered");
    await app.until(`${view(t.open)}?.dataset.state === 'answered' && ${view(t.open)}.querySelector('.akv-o[data-chosen] b')?.textContent.trim() === 'Monday'`, 15_000);
    const after = await app.run(`(() => { window.__blankObs.disconnect(); const v = ${view(t.open)}; return { blank: window.__blank, hash: location.hash, badge: v.querySelector('.akv-st')?.textContent.trim(), dec: v.querySelector('.akv-dec .dec b')?.textContent.trim(), buttons: v.querySelectorAll('.acts .btn').length, copy: !!v.querySelector('.akv-acts .cpi') }; })()`);
    // Its ID is copied still once it is answered.
    assert.deepEqual(after, { blank: 0, hash: `#/p/${project}/inbox/${t.open}`, badge: "Answered", dec: "Monday", buttons: 0, copy: true });
    assert.equal(await app.run(inputs(t.open)), 0);
    if (SHOTS) await app.shot(join(SHOTS, "ask-open-answered-1440-ink.png"));

    step("answered while the hub's record cannot be read: the last of it stays, nothing answerable, and it says so");
    const colour = raise(app.hub, t.thread, "Pick the poster colour (1440)", [
      { id: "tone", kind: "choice", question: "Which colour leads the posters?", options: [{ id: "sea", label: "Sea blue", consequence: "Calm." }, { id: "sun", label: "Sun yellow", consequence: "Loud." }] },
    ]);
    await app.run(`(() => { const p = __pill.the(); const o = p.read; p.read = (n, a) => (window.__failRows && n === 'record.rows' ? Promise.reject(new Error('offline')) : o(n, a)); window.__failRows = true; return true; })()`);
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${colour}`)}; true`);
    await app.until(`!!${view(colour)}?.querySelector('.akv-a .aop')`, 15_000);
    await app.run(`[...${view(colour)}.querySelectorAll('.aop-o')].find((o) => o.textContent.includes('Sun yellow')).querySelector('input').click(); true`);
    await app.run(`${view(colour)}.querySelector('.akb .btn.pri').click(); true`);
    await waitFor("the colour answered", () => askRow(app.hub, colour)?.state === "answered");
    await app.until(`!!${view(colour)}?.querySelector('.akv-err')`, 15_000);
    const held = await app.run(`(() => { const v = ${view(colour)}; return { title: v.querySelector('h1')?.textContent.trim(), parts: v.querySelectorAll('.akv-pt').length, controls: v.querySelectorAll('.aop, .acts .btn').length, acts: [...v.querySelectorAll('.akv-acts .btn')].map((b) => b.getAttribute('aria-label') ?? b.textContent.trim()), said: v.querySelector('.akv-err p')?.textContent.trim(), again: v.querySelector('.akv-err .btn')?.textContent.trim(), busy: v.getAttribute('aria-busy'), body: v.querySelector('.akv-b')?.getAttribute('aria-busy') ?? null, sending: v.querySelectorAll('.akv-note').length }; })()`);
    // Its thread can still be opened while the answer settles, but not the Snooze it has beside the Inbox's list.
    // Busy is the body alone while it settles: the box saying why sits outside it, so it is read out.
    assert.deepEqual(held, { title: "Pick the poster colour (1440)", parts: 1, controls: 0, acts: ["Open thread"], said: "Couldn't confirm your answer yet", again: "Try again", busy: null, body: "true", sending: 0 });
    assert.equal(await app.run(inputs(colour)), 0, "never answerable again while it settles");
    await new Promise((r) => setTimeout(r, 1500));
    assert.equal(await app.run(`${view(colour)}.querySelectorAll('.aop, .acts .btn').length`), 0, "still nothing answerable a while on");
    await app.run(`window.__failRows = false; ${view(colour)}.querySelector('.akv-err .btn').click(); true`);
    await app.until(`${view(colour)}?.dataset.state === 'answered' && ${view(colour)}.querySelector('.akv-o[data-chosen] b')?.textContent.trim() === 'Sun yellow' && !${view(colour)}.querySelector('.akv-err')`, 15_000);

    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("a kept ask is read again behind it; a Home ask opens on Home, another project's in its project", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const t = seedAsks(app.hub, project, "(places)");
    await app.run(spyReads);

    step("a closed ask kept from before shows at once, then what the hub says now (its answer taken back and given again)");
    // What was kept says the old hall; the hub's record says the roof terrace.
    const real = askRow(app.hub, t.answered);
    const stale = { ...real, parts: real.parts.map((p) => (p.id === "venue" ? { ...p, answer: { ...p.answer, value: { kind: "chosen", options: ["hall"] } } } : p)) };
    // The copy caught up with the hub first: it applies what the hub did in order, so once it holds the ask raised last
    // (open) it has let the answered one go. While it still held that one open, the screen would draw the copy's row, never
    // what was kept.
    await app.until(`__pill.the().row('ask', ${J(t.open)})?.state === 'open' && !__pill.the().row('ask', ${J(t.answered)})`, 15_000);
    // The hub's answer held back until what was kept is seen.
    await app.run(`(__pillAskRows.kept.set(${J(t.answered)}, ${J(stale)}), window.__reads.length = 0, window.__holdRows = true, location.hash = ${J(`#/p/${project}/needs/${t.answered}`)}, true)`);
    await app.until(`${view(t.answered)}?.querySelector('.akv-o[data-chosen] b')?.textContent.trim() === 'The old hall'`, 15_000);
    await app.run(letRows);
    await app.until(`${view(t.answered)}?.querySelector('.akv-o[data-chosen] b')?.textContent.trim() === 'The roof terrace'`, 15_000);
    assert.equal(await app.run(`window.__reads.filter(([n, a]) => n === 'record.rows' && a.id === ${J(t.answered)}).length`), 1, "read again once, behind what was kept");

    step("a kept ask the hub no longer has: shown, then not found");
    await app.run(`(__pillAskRows.kept.set(${J(MISSING)}, ${J({ ...stale, id: MISSING })}), location.hash = ${J(`#/needs/${MISSING}`)}, true)`);
    await app.until(`!!${view(MISSING)}?.querySelector('.akv-nf')`, 10_000);
    assert.equal(await app.run(`${view(MISSING)}.querySelector('.akv-nf .nil').textContent.trim()`), "Ask not found");
    assert.equal(await app.run(`__pillAskRows.keptAsk(${J(MISSING)}) ?? null`), null, "no longer kept");

    step("a Home ask's chip, pressed in a project's thread, opens it on Home");
    // A Home thread of the test's own, on a harness that runs: the seed's Weekend plans runs Codex on the provider the
    // seed switches off, so every turn there is refused and a message sent in it never reaches its transcript.
    const madeHome = cmd(app.hub, "thread.create", { title: "Brunch plans (places)", harness: "claude-code" });
    assert.ok(madeHome.ok !== false, J(madeHome).slice(0, 400));
    const home = rows(app.hub, "thread").find((x) => x.title === "Brunch plans (places)" && !x.project)?.id;
    assert.ok(home, "a thread on Home");
    const brunch = raise(app.hub, home, "Which brunch time? (places)", [
      { id: "when", kind: "choice", question: "Which time suits?", options: [{ id: "ten", label: "10:00", consequence: "Quieter." }, { id: "noon", label: "12:00", consequence: "Busier." }] },
    ]);
    assert.ok(cmd(app.hub, "thread.send", { thread: t.thread, text: `Also ${brunch}.` }).ok !== false);
    assert.ok(cmd(app.hub, "thread.send", { thread: home, text: `The launch: ${t.answered}.` }).ok !== false);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(t.thread)} } })`);
    await press(app, brunch);
    await app.until(`location.hash === ${J(`#/inbox/${brunch}`)} && !!${view(brunch)}?.querySelector('.akv-a')`, 15_000);
    assert.equal(await app.run("__pillRoute.place().project"), null, "on Home, not in the project it was pressed in");
    await app.until(`!!${view(brunch)}?.querySelector('.akv-from a')`, 10_000).catch(async (e) => {
      throw new Error(`${e.message}\n${await app.run(`${view(brunch)}?.querySelector('.akv-h')?.outerHTML.slice(0, 1500) ?? 'no header'`)}`);
    });
    await app.run(`${view(brunch)}.querySelector('.akv-from a').click(); true`);
    await app.until(`location.hash === ${J(`#/t/${home}`)}`, 15_000);
    await app.run(`location.hash = ${J(`#/needs/${brunch}`)}; true`);
    await app.until(`!!${view(brunch)}?.querySelector('.akv-acts .ask-src')`, 15_000);
    await app.run(`${view(brunch)}.querySelector('.akv-acts .ask-src').click(); true`);
    await app.until(`location.hash === ${J(`#/t/${home}`)}`, 15_000);

    step("another project's ask, pressed on Home, opens in its project; Back returns to Home");
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(home)} } })`);
    await press(app, t.answered);
    await app.until(`location.hash === ${J(`#/p/${project}/inbox/${t.answered}`)} && !!${view(t.answered)}?.querySelector('.akv-a')`, 15_000);
    assert.equal(await app.run("__pillRoute.place().project"), project);
    // Opened from Home's thread, the sidebar's Back beside it (#38479): its own Back is that one.
    assert.equal(await app.run(`!!${view(t.answered)}.querySelector('.akv-bk')`), false);
    await app.run(`${SB}.click(); true`);
    await app.until(`location.hash === ${J(`#/t/${home}`)} && !document.querySelector('.main.akv')`, 15_000);
    assert.equal(await app.run("__pillRoute.place().project"), null);

    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("a chip of a thread the hub no longer has stays its words, past the minute the hub's answer is kept", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const make = (inProject, title) => {
      const made = cmd(app.hub, "thread.create", { project: inProject, title, harness: "claude-code" });
      assert.ok(made.ok !== false, J(made).slice(0, 400));
      const id = rows(app.hub, "thread").find((x) => x.project === inProject && x.title === title)?.id;
      assert.ok(id, title);
      return id;
    };
    const host = make(project, "Launch notes (gone)");
    const gone = make(project, "Old venue shortlist (gone)");
    const away = make(project, "Caterer quotes (gone)");
    assert.ok(cmd(app.hub, "thread.send", { thread: host, text: `See ${gone}. Also ${away}.` }).ok !== false);
    // Every id the page asks the hub to resolve.
    await app.run(`(() => { const p = __pill.the(); const o = p.read.bind(p); window.__resolveAsked = []; p.read = (n, a) => { if (n === 'entities.resolve') window.__resolveAsked.push(...(a?.ids ?? [])); return o(n, a); }; return true; })()`);
    const reads0 = await app.run("__pillEntities.resolver.reads");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(host)} } })`);
    await app.until(`!!document.querySelector('.th .comp')`, 20_000);

    step("named by their bare ids: chips, from the device's copy");
    await reach(app, gone);
    await reach(app, away);
    await app.until(`!!__pill.the().row('thread', ${J(gone)}) && __pillEntities.lastSeen(${J(gone)})?.title === 'Old venue shortlist (gone)' && __pillEntities.lastSeen(${J(away)})?.title === 'Caterer quotes (gone)'`, 10_000);

    step("the hub asked of it while the copy had no row (as a chip drawn before the copy answers does): its answer kept a minute");
    // The copy's row of it missed for this one lookup only, so the resolver reads the hub and keeps what it says.
    const both = J([gone, away]);
    const asked = await app.run(`(async () => { const p = __pill.the(); const own = Object.prototype.hasOwnProperty.call(p, 'row'); const o = p.row; p.row = function (k, key) { return ${both}.includes(key) ? undefined : o.call(this, k, key); }; try { const got = await __pillEntities.resolveIds(${both}); return { titles: ${both}.map((id) => got.get(id)?.title ?? null), reads: __pillEntities.resolver.reads, asked: ${both}.every((id) => window.__resolveAsked.includes(id)) }; } finally { if (own) p.row = o; else delete p.row; } })()`);
    assert.ok(asked.reads > reads0, `a read of the hub's: ${J(asked)}`);
    assert.deepEqual({ titles: asked.titles, asked: asked.asked }, { titles: ["Old venue shortlist (gone)", "Caterer quotes (gone)"], asked: true }, "the hub said what they are");

    step("removed within the minute: the hub asked again, it says it does not resolve, and the chip turns back into its words");
    const reads1 = await app.run("(window.__resolveAsked.length = 0, __pillEntities.resolver.reads)");
    const removed = cmd(app.hub, "thread.remove", { thread: gone });
    assert.ok(removed.ok !== false, J(removed).slice(0, 400));
    const drawn = `[...document.querySelectorAll('.th .me')].some((m) => m.textContent.includes(${J(gone)}))`;
    await app.until(`!__pill.the().row('thread', ${J(gone)}) && __pillEntities.resolver.reads > ${reads1} && window.__resolveAsked.includes(${J(gone)}) && __pillEntities.entityOf(${J(gone)}) === null && !document.querySelector(${J(`.ech[data-entity="${gone}"]`)}) && ${drawn}`, 15_000).catch(async (e) => {
      const why = await app.run(`(() => { const r = __pill.the().row('thread', ${J(gone)}); const k = __pillEntities.entityOf(${J(gone)}); return { row: r === undefined ? 'undefined' : r && { state: r.state }, reads: __pillEntities.resolver.reads, asked: window.__resolveAsked, entity: k === undefined ? 'undefined' : k, last: __pillEntities.lastSeen(${J(gone)})?.title ?? null, chip: !!document.querySelector(${J(`.ech[data-entity="${gone}"]`)}), drawn: ${drawn} }; })()`).catch(() => ({}));
      throw new Error(`${e.message}: ${J({ ...why, errors: app.said.filter((x) => x.level === "error").map((x) => String(x.text).slice(0, 300)).slice(0, 4) })}`);
    });
    assert.equal(await app.run(`__pillEntities.lastSeen(${J(gone)}) ?? null`), null, "what the copy last said of it, forgotten");

    step("removed while no chip of it is drawn, then drawn again within the minute: asked as it is drawn, and its words");
    // The thread left: no chip sees the row go. The copy drops it before the chip is drawn again, so the chip drawn anew
    // finds no row and a fresh answer from before: it asks once all the same.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!document.querySelector('.th .comp') && !document.querySelector(${J(`.ech[data-entity="${away}"]`)})`, 15_000);
    const reads2 = await app.run("(window.__resolveAsked.length = 0, __pillEntities.resolver.reads)");
    const removedAway = cmd(app.hub, "thread.remove", { thread: away });
    assert.ok(removedAway.ok !== false, J(removedAway).slice(0, 400));
    await app.until(`!__pill.the().row('thread', ${J(away)})`, 15_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(host)} } })`);
    await app.until(`!!document.querySelector('.th .comp')`, 20_000);
    const drawnAway = `[...document.querySelectorAll('.th .me')].some((m) => m.textContent.includes(${J(away)}))`;
    await app.until(`__pillEntities.resolver.reads > ${reads2} && window.__resolveAsked.includes(${J(away)}) && __pillEntities.entityOf(${J(away)}) === null && !document.querySelector(${J(`.ech[data-entity="${away}"]`)}) && ${drawnAway}`, 15_000).catch(async (e) => {
      // `watch`: the page's own watch of the row (none: no chip watches it; `has` false: the worker never answered it),
      // `chips`: where each chip of it is drawn, and what the page said went wrong (a halted reactive system runs no
      // chip's effects, so none watches its row or asks the hub).
      const why = await app.run(`(() => { const r = __pill.the().row('thread', ${J(away)}); const k = __pillEntities.entityOf(${J(away)}); const w = __pill.the().watched?.get(${J(`r:thread:${away}`)}); return { row: r === undefined ? 'undefined' : r && { state: r.state }, watch: w ? { has: w.has, listeners: w.listeners.size } : null, reads: __pillEntities.resolver.reads, asked: window.__resolveAsked, entity: k === undefined ? 'undefined' : k, last: __pillEntities.lastSeen(${J(away)})?.title ?? null, chip: !!document.querySelector(${J(`.ech[data-entity="${away}"]`)}), chips: [...document.querySelectorAll(${J(`.ech[data-entity="${away}"]`)})].map((c) => (c.closest('[data-k]')?.dataset.k ?? '-') + ' ' + String(c.closest('article, .sys, .live, .desk, form')?.className ?? c.parentElement?.className).slice(0, 40)), drawn: ${drawnAway} }; })()`).catch(() => ({}));
      const errors = app.said.filter((x) => x.level === "error").map((x) => String(x.text).slice(0, 300)).slice(0, 4);
      throw new Error(`${e.message}: ${J({ ...why, errors })}`);
    });
    assert.equal(await app.run(`__pillEntities.lastSeen(${J(away)}) ?? null`), null, "forgotten too");

    step("a minute on, the hub's answer no longer kept and something else resolved: still its words, never a chip again");
    // Any chip of it drawn from here on, even for a moment, is the removed thread come back.
    const chips = J(`.ech[data-entity="${gone}"], .ech[data-entity="${away}"]`);
    await app.run(`(() => { window.__chipBack = false; window.__chipObs = new MutationObserver(() => { if (document.querySelector(${chips})) window.__chipBack = true; }); window.__chipObs.observe(document.body, { childList: true, subtree: true }); window.__realNow = Date.now; Date.now = () => window.__realNow() + 61_000; return true; })()`);
    try {
      assert.equal(await app.run(`${both}.every((id) => __pillEntities.entityOf(id) === undefined)`), true, "the hub's no has lapsed");
      await app.run(`__pillEntities.resolveIds([${J(host)}]).then(() => true)`);
      await new Promise((r) => setTimeout(r, 1000));
      const after = await app.run(`({ back: window.__chipBack, chip: !!document.querySelector(${chips}), drawn: ${drawn} && ${drawnAway} })`);
      assert.deepEqual(after, { back: false, chip: false, drawn: true });
    } finally {
      await app.run("(window.__chipObs?.disconnect(), window.__realNow && (Date.now = window.__realNow), true)").catch(() => {});
    }
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("every kind of part reads on the ask's own screen", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const t = seedAsks(app.hub, project, "(kinds)");
    const made = cmd(app.hub, "page.create", { project, thread: t.thread, title: "Launch run sheet", kind: "report", content: "# Run sheet\n\nDoors open at 18:00 on the terrace.\n" });
    const page = made?.result?.output?.row?.id ?? made?.output?.row?.id ?? made?.result?.row?.id ?? made?.row?.id;
    assert.ok(page, `a page: ${J(made).slice(0, 400)}`);
    const all = raise(app.hub, t.thread, "Everything for the launch (kinds)", [
      { id: "go", kind: "approve", action: "Book the hall", does: "Holds the date.", where: "The old hall", undo: "Cancel by the 20th." },
      { id: "note", kind: "draft", recipient: "the events team", text: "We confirm the old hall for Friday.", quoted: "Can you confirm the venue?" },
      { id: "pay", kind: "spend", vendor: "Northlight Images", item: "Six press photos", amount: 18400, currency: "AED", how_often: "once" },
      { id: "ok", kind: "sign_off", what: "The run sheet is final", proofs: [{ what: "Review passed", version: "4" }] },
      { id: "rule", kind: "change", of: { kind: "rule" }, before: "Read the whole change.", after: "Read the whole change. List every finding in one pass." },
      { id: "sheet", kind: "page", page },
      { id: "key", kind: "private", what: "The Northlight API key" },
      { id: "acct", kind: "connect", account: "Northlight" },
    ]);
    assert.ok(cmd(app.hub, "ask.withdraw", { ask: all, note: "Booked by phone instead." }).ok !== false);
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${all}`)}; true`);
    await app.until(`${view(all)}?.querySelectorAll('.akv-pt').length === 8`, 15_000);
    await app.until(`(${view(all)}.querySelector('[data-part="sheet"]')?.textContent ?? '').includes('Doors open at 18:00')`, 15_000);
    const part = (id) => `(${view(all)}.querySelector('[data-part="${id}"]')?.textContent ?? '')`;
    const has = async (id, words) => {
      const text = await app.run(part(id));
      for (const w of words) assert.ok(text.includes(w), `${id} says ${J(w)}: ${text}`);
    };
    await has("go", ["Does", "Holds the date.", "Where", "The old hall", "Undo", "Cancel by the 20th."]);
    await has("note", ["Can you confirm the venue?", "To the events team", "We confirm the old hall for Friday."]);
    await has("pay", ["Vendor", "Northlight Images", "Six press photos", "184.00", "Once"]);
    await has("ok", ["The run sheet is final", "Proofs", "Review passed"]);
    // A rule's change is a diff, drawn in its own shadow root once its highlighter has loaded.
    await app.until(`${deepText(`${view(all)}.querySelector('[data-part="rule"]')`)}.includes('List every finding in one pass.')`, 15_000);
    await has("key", ["The Northlight API key"]);
    await has("acct", ["Sign in to Northlight"]);
    assert.equal(await app.run(inputs(all)), 0, "nothing to type in, the draft included");
    assert.equal(await app.run(`${view(all)}.querySelectorAll('.akv-na').length`), 0, "withdrawn: no Not answered");

    // A page's own words keep their headings, as on the reading page (PageReview): only the ask's own are counted.
    step("one first-level heading, the sections under it, and the title has the focus");
    const heads = await app.run(`(() => { const v = ${view(all)}; return { h1: [...v.querySelectorAll('h1')].filter((h) => !h.closest('[data-part="sheet"]')).length, sections: [...v.querySelectorAll('.akq-h .akv-q, .rs > h3')].map((h) => h.textContent.trim()), ledger: [...v.querySelectorAll('.akl dt')].map((d) => d.textContent.trim()), skipped: [...v.querySelectorAll('.rs > h3')].filter((h) => !h.closest('.akq')).length, focus: document.activeElement?.id ?? '', title: v.querySelector('h1')?.id ?? '' }; })()`);
    assert.equal(heads.h1, 1);
    assert.ok(heads.ledger.includes("Why") && heads.sections.includes("Proofs") && heads.sections.includes("To the events team"), J(heads));
    assert.equal(heads.skipped, 0, "no section skips a level");
    assert.ok(heads.title && heads.focus === heads.title, `the title has the focus: ${J(heads)}`);
    if (SHOTS) await app.shot(join(SHOTS, "ask-kinds-1440-ink.png"));

    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("an answer on its way, one refused, an ask gone, one not the member's: never answerable by mistake", async (t) => {
  const app = await openApp({ signal: t.signal });
  let paused = 0;
  const resume = () => {
    const p = paused;
    paused = 0;
    if (p)
      try {
        process.kill(p, "SIGCONT");
      } catch {
        // The hub is gone already: nothing to wake, and the app still closes.
      }
  };
  const controls = (id) => `${view(id)}.querySelectorAll('.aop, .acts .btn').length`;
  const choose = async (id, label) => {
    await app.run(`[...${view(id)}.querySelectorAll('.aop-o')].find((o) => o.textContent.includes(${J(label)})).querySelector('input').click(); true`);
    await app.run(`${view(id)}.querySelector('.akb .btn.pri').click(); true`);
  };
  const note = (id) => `(${view(id)}?.querySelector('.akv-note')?.textContent.trim() ?? '')`;
  /**
   * The ask's screen shows it answerable and the device's copy holds it open. The screen can draw an open ask from the
   * hub's record before the copy has it; until the copy does, its leaving the copy (an answer, a withdrawal) is not yet
   * an ask settling, so a step that answers or withdraws it waits for both.
   */
  const answerable = (id) => app.until(`!!${view(id)}?.querySelector('.akv-a .aop') && __pill.the().row('ask', ${J(id)})?.state === 'open'`, 15_000);
  try {
    await app.listen();
    const project = app.world.projects[0];
    const t = seedAsks(app.hub, project, "(settle)");
    await app.run(stubReads);
    const pick = (title, q, a, b) => raise(app.hub, t.thread, title, [{ id: "p", kind: "choice", question: q, options: [{ id: "a", label: a, consequence: "One way." }, { id: "b", label: b, consequence: "The other." }] }]);

    /**
     * An ask raised in the thread, answered on the thread's card with the hub paused (its answer drawn ahead of the
     * hub, as with the line down), then opened with the record's reads failing: "Couldn't load this ask", nothing
     * answerable. `byChip`: named in a message there and opened from its chip, else by its address (the thread, long by
     * then, need not be scrolled to a chip). The hub stays paused; `resume()` lets the answer reach it.
     *
     * By its chip, what the hub said of the ask is forgotten just before it is answered, so the chip has only the copy's
     * row to go on: once the row leaves the copy the chip asks the hub again (the hub paused, never answered), shows the
     * ask as the copy last held it, and opens it there. Every run takes that path, never only a run whose first draw made
     * no read of the hub's.
     */
    const queueAnswer = async (title, q, a, b, label, byChip) => {
      const id = pick(title, q, a, b);
      // What the hub's record says before the answer reaches it: a read served ahead of the queued answer.
      const before = askRow(app.hub, id);
      if (byChip) assert.ok(cmd(app.hub, "thread.send", { thread: t.thread, text: `Next: ${id}.` }).ok !== false);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(t.thread)} } })`);
      await app.until(`!!document.querySelector('.th .comp')`, 20_000);
      if (byChip) await reach(app, id);
      const card = `document.querySelector(${J(`.th article.ask[aria-label="${title}"]`)})`;
      await app.until(`(() => { const c = ${card}; return !!c?.querySelector('.aop-o') && (c.scrollIntoView({ block: 'center' }), true); })()`, 15_000);
      await app.run(`window.__rowsFor[${J(id)}] = 'fail'; true`);
      paused = hubPid(app.hub);
      process.kill(paused, "SIGSTOP");
      const reads = byChip ? await app.run(`(__pillEntities.resolver.reset(), window.__resolveAsked.length = 0, __pillEntities.resolver.reads)`) : 0;
      await app.run(`[...${card}.querySelectorAll('.aop-o')].find((o) => o.textContent.includes(${J(label)})).querySelector('input').click(); true`);
      await app.run(`[...${card}.querySelectorAll('.acts .btn')].find((b) => b.textContent.trim() === 'Choose').click(); true`);
      await app.until(`!${card}`, 10_000);
      if (byChip) {
        // The row gone from the copy: the chip asked the hub again, and has no answer. The list draws only the turns near
        // what is on screen: if it let the message go as the card left, nothing saw the row leave, and the chip drawn
        // again (once the list has settled) asks the hub as it is drawn.
        const asked = `__pillEntities.resolver.reads > ${reads} && window.__resolveAsked.includes(${J(id)}) && !__pill.the().row('ask', ${J(id)})`;
        const saw = await app.until(asked, 10_000).then(() => true, () => false);
        console.log(`re-ask: ${saw ? "as its row left" : "drawn again"}`);
        if (!saw) await reach(app, id);
        await app.until(asked, 10_000).catch(async (e) => {
          const why = await app.run(`(() => { const p = __pill.the(); const r = p.row('ask', ${J(id)}); return { reads: __pillEntities.resolver.reads, asked: window.__resolveAsked, row: r === undefined ? 'undefined' : r && { state: r.state }, pending: p.pending('ask', ${J(id)}), chip: !!document.querySelector(${J(`.ech[data-entity="${id}"]`)}), text: [...document.querySelectorAll('.th .me')].some((m) => m.textContent.includes(${J(id)})), entity: __pillEntities.entityOf(${J(id)}) === undefined ? 'undefined' : __pillEntities.entityOf(${J(id)}), last: __pillEntities.lastSeen(${J(id)})?.title ?? null }; })()`).catch(() => ({}));
          throw new Error(`${e.message}: ${J(why)}`);
        });
        assert.equal(await app.run(`__pillEntities.entityOf(${J(id)}) === undefined`), true, "the hub has not said");
        assert.equal(await app.run(`__pillEntities.lastSeen(${J(id)})?.title ?? null`), title, "the ask as the copy last held it");
        await press(app, id);
      } else await app.run(`location.hash = ${J(`#/p/${project}/inbox/${id}`)}; true`);
      await app.until(`location.hash === ${J(`#/p/${project}/inbox/${id}`)} && !!${view(id)}?.querySelector('.akv-nf .btn')`, 15_000);
      assert.equal(await app.run(`__pill.the().pending("ask", ${J(id)})`), true, "the answer drawn ahead of the hub");
      assert.equal(await app.run(`${view(id)}.querySelector('.akv-nf .nil')?.textContent.trim()`), "Couldn't load this ask");
      assert.equal(await app.run(inputs(id)), 0);
      return { id, before };
    };
    const busyOf = (id) => `(() => { const v = ${view(id)}; return { main: v?.getAttribute('aria-busy') ?? null, body: v?.querySelector('.akv-b')?.getAttribute('aria-busy') ?? null }; })()`;

    step("answered on the thread's card while the line is down, then its chip opened: read only, on its way, until the hub has it");
    const { id: band, before } = await queueAnswer("Pick the band (settle)", "Which band plays?", "The brass five", "A jazz trio", "A jazz trio", true);
    // The line back, and the hub's record read before the queued answer reaches it: still open there.
    await app.run(`window.__rowsFor[${J(band)}] = ${J(before)}; ${view(band)}.querySelector('.akv-nf .btn').click(); true`);
    await app.until(`!!${view(band)}?.querySelector('.akv-a .akv-pt')`, 10_000);
    const queued = await app.run(`(() => { const v = ${view(band)}; return { state: v.dataset.state, controls: ${controls(band)}, note: ${note(band)}, status: v.querySelector('.akv-note')?.getAttribute('role'), busy: v.getAttribute('aria-busy'), body: v.querySelector('.akv-b')?.getAttribute('aria-busy') ?? null, options: [...v.querySelectorAll('.akv-o b')].map((b) => b.textContent.trim()), err: !!v.querySelector('.akv-err') }; })()`);
    assert.deepEqual(queued, { state: "open", controls: 0, note: "Sending your answer", status: "status", busy: null, body: "true", options: ["The brass five", "A jazz trio"], err: false });
    assert.equal(await app.run(inputs(band)), 0, "never answerable while its answer is on its way");
    await new Promise((r) => setTimeout(r, 1000));
    assert.equal(await app.run(controls(band)), 0, "still nothing answerable a while on");
    await app.run(`delete window.__rowsFor[${J(band)}]; true`);
    resume();
    await waitFor("the band answered", () => askRow(app.hub, band)?.state === "answered");
    await app.until(`${view(band)}?.dataset.state === 'answered' && ${view(band)}.querySelector('.akv-o[data-chosen] b')?.textContent.trim() === 'A jazz trio' && !${view(band)}.querySelector('.akv-note, .akv-err') && !${view(band)}.querySelector('.akv-b')?.getAttribute('aria-busy')`, 15_000);
    assert.equal(await app.run(controls(band)), 0);
    assert.deepEqual(await app.run(busyOf(band)), { main: null, body: null }, "busy no more once it settled");

    step("Try again's read lost while the hub takes the answer, and the record no longer has it: not found, never stuck on Loading");
    const hall = await queueAnswer("Pick the hall (settle)", "Which hall?", "North hall", "South hall", "South hall", false);
    await app.run(`window.__rowsFor[${J(hall.id)}] = 'hold'; ${view(hall.id)}.querySelector('.akv-nf .btn').click(); true`);
    await app.until(`${view(hall.id)}?.querySelector('.akv-ld')?.textContent.trim() === 'Loading'`, 10_000);
    // The settling reads find nothing; the held read never answers.
    await app.run(`window.__rowsFor[${J(hall.id)}] = 'none'; true`);
    resume();
    await waitFor("the hall answered", () => askRow(app.hub, hall.id)?.state === "answered");
    await app.until(`${view(hall.id)}?.querySelector('.akv-nf .nil')?.textContent.trim() === 'Ask not found'`, 15_000);
    assert.equal(await app.run(`!!${view(hall.id)}.querySelector('.akv-ld, .akv-a')`), false, "no Loading, nothing of it shown");
    assert.deepEqual(await app.run(busyOf(hall.id)), { main: null, body: null });
    await app.run(`delete window.__rowsFor[${J(hall.id)}]; true`);

    step("the same, and the settling read fails: Couldn't load this ask with Try again, never stuck on Loading; then it settles");
    const lights = await queueAnswer("Pick the lights (settle)", "Which lights?", "Warm white", "Soft amber", "Soft amber", false);
    await app.run(`window.__rowsFor[${J(lights.id)}] = 'hold'; ${view(lights.id)}.querySelector('.akv-nf .btn').click(); true`);
    await app.until(`${view(lights.id)}?.querySelector('.akv-ld')?.textContent.trim() === 'Loading'`, 10_000);
    await app.run(`window.__rowsFor[${J(lights.id)}] = 'fail'; true`);
    resume();
    await waitFor("the lights answered", () => askRow(app.hub, lights.id)?.state === "answered");
    // The answer reached the hub; the read after it failed, with nothing of the ask on screen.
    await app.until(`!__pill.the().pending("ask", ${J(lights.id)}) && ${view(lights.id)}?.querySelector('.akv-nf .nil')?.textContent.trim() === "Couldn't load this ask" && !${view(lights.id)}.querySelector('.akv-ld')`, 15_000);
    assert.equal(await app.run(`${view(lights.id)}.querySelector('.akv-nf .btn')?.textContent.trim()`), "Try again");
    assert.deepEqual(await app.run(busyOf(lights.id)), { main: null, body: null });
    assert.equal(await app.run(inputs(lights.id)), 0);
    await app.run(`delete window.__rowsFor[${J(lights.id)}]; ${view(lights.id)}.querySelector('.akv-nf .btn').click(); true`);
    await app.until(`${view(lights.id)}?.dataset.state === 'answered' && ${view(lights.id)}.querySelector('.akv-o[data-chosen] b')?.textContent.trim() === 'Soft amber'`, 15_000);
    assert.equal(await app.run(controls(lights.id)), 0);

    step("an answer the hub refuses: answerable again, and it says why");
    const menu = pick("Pick the menu (settle)", "Which menu?", "Seafood", "Garden");
    await app.run(`(() => { const p = __pill.the(); const o = p.send.bind(p); p.send = (n, a, opts) => o(n, n === 'ask.answer' && window.__badAnswer ? { ...a, value: { kind: 'chosen', options: ['nope'] } } : a, opts); window.__badAnswer = true; return true; })()`);
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${menu}`)}; true`);
    await answerable(menu);
    await choose(menu, "Garden");
    await app.until(`!!${view(menu)}?.querySelector('.akv-a .ask-err') && !!${view(menu)}.querySelector('.akv-a .aop')`, 15_000);
    const refused = await app.run(`(() => { const v = ${view(menu)}; return { state: v.dataset.state, said: !!v.querySelector('.ask-err')?.textContent.trim(), src: v.querySelectorAll('.akv-acts .ask-src').length, note: ${note(menu)}, busy: v.getAttribute('aria-busy'), body: v.querySelector('.akv-b')?.getAttribute('aria-busy') ?? null, err: !!v.querySelector('.akv-err') }; })()`);
    assert.deepEqual(refused, { state: "open", said: true, src: 1, note: "", busy: null, body: null, err: false });
    assert.equal(askRow(app.hub, menu)?.state, "open", "the hub has it open still");
    await app.run("window.__badAnswer = false, true");

    step("answered here, and the ask is gone from the record: not found, never Couldn't confirm");
    const cake = pick("Pick the cake (settle)", "Which cake?", "Lemon", "Chocolate");
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${cake}`)}; true`);
    await answerable(cake);
    await app.run(`window.__rowsFor[${J(cake)}] = 'none'; true`);
    await choose(cake, "Lemon");
    await app.until(`${view(cake)}?.querySelector('.akv-nf .nil')?.textContent.trim() === 'Ask not found' && !${view(cake)}.querySelector('.akv-a')`, 15_000);
    assert.deepEqual(await app.run(busyOf(cake)), { main: null, body: null });
    await app.run(`delete window.__rowsFor[${J(cake)}]; true`);

    step("withdrawn elsewhere while open here, and the record cannot be read: neutral words, then Withdrawn");
    const flowers = pick("Pick the flowers (settle)", "Which flowers?", "Tulips", "Peonies");
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${flowers}`)}; true`);
    await answerable(flowers);
    await app.run(`window.__rowsFor[${J(flowers)}] = 'fail'; true`);
    assert.ok(cmd(app.hub, "ask.withdraw", { ask: flowers, note: "The venue does flowers." }).ok !== false);
    await app.until(`!!${view(flowers)}?.querySelector('.akv-err')`, 15_000);
    const taken = await app.run(`(() => { const v = ${view(flowers)}; return { said: v.querySelector('.akv-err p')?.textContent.trim(), controls: ${controls(flowers)}, note: ${note(flowers)} }; })()`);
    assert.deepEqual(taken, { said: "Couldn't refresh this ask", controls: 0, note: "" });
    await app.run(`delete window.__rowsFor[${J(flowers)}]; ${view(flowers)}.querySelector('.akv-err .btn').click(); true`);
    await app.until(`${view(flowers)}?.dataset.state === 'withdrawn' && ${view(flowers)}.querySelector('.akv-st')?.textContent.trim() === 'Dismissed' && !${view(flowers)}.querySelector('.akv-err')`, 15_000);

    step("open asks that are not the member's: only read, and each says why");
    const base = askRow(app.hub, t.open);
    for (const [id, more, why] of [
      ["ask_01ARZ3NDEKTSV4RRFFQ69G5FB1", { for_hive: t.thread }, "Hive answers this one"],
      ["ask_01ARZ3NDEKTSV4RRFFQ69G5FB2", { held: true }, "On hold until its project resumes"],
    ]) {
      await app.run(`window.__rowsFor[${J(id)}] = ${J({ ...base, id, ...more })}; location.hash = ${J(`#/p/${project}/needs/${id}`)}; true`);
      await app.until(`!!${view(id)}?.querySelector('.akv-a .akv-pt')`, 15_000);
      const ro = await app.run(`(() => { const v = ${view(id)}; return { state: v.dataset.state, note: ${note(id)}, controls: ${controls(id)}, busy: v.getAttribute('aria-busy') }; })()`);
      assert.deepEqual(ro, { state: "open", note: why, controls: 0, busy: null }, id);
      assert.equal(await app.run(inputs(id)), 0);
    }
    step("a legacy ask an earlier hub asked on a channel: answered here, as any other");
    const legacy = "ask_01ARZ3NDEKTSV4RRFFQ69G5FB3";
    await app.run(`window.__rowsFor[${J(legacy)}] = ${J({ ...base, id: legacy, on_channel: { channel: "chn_01ARZ3NDEKTSV4RRFFQ69G5FB4", to: "+15550100" } })}; location.hash = ${J(`#/p/${project}/needs/${legacy}`)}; true`);
    await app.until(`!!${view(legacy)}?.querySelector('.akv-a .akv-pt')`, 15_000);
    const open = await app.run(`(() => { const v = ${view(legacy)}; return { state: v.dataset.state, note: ${note(legacy)}, controls: ${controls(legacy)} }; })()`);
    assert.equal(open.state, "open", J(open));
    assert.equal(open.note, "", `not read-only: ${J(open)}`);
    assert.ok(open.controls > 0, `answerable: ${J(open)}`);
    assert.deepEqual(await app.run(bareControls), [], "a bare control on the ask's screen");

    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    resume();
    await app.close();
  }
});

for (const [width, height] of [
  [834, 1112],
  [390, 844],
]) {
  test(`an answered ask's own screen at ${width}, in Dark and in Light`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await app.listen();
      const project = app.world.projects[0];
      const t = seedAsks(app.hub, project, `(${width})`);
      for (const mode of ["ink", "paper"]) {
        step(`${width} ${mode}: opened by its address`);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/p/${project}/needs/${t.answered}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        // Every part drawn through, its answer or Not answered included, before it is measured.
        await app.until(`!!${view(t.answered)}?.querySelector('.akv-a') && ${view(t.answered)}.querySelectorAll('.akv-pt').length === 3 && !!${view(t.answered)}.querySelector('[data-part="extra"] .akv-na')`, 20_000);
        const look = await app.run(`(() => { const v = ${view(t.answered)}; const bk = v.querySelector('.akv-bk'); const r = bk.getBoundingClientRect(); const h = v.querySelector('.akv-h').getBoundingClientRect(); return {
          inset: Math.round(h.left - v.getBoundingClientRect().left),
          title: v.querySelector('h1')?.textContent.trim(),
          header: !!v.querySelector(':scope > .pgh'),
          back: bk.getAttribute('aria-label'),
          backSize: [Math.round(r.width), Math.round(r.height)],
          chosen: [...v.querySelectorAll('.akv-o[data-chosen] b')].map((b) => b.textContent.trim()),
          na: v.querySelector('[data-part="extra"] .akv-na')?.textContent.trim(),
          qs: [...v.querySelectorAll('.akv-q')].map((q) => q.textContent.trim()),
        }; })()`);
        assert.equal(look.title, `Plan the launch (${width})`);
        assert.equal(look.header, width <= 600, "a phone's page header, with its back button");
        assert.equal(look.back, "Back to Inbox");
        if (width <= 600) assert.ok(look.backSize[0] >= 44 && look.backSize[1] >= 44, `a phone's target: ${J(look.backSize)}`);
        if (width <= 600) assert.ok(look.inset >= 12 && look.inset <= 24, `the screen's own inset on a phone, never doubled: ${look.inset}`);
        assert.deepEqual(look.chosen, ["The roof terrace"]);
        assert.equal(look.na, "Not answered");
        assert.deepEqual(look.qs, ["Which venue for the launch?", "Anything to tell the caterers?", "What should the evening be called?"]);
        assert.equal(await app.run(inputs(t.answered)), 0);
        assert.ok(await app.run(noOverflow), `nothing runs off the side at ${width}: ${J(await app.run(`(() => { const m = document.querySelector('.main.akv'); const r = m.getBoundingClientRect(); return [...m.querySelectorAll('*')].filter((e) => { const b = e.getBoundingClientRect(); return b.width && b.right > r.right + 1; }).slice(0, 6).map((e) => e.tagName + '.' + e.className + ' ' + Math.round(e.getBoundingClientRect().right) + '/' + Math.round(r.right)); })()`))}`);
        assert.deepEqual(await app.run(bareControls), [], "a bare control on the ask's screen");
        if (SHOTS) await app.shot(join(SHOTS, `ask-answered-${width}-${mode}.png`));
      }
      assert.deepEqual(pageErrors(app), [], `nothing went wrong on the page at ${width}`);
    } finally {
      await app.close();
    }
  });
}

/**
 * Waits until the ask's own screen shows it as it ended: `until`, and on a timeout what the screen, the device's copy
 * and the hub each had of it (which of them was behind), so a miss says where the answer stopped.
 */
const shownEnded = (app, id, until) =>
  app.until(until, 15_000).catch(async (e) => {
    const why = await app
      .run(`(() => { const id = ${J(id)}; const v = ${view(id)}; const copy = (() => { try { const p = globalThis.__pill?.the?.(); const r = p?.row?.('ask', id); return { row: r === undefined ? 'unwatched' : r === null ? null : { state: r.state, rev: r.rev ?? null }, pending: p?.pending?.('ask', id) ?? null }; } catch (err) { return { unread: String(err?.message ?? err).slice(0, 160) }; } })(); const kept = (() => { try { return globalThis.__pillAskRows?.keptAsk?.(id)?.state ?? null; } catch { return null; } })(); return { hash: location.hash, view: v ? { state: v.dataset.state ?? null, busy: v.getAttribute('aria-busy'), parts: [...v.querySelectorAll('.akv-pt')].map((s) => s.dataset.part), na: [...v.querySelectorAll('.akv-na')].map((n) => n.closest('[data-part]')?.dataset.part ?? '?'), form: !!v.querySelector('.akv-a .aop'), note: v.querySelector('.akv-note')?.textContent.trim() ?? null, err: v.querySelector('.akv-err, .akv-nf')?.textContent.trim() ?? null } : null, copy, kept }; })()`)
      .catch((err) => ({ unread: String(err?.message ?? err).slice(0, 160) }));
    throw new Error(`${e.message}: ${J({ ...why, hub: hubAsk(app.hub, id) })}`);
  });

/**
 * The screen's watch of an ask is told once that the copy has none, and nothing after: a copy says nothing of a row it
 * never held, so its leaving (the answer taken) never reaches the screen. As when the line fell behind while it was
 * raised and answered.
 */
const neverHeld = (id) => `(() => { const p = __pill.the(); const o = p.watchRow.bind(p); p.watchRow = (kind, key, fn) => kind === 'ask' && key === ${J(id)} ? (queueMicrotask(() => fn(null, false)), () => {}) : o(kind, key, fn); return true; })()`;
/** The commands the page sends, by name, from now on (`window.__sent`). */
const spySends = `(() => { const p = __pill.the(); if (p.__sendSpy) return true; const o = p.send.bind(p); p.__sendSpy = true; window.__sent = []; p.send = (n, a, opts) => (window.__sent.push(n), o(n, a, opts)); return true; })()`;

test("a branching ask on its own screen: only the parts asked, never a follow-up nobody was asked", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const t = seedAsks(app.hub, project, "(branch)");
    const parts = [
      { id: "where", kind: "choice", question: "Indoors or out?", options: [{ id: "in", label: "Indoors", consequence: "The hall." }, { id: "out", label: "Outdoors", consequence: "The park." }] },
      { id: "rain", kind: "text", question: "And if it rains?", when: { selected: { part: "where", option: "out" } } },
    ];

    step("answered without the follow-up: two parts, one shown, no Not answered");
    const done = raise(app.hub, t.thread, "Pick the setting (branch)", parts);
    answer(app.hub, done, "where", { kind: "chosen", options: ["in"] });
    await waitFor("answered", () => askRow(app.hub, done)?.state === "answered");
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${done}`)}; true`);
    await app.until(`${view(done)}?.dataset.state === 'answered' && ${view(done)}.querySelectorAll('.akv-pt').length === 1`, 15_000);
    assert.equal(await app.run(`!!${view(done)}.querySelector('[data-part="rain"]')`), false, "the follow-up nobody was asked is not shown");
    assert.equal(await app.run(`${view(done)}.querySelectorAll('.akv-na').length`), 0, "never Not answered for it");

    step("open: the follow-up comes in under the answer that calls for it, and goes when another is picked");
    const open = raise(app.hub, t.thread, "Pick the setting again (branch)", parts);
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${open}`)}; true`);
    await app.until(`!!${view(open)}?.querySelector('.akv-a .aop')`, 15_000);
    assert.equal(await app.run(`!!${view(open)}.querySelector('[data-part="rain"]')`), false, "no live control for a part not asked");
    const pick = (label) => `[...${view(open)}.querySelectorAll('[data-part="where"] .aop-o')].find((o) => o.textContent.includes(${J(label)})).querySelector('input').click()`;
    await app.run(pick("Outdoors"));
    await app.until(`!!${view(open)}.querySelector('[data-part="rain"] textarea')`);
    await app.run(pick("Indoors"));
    await app.until(`!${view(open)}.querySelector('[data-part="rain"]')`);

    step("sent with the follow-up left out: the ask is answered, as the record and the device both decide it");
    await app.run(`${view(open)}.querySelector('.akb .btn.pri').click(); true`);
    await waitFor("the open one answered", () => askRow(app.hub, open)?.state === "answered");
    await shownEnded(app, open, `${view(open)}?.dataset.state === 'answered' && ${view(open)}.querySelectorAll('.akv-na').length === 0`);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("an ask answered on its own screen while the device's copy never held it shows as the hub took it", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const t = seedAsks(app.hub, project, "(unheld)");
    const id = raise(app.hub, t.thread, "Pick the release day (unheld)", [
      { id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }] },
    ]);

    step("the copy never holds it, as when the line fell behind while it was raised and answered: only the record shows it");
    await app.run(neverHeld(id));
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${id}`)}; true`);
    await app.until(`${view(id)}?.dataset.state === 'open' && !!${view(id)}.querySelector('.akv-a .aop')`, 15_000);

    step("answered there: once the hub takes it, the record is read again and the ask shows answered, nothing left to type");
    await app.run(`[...${view(id)}.querySelectorAll('[data-part="day"] .aop-o')].find((o) => o.textContent.includes('Monday')).querySelector('input').click(); true`);
    await app.run(`${view(id)}.querySelector('.akb .btn.pri').click(); true`);
    await waitFor("answered on the hub", () => askRow(app.hub, id)?.state === "answered");
    await shownEnded(app, id, `${view(id)}?.dataset.state === 'answered' && !!${view(id)}.querySelector('[data-part="day"] .akv-o[data-chosen]')`);
    assert.equal(await app.run(inputs(id)), 0, "nothing left to answer");
    assert.deepEqual(await app.run(`[...${view(id)}.querySelectorAll('.akv-o[data-chosen] b')].map((b) => b.textContent.trim())`), ["Monday"]);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("an ask of two parts the copy never held, both answered in one step on its screen, shows as the hub took them", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const t = seedAsks(app.hub, project, "(unheld, two)");
    const id = raise(app.hub, t.thread, "Plan the release (unheld, two)", [
      { id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }] },
      { id: "who", kind: "choice", question: "Who writes the notes?", options: [{ id: "ana", label: "Ana", consequence: "She knows the changes." }, { id: "ben", label: "Ben", consequence: "He has the time." }] },
    ]);

    step("the copy never holds it: only the record shows it, both parts asked");
    await app.run(neverHeld(id));
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${id}`)}; true`);
    await app.until(`${view(id)}?.dataset.state === 'open' && !!${view(id)}.querySelector('[data-part="day"] .aop') && !!${view(id)}.querySelector('[data-part="who"] .aop')`, 15_000);

    step("both answered and sent in one step (ask.answer_many): once the hub takes them the ask shows answered, both chosen");
    await app.run(spySends);
    const pick = (part, label) => `[...${view(id)}.querySelectorAll('[data-part="${part}"] .aop-o')].find((o) => o.textContent.includes(${J(label)})).querySelector('input').click()`;
    await app.run(`${pick("day", "Monday")}; ${pick("who", "Ana")}; true`);
    await app.run(`${view(id)}.querySelector('.akb .btn.pri').click(); true`);
    await waitFor("answered on the hub", () => askRow(app.hub, id)?.state === "answered");
    await shownEnded(app, id, `${view(id)}?.dataset.state === 'answered' && !!${view(id)}.querySelector('[data-part="day"] .akv-o[data-chosen]') && !!${view(id)}.querySelector('[data-part="who"] .akv-o[data-chosen]')`);
    const sent = await app.run(`window.__sent.filter((n) => n.startsWith('ask.'))`);
    assert.deepEqual(sent, ["ask.answer_many"], "both answers went in one step");
    assert.equal(await app.run(inputs(id)), 0, "nothing left to answer");
    assert.deepEqual(await app.run(`[...${view(id)}.querySelectorAll('.akv-o[data-chosen] b')].map((b) => b.textContent.trim())`), ["Monday", "Ana"]);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("an ask the copy never held, answered while the record's read fails: never answerable again, read once the line is back", async (t) => {
  const app = await openApp({ restartable: true, signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const t = seedAsks(app.hub, project, "(unheld, unread)");
    const id = raise(app.hub, t.thread, "Pick the release day (unheld, unread)", [
      { id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }] },
    ]);
    await app.run(neverHeld(id));
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${id}`)}; true`);
    await app.until(`${view(id)}?.dataset.state === 'open' && !!${view(id)}.querySelector('.akv-a .aop')`, 15_000);

    step("answered there; the hub takes it, and the record's read after it fails: the last of it stays, read only, and it says so");
    await app.run(stubReads);
    await app.run(`window.__rowsFor[${J(id)}] = 'fail'; window.__samePage = true; true`);
    await app.run(`[...${view(id)}.querySelectorAll('[data-part="day"] .aop-o')].find((o) => o.textContent.includes('Monday')).querySelector('input').click(); true`);
    await app.run(`${view(id)}.querySelector('.akb .btn.pri').click(); true`);
    await waitFor("answered on the hub", () => askRow(app.hub, id)?.state === "answered");
    await shownEnded(app, id, `!!${view(id)}?.querySelector('.akv-err')`);
    const held = await app.run(`(() => { const v = ${view(id)}; return { state: v.dataset.state, controls: v.querySelectorAll('.aop, .acts .btn').length, said: v.querySelector('.akv-err p')?.textContent.trim(), body: v.querySelector('.akv-b')?.getAttribute('aria-busy') ?? null, sending: v.querySelectorAll('.akv-note').length }; })()`);
    assert.deepEqual(held, { state: "open", controls: 0, said: "Couldn't confirm your answer yet", body: "true", sending: 0 });
    assert.equal(await app.run(inputs(id)), 0, "never answerable again from the hub's yes");

    step("the record readable again: nothing moves by itself until the line is back, then it is read and shows answered");
    await app.run(`delete window.__rowsFor[${J(id)}]; true`);
    await new Promise((r) => setTimeout(r, 1000));
    assert.equal(await app.run(`!!${view(id)}.querySelector('.akv-err') && ${inputs(id)} === 0`), true, "still read only, saying so");
    await app.restartHub();
    await app.until(`${view(id)}?.dataset.state === 'answered' && !!${view(id)}.querySelector('[data-part="day"] .akv-o[data-chosen]') && !${view(id)}.querySelector('.akv-err')`, 30_000);
    assert.equal(await app.run(`window.__samePage === true`), true, "read again on the same page (its line back), never a reload");
    assert.equal(await app.run(inputs(id)), 0, "nothing left to answer");
    assert.deepEqual(await app.run(`[...${view(id)}.querySelectorAll('.akv-o[data-chosen] b')].map((b) => b.textContent.trim())`), ["Monday"]);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});
