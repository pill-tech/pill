// Drafts kept on the device: the words typed in any composer, and the
// citations, comments and references waiting with them, outlive a switch to
// another thread, a reload, and the client closed and opened again (a new tab
// of the same browser: nothing of the old tab's session, the device's store
// whole). Away from it, a thread or discussion holding a draft says Draft in
// the sidebar and on Home; a new thread or discussion begun and left heads
// its list with its first line, opens again where it was, and is discarded
// in one tap; sent or emptied, the mark goes. A routine's run, a helper and a
// project's task thread are read, not messaged: no composer, and never listed
// among Discussions (nor a routine's run among Home's Threads); a picture
// its ask brings still opens full size, to look at only.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, evalInSession } from "./browser.mjs";
/** The demo's discussions asked again and again: while one works, it is folded into Working. */
import { BUSY } from "../demo/seed.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
/** A command from a thread's seat, as an agent sends it. */
const cmdAs = (hub, name, args, thread) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--as-thread-id", thread, "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const step = (what) => console.log(`step: ${what}`);
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Types into the composer on screen as a person does: each change an input event. */
const type = (text) => `(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(text)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const msg = `(document.querySelector('#msg')?.value ?? null)`;
/** The rows of a sidebar list (Threads or Discussions), as drawn. */
const listed = (label) => `[...document.querySelectorAll('.col section[aria-label=${label}] li')].map((li) => ({
  id: li.dataset.threadId ?? null,
  name: li.querySelector('.row .one')?.textContent.trim() ?? '',
  draft: !!li.querySelector('.row .dft'),
  fresh: li.classList.contains('ndr'),
  size: Number(li.getAttribute('aria-setsize') || 0),
}))`;
const row = (label, id) => `(${listed(label)}).find((r) => r.id === ${J(id)}) ?? null`;
/** As the sidebar reads it (`grouping.ts`): a turn runs now, not one waiting in the queue for a slot. */
const runsNow = (t) => t.state === "running" || (!!t.turn && t.state !== "queued");
const openThread = (project, id) => `__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`;
const titled = (title) => `document.querySelector('#th-title')?.textContent === ${J(title)}`;
/** Stop on the live strip's Thinking/writing line (`Live` in thread/Thread.tsx), as drawn. */
const tkStop = `[...document.querySelectorAll('.th .live .tk button')].some((b) => b.textContent.trim() === "Stop")`;
/**
 * Records from now on, in ms since it starts (`window.__tkStop`), each span the live strip's Stop is drawn, and whether
 * the thread showed its wait for a slot (`.th .live.slw`) instead: what a slow page drew between two polls.
 */
const watchTkStop = `(() => {
  window.__tkStopObs?.disconnect();
  const t0 = performance.now();
  const w = (window.__tkStop = { spans: [], slotWaitAt: null, on: false });
  const note = () => {
    const at = Math.round(performance.now() - t0);
    const on = ${tkStop};
    if (on && !w.on) w.spans.push([at, null]);
    if (!on && w.on) w.spans.at(-1)[1] = at;
    w.on = on;
    if (w.slotWaitAt === null && document.querySelector('.th .live.slw')) w.slotWaitAt = at;
  };
  window.__tkStopObs = new MutationObserver(note);
  window.__tkStopObs.observe(document.body, { childList: true, subtree: true, characterData: true });
  note();
  return true;
})()`;
/** What `watchTkStop` saw: the first and last ms Stop was drawn, how long its first span lasted, and how many spans. */
const tkStopSeen = `(() => {
  const w = window.__tkStop;
  if (!w) return null;
  const first = w.spans[0] ?? null;
  const last = w.spans.at(-1) ?? null;
  return { firstSeenMs: first?.[0] ?? null, lastSeenMs: last ? last[1] ?? null : null, continuousDurationMs: first && first[1] !== null ? first[1] - first[0] : null, spans: w.spans, drawnNow: w.on, slotWaitAt: w.slotWaitAt };
})()`;

/** Another tab of the same browser (the device's store, a session of its own), as a client opened again. */
async function sameDevice(app) {
  const { targetId } = await app.cdp("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId, flatten: true });
  await app.cdp("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false }, sessionId);
  await app.cdp("Page.enable", {}, sessionId);
  await app.cdp("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_TEST__ = true;" }, sessionId);
  await app.cdp("Page.navigate", { url: `http://127.0.0.1:${app.port}/` }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(app.cdp, sessionId, expression);
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}`);
      await sleep(50);
    }
  };
  await until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
  return { run, until, close: () => app.cdp("Target.closeTarget", { targetId }) };
}

test("drafts are kept on the device and marked where they wait", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // On Opus 5.5, which nothing in the demo serves: each "Hello" waits in its queue whatever room This Mac has, so the
    // threads stay rows of Threads (a turn that runs would carry its row into the Working fold, out of this list).
    const made = (title) => madeId(cmd(app.hub, "thread.create", { title, harness: "claude-code", model: "Opus 5.5" }));
    const A = made("Draft keeper A");
    const B = made("Draft keeper B");
    const C = made("Draft keeper C");
    assert.ok(A && B && C, "the Home threads were made");
    for (const id of [A, B, C]) cmd(app.hub, "thread.send", { thread: id, text: "Hello" });

    step("words typed in a thread stay with it when another is opened, and its row says Draft");
    await app.run(openThread(null, A));
    await app.until(`${titled("Draft keeper A")} && !!document.querySelector('#msg')`, 20_000);
    await app.run(type("Hold this thought\nand the next line"));
    assert.equal(await app.run(`localStorage.getItem('pill:draft:${A}')`), "Hold this thought\nand the next line", "kept on the device");
    assert.equal(await app.run(`sessionStorage.getItem('pill:draft:${A}')`), null, "not in the tab's session");
    assert.equal((await app.run(row("Threads", A)))?.draft, false, "the thread on screen is not marked");
    await app.run(openThread(null, B));
    await app.until(`${titled("Draft keeper B")} && !!document.querySelector('#msg')`);
    assert.equal(await app.run(msg), "", "B's composer starts empty");
    await app.until(`(${row("Threads", A)})?.draft === true`);
    assert.equal((await app.run(row("Threads", B)))?.draft, false, "B has nothing waiting");
    assert.equal(await app.run(`document.querySelector('.col li[data-thread-id=${J(A)}] .dft').textContent`), "Draft");

    step("a draft of only a citation, a comment or a reference is a draft too");
    await app.run(`__pill.drafts.cite(${J(C)}, "a passage worth quoting")`);
    await app.until(`(${row("Threads", C)})?.draft === true`);
    await app.run(`__pill.drafts.note(${J(B)}, "Look at line one")`);
    await app.run(`__pill.drafts.ref(${J(B)}, { kind: "thread", id: ${J(A)}, title: "Draft keeper A" })`);
    assert.equal(await app.run(`__pill.drafts.has(${J(B)})`), true);

    step("Home's list says Draft beside each thread holding one");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.htl')`, 20_000);
    const home = await app.run(`[...document.querySelectorAll('.htl .htr')].map((b) => ({ name: b.querySelector('.ht-name').textContent, draft: !!b.querySelector('.dft') }))`);
    for (const name of ["Draft keeper A", "Draft keeper B", "Draft keeper C"]) assert.equal(home.find((h) => h.name === name)?.draft, true, `${name} on Home: ${J(home)}`);

    step("a reload with the tab's session gone gives every part back");
    await app.run(`sessionStorage.clear(); window.__before = true; location.reload(); true`);
    await app.until(`!window.__before && typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await app.run(openThread(null, A));
    await app.until(`${titled("Draft keeper A")} && ${msg} === ${J("Hold this thought\nand the next line")}`, 20_000);
    assert.equal(await app.run(`(async () => (await __pill.canvas.notes(${J(B)})).map((n) => n.text))()`).then(J), J(["Look at line one"]));
    assert.equal(await app.run(`(async () => (await __pill.canvas.refs(${J(B)})).map((r) => r.id))()`).then(J), J([A]));
    await app.run(openThread(null, C));
    await app.until(`${titled("Draft keeper C")} && [...document.querySelectorAll('#msg .ich[data-type=quote] .icht')].some((q) => q.textContent === "a passage worth quoting")`);

    step("the client opened again (a new tab, nothing of the old session) has them, and keeps what it types");
    const again = await sameDevice(app);
    try {
      await again.run(openThread(null, A));
      await again.until(`${titled("Draft keeper A")} && ${msg} === ${J("Hold this thought\nand the next line")}`, 20_000);
      await again.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await again.until(`!!document.querySelector('.htl')`);
      await again.run(openThread(null, B));
      await again.until(`${titled("Draft keeper B")} && !!document.querySelector('#msg')`);
      await again.run(type("Typed in the other tab"));
      assert.equal(await app.run(`localStorage.getItem('pill:draft:${B}')`), "Typed in the other tab");
      await again.run(type(""));
    } finally {
      await again.close();
    }

    step("sent, the draft is gone and its mark with it");
    await app.run(openThread(null, A));
    await app.until(`${titled("Draft keeper A")} && ${msg} === ${J("Hold this thought\nand the next line")}`);
    await app.run(`document.querySelector('.comp:not([data-parked] *) .snd').click()`);
    await app.until(`${msg} === ''`);
    assert.equal(await app.run(`localStorage.getItem('pill:draft:${A}')`), null, "a sent draft is not kept");
    await app.run(openThread(null, C));
    await app.until(titled("Draft keeper C"));
    await app.until(`(${row("Threads", A)})?.draft === false`);

    step("emptied, the same: nothing whitespace kept behind");
    await app.run(type("   "));
    assert.equal(await app.run(`localStorage.getItem('pill:draft:${C}')`), null, "blank words are not a draft");
    // The quote went into the words once its composer was drawn: off the list, and emptied with them.
    await app.until(`localStorage.getItem('pill:cites:${C}') === null`);
    await app.run(openThread(null, B));
    await app.until(titled("Draft keeper B"));
    await app.until(`(${row("Threads", C)})?.draft === false`);

    step("a new thread begun and left heads Threads with its first line; opened, it is all there");
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`document.querySelector('#nt-t')?.textContent === "New thread" && !!document.querySelector('#msg')`);
    await app.run(type("Plan the offsite\nwith the whole team"));
    await app.run(openThread(null, B));
    await app.until(titled("Draft keeper B"));
    await app.until(`(${listed("Threads")})[0]?.fresh === true`);
    const fresh = (await app.run(listed("Threads")))[0];
    assert.deepEqual({ name: fresh.name, draft: fresh.draft }, { name: "Plan the offsite", draft: true });
    assert.equal(await app.run(`document.querySelector('.col li.ndr button[aria-label="Discard draft"]') !== null`), true);
    await app.run(`document.querySelector('.col li.ndr .row').click()`);
    await app.until(`document.querySelector('#nt-t')?.textContent === "New thread" && ${msg} === ${J("Plan the offsite\nwith the whole team")}`);
    assert.equal(await app.run(`!!document.querySelector('.col li.ndr')`), false, "not twice: its composer is on screen");

    step("Home's own composer is the same draft, so Home shows no row for it either");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.htl') && ${msg} === ${J("Plan the offsite\nwith the whole team")}`);
    assert.equal(await app.run(`!!document.querySelector('.col li.ndr')`), false);

    step("Discard throws it away in one tap");
    await app.run(openThread(null, B));
    await app.until(`!!document.querySelector('.col li.ndr')`);
    await app.run(`document.querySelector('.col li.ndr button[aria-label="Discard draft"]').click()`);
    await app.until(`!document.querySelector('.col li.ndr')`);
    assert.equal(await app.run(`localStorage.getItem('pill:draft:new:home')`), null);

    step("typing a draft's words wakes no reader of its comments, so no diff draws its comments again");
    await app.until(titled("Draft keeper B"));
    await app.run(`__pill.drafts.watch("notesB", "notes", ${J(B)})`);
    await sleep(200);
    const before = await app.run(`__pill.drafts.woken("notesB")`);
    assert.ok(before >= 1, "the reader ran once");
    for (const w of ["W", "Wo", "Wor", "Word", "Words"]) await app.run(type(w));
    await sleep(300);
    assert.equal(await app.run(`localStorage.getItem('pill:draft:${B}')`), "Words", "the words were kept");
    assert.equal(await app.run(`__pill.drafts.woken("notesB")`), before, "not woken by the words");
    await app.run(`__pill.drafts.note(${J(B)}, "A comment wakes it")`);
    await app.until(`__pill.drafts.woken("notesB") > ${before}`);
    await app.run(type(""));

    step("a new discussion begun and left heads Discussions; sent, it goes");
    const project = app.world.projects[0];
    const hive = new Set(rows(app.hub, "role").filter((r) => r.project_role === "hive").map((r) => r.id));
    // A quiet one: a discussion working is folded into Working, out of the list, and one waiting for a slot starts
    // working a moment later. Never a hub's hidden check-in (never listed).
    // Waited for: early on, every discussion may still be on the seed's first turn (running, or queued for a slot).
    const idle = () => rows(app.hub, "thread").find((t) => t.project === project && hive.has(t.role) && t.state !== "archived" && !(Number(t.snoozed_until ?? 0) > Date.now()) && t.origin?.kind !== "routine" && t.parent?.as !== "helper" && !BUSY.includes(t.title) && !runsNow(t) && t.state !== "queued" && t.origin?.hidden !== true);
    let discussion = idle();
    for (const end = Date.now() + 90_000; !discussion && Date.now() < end; await sleep(300)) discussion = idle();
    assert.ok(discussion, "a discussion in the project");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`document.querySelector('#nt-t')?.textContent === "New discussion" && !!document.querySelector('#msg')`);
    await app.run(type("What ships first"));
    await app.run(openThread(project, discussion.id));
    await app.until(`!!document.querySelector('#th-title') && !!document.querySelector('#msg')`);
    await app.until(`(${listed("Discussions")})[0]?.fresh === true`);
    assert.equal((await app.run(listed("Discussions")))[0].name, "What ships first");
    assert.equal(await app.run(`localStorage.getItem(${J(`pill:draft:new:${project}`)})`), "What ships first");

    step("a discussion's own draft marks it, kept in the list past the first rows");
    await app.run(type("A reply to finish later"));
    await app.run(`document.querySelector('.col li.ndr .row').click()`);
    await app.until(`${msg} === "What ships first"`);
    await app.until(`(${row("Discussions", discussion.id)})?.draft === true`);
    await app.run(`document.querySelector('.comp:not([data-parked] *) .snd').click()`);
    await app.until(`document.querySelector('#th-title') !== null && document.querySelector('#nt-t') === null`, 20_000);
    assert.equal(await app.run(`localStorage.getItem(${J(`pill:draft:new:${project}`)})`), null);
    await app.until(`!document.querySelector('.col li.ndr')`);
    // Cleared for what comes after.
    await app.run(openThread(project, discussion.id));
    await app.until(`${msg} === "A reply to finish later"`);
    await app.run(type(""));
  } finally {
    await app.close();
  }
});

test("a routine's run, a helper and a task thread are read, not messaged, and kept out of Discussions and Threads", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const hive = new Set(rows(app.hub, "role").filter((r) => r.project_role === "hive").map((r) => r.id));
    const threads = rows(app.hub, "thread");
    const discussion = threads.find((t) => t.project === project && hive.has(t.role) && t.state !== "archived" && !(Number(t.snoozed_until ?? 0) > Date.now()) && t.origin?.kind !== "routine" && t.parent?.as !== "helper");
    const routines = rows(app.hub, "routine");
    const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
    const homeRoutine = routines.find((r) => !r.scope?.project && r.scope?.kind !== "project") ?? routine;
    assert.ok(discussion && routine, "the seed has a discussion and a routine");
    const made = (args) => madeId(cmd(app.hub, "thread.create", args));
    // A task: Hive starts it naming no role, so it is in the project's Workhorse role and no helper. The lean seed
    // starts its role threads as Hive's helpers, so the test starts its own.
    const taskId = madeId(cmdAs(app.hub, "thread.create", { project, title: "A task of its own" }, discussion.id));
    const task = rows(app.hub, "thread").find((t) => t.id === taskId);
    assert.ok(task && task.role && !hive.has(task.role) && task.parent?.as !== "helper", `a task thread: ${JSON.stringify(task)}`);
    const ranHere = made({ project, title: "Routine run in the project", origin: { kind: "routine", routine: routine.id } });
    const ranHome = made({ title: "Routine run at Home", harness: "claude-code", origin: { kind: "routine", routine: homeRoutine.id } });
    const helper = made({ project, title: "A helper of the discussion", parent: { thread: discussion.id, as: "helper" } });
    const home = made({ title: "A Home thread to talk in", harness: "claude-code" });
    const homeHelper = made({ title: "A helper of a Home thread", harness: "claude-code", parent: { thread: home, as: "helper" } });
    const toStop = made({ project, title: "Routine run to stop", origin: { kind: "routine", routine: routine.id } });
    assert.ok(ranHere && ranHome && helper && home && homeHelper && toStop, "made");
    // Each the newest of its list, were it listed.
    for (const id of [ranHere, ranHome, helper, home, homeHelper]) cmd(app.hub, "thread.send", { thread: id, text: "Go" });
    const hidden = ["Routine run in the project", "A helper of the discussion", "Routine run at Home", str(task.title)].filter(Boolean);

    step("Discussions: Hive's threads only");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`(${listed("Discussions")}).length > 0`, 20_000);
    await app.run(`document.querySelector('.col section[aria-label=Discussions] [data-more-toggle=expand]')?.click(); true`);
    await sleep(300);
    const discussions = await app.run(listed("Discussions"));
    for (const name of hidden) assert.ok(!discussions.some((d) => d.name === name), `${name} is not a discussion: ${J(discussions.map((d) => d.name))}`);
    // Hive's threads in play: those working (not pinned) folded into Working, the rest in the list. The demo's busy
    // discussions come and go from Working as their turns run, so the two are read together until they agree.
    const inPlay = () => {
      const now = Date.now();
      // A hub's check-in with Hive (`origin.hidden`) is never listed (`listedThread`).
      return rows(app.hub, "thread").filter((t) => t.project === project && hive.has(t.role) && t.origin?.kind !== "routine" && t.origin?.hidden !== true && t.parent?.as !== "helper" && t.state !== "archived" && !(Number(t.snoozed_until ?? 0) > now)).length;
    };
    let shown = null;
    for (const end = Date.now() + 15_000; Date.now() < end; await sleep(300)) {
      // Every row drawn: a discussion back from Working may push the list past the first rows again.
      shown = await app.run(`(() => { document.querySelector('.col section[aria-label=Discussions] [data-more-toggle=expand]')?.click(); const l = ${listed("Discussions")}; return { size: l.find((d) => d.size)?.size ?? 0, working: Number(document.querySelector('.col .tfl[aria-label=Working] .rc')?.textContent ?? 0) }; })()`);
      if (shown.size + shown.working === inPlay()) break;
    }
    assert.equal(shown.size + shown.working, inPlay(), `as many discussions as Hive's threads in play, listed or working: ${J(shown)}`);

    step("Threads at Home: no routine's run and no helper, in the column or Home's list");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`(${listed("Threads")}).some((r) => r.name === "A Home thread to talk in")`, 20_000);
    assert.ok(!(await app.run(listed("Threads"))).some((r) => r.name === "Routine run at Home"));
    assert.ok(!(await app.run(listed("Threads"))).some((r) => r.name === "A helper of a Home thread"));
    await app.until(`[...document.querySelectorAll('.htl .ht-name')].some((n) => n.textContent === "A Home thread to talk in")`);
    assert.ok(!(await app.run(`[...document.querySelectorAll('.htl .ht-name')].map((n) => n.textContent)`)).includes("Routine run at Home"));

    step("opened: no composer where there is no one to message");
    for (const [where, id, title] of [
      [project, ranHere, "Routine run in the project"],
      [null, ranHome, "Routine run at Home"],
      [project, helper, "A helper of the discussion"],
      [project, task.id, str(task.title)],
      [null, homeHelper, "A helper of a Home thread"],
    ]) {
      await app.run(openThread(where, id));
      await app.until(`document.querySelector('#th-title')?.textContent === ${J(title || "New thread")}`, 20_000);
      await sleep(400);
      assert.equal(await app.run(`!!document.querySelector('.th .cmp, #msg')`), false, `${title}: no composer`);
    }

    step("a routine's run that is thinking or writing still has Stop, and nothing to comment into");
    // A plain reply ("Go"): every action in it already done, so Stop stays on its Thinking/writing line for the whole
    // turn, about 7.7 s, as the stand-in streams its words; the reply carries the files it changed. This Mac runs 8
    // turns at once and the demo's busy discussions and the turns just sent hold slots, so the turn may first wait in
    // the queue, drawn as a wait for a slot with no Stop: the 20 s for Stop starts once the hub runs it.
    await app.run(openThread(project, toStop));
    await app.until(titled("Routine run to stop"), 20_000);
    const hubRow = () => rows(app.hub, "thread").find((t) => t.id === toStop) ?? null;
    const before = hubRow();
    let sentAt = 0;
    let wasQueued = false;
    /** Where the turn stands, on the hub, in the page's store and as drawn: for a failure to say why. */
    const diag = async (what) => {
      const all = rows(app.hub, "thread");
      const t = all.find((x) => x.id === toStop) ?? null;
      const mac = (() => {
        try {
          return rows(app.hub, "place").find((p) => p.name === "This Mac")?.id ?? null;
        } catch {
          return null;
        }
      })();
      const on = (x) => !mac || x.place === mac;
      const running = all.filter((x) => runsNow(x) && on(x)).map((x) => x.title);
      const queued = all.filter((x) => x.state === "queued" && on(x)).map((x) => x.title);
      const page = await app
        .run(`(() => {
          const r = __pill.the().row('thread', ${J(toStop)});
          const live = document.querySelector('.th .live');
          return {
            store: r ? { state: r.state ?? null, turn: r.turn ?? null, last_turn: r.last_turn ?? null } : null,
            title: document.querySelector('#th-title')?.textContent ?? null,
            live: live ? live.outerHTML.slice(0, 3000) : null,
            slotWait: document.querySelector('.th .live.slw')?.outerHTML.slice(0, 1500) ?? null,
            stop: ${tkStopSeen},
          };
        })()`)
        .catch((e) => ({ error: String(e?.message ?? e).slice(0, 500) }));
      return J({
        what,
        sinceSendMs: Date.now() - sentAt,
        wasQueued,
        hub: t && { state: t.state ?? null, turn: t.turn ?? null, last_turn: t.last_turn ?? null, queued: t.queued ?? null, place: t.place ?? null },
        thisMac: { place: mac, running: { count: running.length, titles: running }, queued: { count: queued.length, titles: queued } },
        page,
      });
    };
    await app.run(watchTkStop);
    sentAt = Date.now();
    cmd(app.hub, "thread.send", { thread: toStop, text: "Go" });
    // Running on the hub, or already drawn, or already over (it ran between two reads): no longer waiting for a slot.
    for (const end = Date.now() + 45_000; ; await sleep(100)) {
      const t = hubRow();
      if (t?.state === "queued") wasQueued = true;
      if ((t && runsNow(t)) || (await app.run(`!!window.__tkStop?.spans.length`))) break;
      if (t && !t.turn && t.last_turn && t.last_turn !== before?.last_turn) break;
      if (Date.now() > end) throw new Error(`the routine's run never ran: ${await diag("waiting for the hub to run it")}`);
    }
    const ranAfterMs = Date.now() - sentAt;
    await app.until(tkStop, 20_000).catch(async (e) => {
      throw new Error(`${e.message}\n${await diag("waiting for Stop on .th .live .tk")}`);
    });
    assert.equal(await app.run(`!!document.querySelector('.th .cmp, #msg')`), false, "still no composer");
    await app.until(`!!document.querySelector('.th .chg')`, 20_000);
    // Its files, when the hub reads them, still offer no comment and no check to add to a message.
    await app.until(`document.querySelectorAll('.th .chg .pzfl > .pz-d').length > 0`, 15_000).catch(() => null);
    assert.equal(await app.run(`!!document.querySelector('.th .chg .chc')`), false, "no Add comments");
    assert.equal(await app.run(`[...document.querySelectorAll('.th .chg .cha .lk')].some((b) => b.textContent.includes("to my message"))`), false, "no check to add");
    // For the record: how long Stop stayed drawn, once the turn is over.
    await app.until(`!!window.__tkStop && !window.__tkStop.on && window.__tkStop.spans.length > 0`, 15_000).catch(() => null);
    console.log(`stop-window: ${J({ wasQueued, ranAfterMs, ...(await app.run(tkStopSeen)) })}`);
    await app.run(`(window.__tkStopObs?.disconnect(), true)`);

    step("a routine's runs open from Routines, newest first");
    // UNIFIED_SPEC 7.11: the list's row is one link to the routine's page (`#/runs/<routine>`), whose Runs section
    // ends in its threads (`.rth`), its Latest then its History.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs" } })`);
    const link = `[...document.querySelectorAll('.main ul.rl a.rt-row')].find((a) => a.getAttribute('href').endsWith(${J(`/runs/${routine.id}`)}))`;
    await app.until(`!!(${link})`, 20_000);
    await app.run(`(${link}).click()`);
    await app.until(`location.hash.endsWith(${J(`/runs/${routine.id}`)}) && !!document.querySelector('.main .rt-pg')`, 20_000);
    const runRows = await app.until(`(() => { const r = [...document.querySelectorAll('.main .rt-pg .rth .rtr')].map((b) => ({ id: b.dataset.threadId, name: b.querySelector('.one').textContent })); return r.some((x) => x.id === ${J(ranHere)}) && r; })()`, 20_000);
    assert.deepEqual(runRows.filter((r) => r.id === toStop || r.id === ranHere).map((r) => r.name), ["Routine run to stop", "Routine run in the project"], "newest first");
    assert.ok(runRows.every((r) => !/[\u00b7\u2014]|thr_/.test(r.name)), J(runRows));
    await app.run(`document.querySelector(${J(`.main .rt-pg .rth .rtr[data-thread-id="${ranHere}"]`)}).click()`);
    await app.until(titled("Routine run in the project"), 20_000);

    step("a Home thread and a Hive discussion have their composer");
    await app.run(openThread(null, home));
    await app.until(`${titled("A Home thread to talk in")} && !!document.querySelector('#msg')`, 20_000);
    await app.run(openThread(project, discussion.id));
    await app.until(`!!document.querySelector('#msg')`, 20_000);
  } finally {
    await app.close();
  }
});

test("a picture on an ask from a routine's run opens full size, and its notes go with the answer, never on a draft", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const routines = rows(app.hub, "routine");
    const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
    assert.ok(routine, "the seed has a routine");
    const ran = madeId(cmd(app.hub, "thread.create", { project, title: "Routine run with evidence", origin: { kind: "routine", routine: routine.id } }));
    assert.ok(ran, "made");
    // Five pictures, one opaque pixel each, a whole PNG, each its own colour (so each is kept apart, by its own hash).
    const PNGS = [
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==",
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGM4oaEBAALUARkFUI+kAAAAAElFTkSuQmCC",
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGPQWGADAAH4AQV029onAAAAAElFTkSuQmCC",
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGOwqj0JAAJ1AYFn4oOhAAAAAElFTkSuQmCC",
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGOwqj0CAAJwAXzI4j8oAAAAAElFTkSuQmCC",
    ];
    const ats = PNGS.map((data) => {
      const kept = cmd(app.hub, "picture.upload", { data });
      const at = kept?.result?.output?.at ?? kept?.output?.at ?? kept?.result?.at ?? null;
      assert.ok(at, `kept: ${J(kept).slice(0, 400)}`);
      return at;
    });
    assert.equal(new Set(ats).size, 5, "five pictures, kept apart");
    // The hub's answer for each of the ask's pictures is held until let go (`__picHeld.go(at)`) or refused
    // (`__picHeld.fail(at)`), so a picture is pressed while still read, every run; any other picture (a project's icon)
    // is read at once. Held from before the ask is raised, so nothing that shows the ask reads one of them unheld. Each
    // is let go within a few seconds: a read held past `HUB_WITHIN` (15s, `pictures.ts`) gives up, and the picture shows
    // as not available instead.
    await app.run(`(() => {
      const c = __pill.the(), read = c.picture.bind(c), ours = new Set(${J(ats)}), gates = {};
      const gate = (at) => (gates[at] ??= (() => { let go, no; const p = new Promise((r, j) => ((go = r), (no = j))); return { p, go, no }; })());
      window.__picHeld = { asked: new Set(), go: (at) => gate(at).go(), fail: (at) => gate(at).no(new Error("refused")) };
      c.picture = (at) => (ours.has(at) ? (window.__picHeld.asked.add(at), gate(at).p.then(() => read(at))) : read(at));
      return true;
    })()`);
    const TITLE = "Is the chart on the dashboard right";
    const raised = cmd(app.hub, "ask.raise", {
      thread: ran,
      title: TITLE,
      blocking: true,
      attachments: ats.map((a) => ({ kind: "picture", at: a })),
      parts: [{ kind: "approve", action: "Publish the chart", does: "Puts the new chart on the dashboard.", where: "dev", undo: "Take the chart down again" }],
    });
    assert.ok(rows(app.hub, "ask").some((a) => a.title === TITLE && a.state === "open"), J(raised).slice(0, 600));
    const keys = `Object.keys(localStorage).filter((k) => k.startsWith('pill:') && k.endsWith(${J(`:${ran}`)}))`;
    const before = await app.run(keys);

    step("opened from Needs you, it fills the column, whole; the picture is a button");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`(() => { for (const b of document.querySelectorAll('.gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.gp .sa')) b.click(); return [...document.querySelectorAll('.ar')].some((r) => r.textContent.includes(${J(TITLE)})); })()`, 20_000);
    await app.run(`[...document.querySelectorAll('.ar')].find((r) => r.textContent.includes(${J(TITLE)})).click()`);
    await app.until(`document.querySelectorAll('.main.akv .lge li').length > 0`, 20_000);
    // A picture the hub keeps is never named by its hash.
    const picture = `[...document.querySelectorAll('.main.akv .lge li button.ln')].find((b) => b.textContent.trim() === 'Picture')`;
    await app.until(`!!${picture}`, 20_000);
    // The ask's pictures, in the order it brings them; one still read is drawn as its shape, busy, with no picture yet.
    const pic = (i) => `[...document.querySelectorAll('.main.akv .lge li button.lge-pic')].filter((b) => b.textContent.trim() === 'Picture')[${i}]`;
    const reading = (i) => `(${pic(i)}?.closest('li').getAttribute('aria-busy') === 'true' && !${pic(i)}.querySelector('img'))`;
    const drawn = (i) => `(${pic(i)}?.querySelector('img')?.getAttribute('src') ?? '')`;
    // The picture the Deliverable Overlay shows now: each open draws its own bytes at an address of its own.
    const shownSrc = `(document.querySelector('.dlo img.dla-img')?.getAttribute('src') ?? '')`;
    const held = `(() => [...document.querySelectorAll('.main.akv .lge li')].filter((li) => li.textContent.includes('Picture')).map((li) => ({ busy: li.getAttribute('aria-busy'), cls: li.className, img: !!li.querySelector('img'), text: li.textContent.trim().slice(0, 60) })))()`;
    // At most four are read at once (`MEDIA_CONCURRENCY`, `asks/askMedia.ts`): all five are drawn busy, the fifth's read
    // waiting its turn.
    const askedFor = `${J(ats)}.map((at) => window.__picHeld.asked.has(at))`;
    await app.until(`window.__picHeld.asked.size === 4 && ${reading(0)} && ${reading(1)} && ${reading(2)} && ${reading(3)} && ${reading(4)}`, 15_000).catch(async (e) => {
      throw new Error(`${e.message}\n  asked ${await app.run("window.__picHeld.asked.size")}; rows ${J(await app.run(held))}`);
    });
    assert.deepEqual(await app.run(askedFor), [true, true, true, true, false], "four read at once, in the ask's order; the fifth waits");
    // The fifth picture's row, kept by itself: once the fourth cannot be read it has no picture to count by.
    await app.run(`(window.__failRow2 = ${pic(4)}.closest('li'), true)`);
    await app.run(`window.__picHeld.go(${J(ats[1])})`);
    await app.until(`${drawn(1)}.startsWith('data:image/') && ${reading(0)} && ${reading(2)} && ${reading(3)} && ${reading(4)}`, 15_000);
    await app.until(`window.__picHeld.asked.has(${J(ats[4])})`, 5_000);

    // Pressed while read: the picture says it is opening (busy, one word beside it, said from the page's one live region,
    // never from inside the busy row), and stays pressable.
    const pending = (i) => `(${pic(i)}?.getAttribute('aria-busy') === 'true' && ${pic(i)}.closest('li').querySelector('.lge-w')?.textContent?.trim() === 'Opening…' && !${pic(i)}.closest('li').querySelector('[role], [aria-live]') && !${pic(i)}.disabled)`;
    const idle = (i) => `(${pic(i)}?.getAttribute('aria-busy') === null && !${pic(i)}.closest('li').querySelector('.lge-w'))`;
    const focused = (i) => `(document.activeElement === ${pic(i)})`;
    const said = `(document.querySelector('[data-announcer="polite"]')?.textContent.trim() ?? '')`;
    const saidNow = `document.querySelector('[data-announcer="polite"] span')`;

    step("held, it takes a picture's shape, 240 by 150 whatever its name, and never runs past a narrower row");
    const shape = (i) => `(() => { const r = ${pic(i)}.querySelector('.lge-sk').getBoundingClientRect(); return { w: Math.round(r.width), h: Math.round(r.height) }; })()`;
    assert.deepEqual(await app.run(shape(0)), { w: 240, h: 150 }, "a short name never narrows it");
    const narrow = await app.run(`(() => {
      const li = ${pic(0)}.closest('li'), was = li.style.cssText;
      li.style.cssText = was + ';width:180px;box-sizing:border-box';
      const s = ${pic(0)}.querySelector('.lge-sk').getBoundingClientRect(), b = li.getBoundingClientRect(), pad = parseFloat(getComputedStyle(li).paddingRight);
      const out = { w: Math.round(s.width), h: Math.round(s.height), room: Math.round(b.width - pad - parseFloat(getComputedStyle(li).paddingLeft)), inside: s.right <= b.right - pad + 0.5, over: li.scrollWidth - li.clientWidth };
      li.style.cssText = was;
      return out;
    })()`);
    assert.ok(narrow.w === narrow.room && narrow.w < 240 && narrow.h === 150 && narrow.inside && narrow.over <= 0, `as wide as a narrow row lets it be, never past it: ${J(narrow)}`);
    assert.deepEqual(await app.run(shape(0)), { w: 240, h: 150 });

    step("pressed while read and it cannot be read: it says why, and focus stays on its row, never the page's body");
    await app.run(`(window.__failRow = ${pic(3)}.closest('li'), ${pic(3)}.focus(), ${pic(3)}.click(), true)`);
    await app.until(`${pending(3)} && ${focused(3)}`, 5_000);
    await app.run(`window.__picHeld.fail(${J(ats[3])})`);
    await app.until(`window.__failRow.querySelector('.q.lge-f')?.textContent.trim() === 'Preview unavailable'`, 15_000);
    const failed = await app.run(`(() => { const li = window.__failRow, a = document.activeElement; return { pic: !!li.querySelector('.lge-pic'), busy: li.getAttribute('aria-busy'), waits: !!li.querySelector('.lge-w'), name: li.querySelector('.lge-t')?.textContent.trim(), mark: li.querySelector('.lge-ic use')?.getAttribute('href'), focus: a === li ? 'row' : a === document.body ? 'body' : a?.className ?? null, connected: li.isConnected }; })()`);
    assert.deepEqual(failed, { pic: false, busy: null, waits: false, name: "Picture", mark: "#i-img", focus: "row", connected: true }, "its name, a picture's mark, why, and focus on its row");
    await app.until(`${said} === 'Picture: Preview unavailable'`, 5_000);

    step("its row holds the focus only while it has it: left, its tabindex goes (never a click's target, nor in Tab's order)");
    assert.equal(await app.run(`window.__failRow.getAttribute('tabindex')`), "-1", "focusable while it holds the focus");
    await app.run(`(window.__failRow.blur(), true)`);
    assert.deepEqual(await app.run(`[document.activeElement === document.body, window.__failRow.hasAttribute('tabindex')]`), [true, false], "left, it lets its tabindex go");

    // Safari, and the iPhone's and iPad's web views, never focus a button pressed: the press waits with the focus on the
    // page's body, and the row takes it there all the same (no wait added: the held pictures' reads stay within HUB_WITHIN).
    step("pressed while read with nothing focused (Safari's press) and it cannot be read: focus on its row, never the page's body");
    const pic5 = `window.__failRow2.querySelector('button.lge-pic')`;
    await app.run(`(${pic5}.click(), true)`);
    await app.until(`${pic5}?.getAttribute('aria-busy') === 'true' && window.__failRow2.querySelector('.lge-w')?.textContent?.trim() === 'Opening…'`, 5_000);
    assert.equal(await app.run(`document.activeElement === document.body`), true, "nothing focused by the press");
    await app.run(`window.__picHeld.fail(${J(ats[4])})`);
    await app.until(`window.__failRow2.querySelector('.q.lge-f')?.textContent.trim() === 'Preview unavailable' && document.activeElement === window.__failRow2`, 15_000);
    const failed2 = await app.run(`(() => { const li = window.__failRow2; return { pic: !!li.querySelector('.lge-pic'), mark: li.querySelector('.lge-ic use')?.getAttribute('href'), why: li.querySelector('.q.lge-f')?.textContent.trim(), tabindex: li.getAttribute('tabindex') }; })()`);
    assert.deepEqual(failed2, { pic: false, mark: "#i-img", why: "Preview unavailable", tabindex: "-1" }, "a picture's mark, why, and focus on its row");
    await app.run(`(window.__failRow2.blur(), true)`);
    assert.deepEqual(await app.run(`[document.activeElement === document.body, window.__failRow2.hasAttribute('tabindex')]`), [true, false], "left, it lets its tabindex go");

    step("a press while it is read never takes the place of a file opened after it");
    assert.equal(await app.run(idle(0)), true, "unpressed, it says nothing of opening");
    await app.run(`(${pic(0)}.focus(), true)`);
    assert.equal(await app.run(focused(0)), true, "the picture takes focus");
    await app.run(`${pic(0)}.click()`);
    await app.until(`${pending(0)} && ${said} === 'Opening…'`, 5_000);
    assert.equal(await app.run(focused(0)), true, "pressed, it keeps focus");
    // Pressed again while it waits: still one press, said once.
    await app.run(`(window.__said = ${saidNow}, true)`);
    await app.run(`${pic(0)}.click()`);
    await sleep(250);
    assert.deepEqual(await app.run(`[${pending(0)}, ${focused(0)}, ${saidNow} === window.__said]`), [true, true, true], "a second press waits on, said once");

    step("a Review opened while it waits ends the wait at once; closed, nothing opens in its place");
    await app.run(`(__pill.canvas.review({ kind: "page", name: "Launch plan", page: "pag_01JD0000000000000000000000", version: 1, content: "## Plan\\n\\nShip the cart first." }, null), true)`);
    await app.until(`!!document.querySelector('.rvx')`, 10_000);
    await app.until(`${idle(0)} && ${reading(0)}`, 2_000);
    await app.run(`document.querySelector('.rvx .rvh button[aria-label=Close]').click()`);
    await app.until(`!document.querySelector('.rvx')`);
    await sleep(300);
    assert.deepEqual(await app.run(`[${idle(0)}, ${reading(0)}, !!document.querySelector('.dlo, .rvx')]`), [true, true, false], "its wait let go, nothing opened");
    assert.equal(await app.run(focused(0)), true, "focus back on the picture, never the page's body");

    await app.run(`${pic(0)}.click()`);
    await app.until(pending(0), 5_000);
    assert.equal(await app.run(focused(0)), true);
    await app.run(`${pic(1)}.click()`);
    await app.until(`${shownSrc} !== ''`, 15_000);
    // Another file opened ends the wait at once, still read: never left saying it opens.
    await app.until(`${idle(0)} && ${reading(0)}`, 5_000);
    const other = await app.run(shownSrc);
    assert.equal(await app.run(`!!document.querySelector('.rvx')`), false, "the Deliverable Overlay, never the legacy Review");
    await app.run(`window.__picHeld.go(${J(ats[0])})`);
    await app.until(`${drawn(0)}.startsWith('data:image/')`, 15_000);
    await sleep(400);
    assert.equal(await app.run(shownSrc), other, "the file opened after the press is still the one shown");
    assert.equal(await app.run(`document.querySelectorAll('.dlo img.dla-img').length`), 1);
    await app.run(`document.querySelector('.dlo .dlv-bar .dlv-close').click()`);
    await app.until(`!document.querySelector('.dlo')`);

    step("pressed while it is still read, it opens full size once read: the press is never lost");
    // Still read, not given up on (`HUB_WITHIN`): a slow run fails here, for what it is.
    assert.equal(await app.run(reading(2)), true, "the third picture is still being read");
    await app.run(`${pic(2)}.click()`);
    await sleep(300);
    assert.equal(await app.run(`!!document.querySelector('.dlo')`), false, "nothing to show before it is read");
    assert.equal(await app.run(pending(2)), true, "pressed while read, it says it is opening");
    await app.run(`window.__picHeld.go(${J(ats[2])})`);
    await app.until(`!!document.querySelector('.dlo') && ${idle(2)}`, 15_000);

    step("opened: the picture, full size; its notes go with the ask's answer, never on a draft");
    const big = `document.querySelector('.dlo img.dla-img')`;
    await app.until(`!!${big} && ${big}.complete && ${big}.naturalWidth > 0`, 15_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`(document.querySelector('.dlo')?.outerHTML ?? 'no overlay').slice(0, 2500)`)}`);
    });
    assert.equal(await app.run(`!!document.querySelector('.rvx')`), false, "the Deliverable Overlay, never the legacy Review");
    assert.equal(await app.run(`document.querySelector('.dlo .dlv-title')?.textContent`), "Picture", "a picture the hub keeps is never titled by its hash");
    assert.equal(await app.run(`document.querySelector('.dlo .dlv')?.dataset.context`), "ask");
    const field = `document.querySelector('.dlo .dlv-notes-field textarea')`;
    if (!(await app.run(`!!${field}`))) await app.run(`document.querySelector('.dlo .dlv-notes-btn').click()`);
    await app.until(`!!${field}`);
    await app.run(`(() => { const t = ${field}; t.value = 'The legend hides the last bar'; t.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.run(`document.querySelector('.dlo .dlv-notes-field button[type=submit]').click()`);
    await app.until(`(document.querySelector('.dlo .dlo-count')?.textContent ?? '').trim() === '1 note'`);

    step("Done closes it; the note waits on the ask, and nothing is kept for a message");
    await app.run(`document.querySelector('.dlo .dlo-done').click()`);
    await app.until(`!document.querySelector('.dlo')`);
    assert.deepEqual(await app.run(keys), before, "no draft entry");
    assert.equal(await app.run(`Object.keys(localStorage).some((k) => k.startsWith('pill:notes:') && ${J(ats)}.some((a) => (localStorage.getItem(k) ?? '').includes(a)))`), false, "no note on any picture in any draft");
    await app.until(`[...document.querySelectorAll('.main.akv .ank .ankc')].some((c) => c.textContent.includes('The legend hides the last bar'))`);

    step("opened again, Back closes it the same");
    await app.run(`${picture}.click()`);
    await app.until(`!!document.querySelector('.dlo img.dla-img')`);
    await app.run(`document.querySelector('.dlo .dlv-bar .dlv-close').click()`);
    await app.until(`!document.querySelector('.dlo')`);
    assert.deepEqual(await app.run(keys), before, "still no draft entry");

    step("Approve: the note goes in the answer's comment");
    await app.run(`[...document.querySelectorAll('.main.akv .akb .acts > button')].find((b) => b.textContent.trim() === 'Approve').click()`);
    const deadline = Date.now() + 15_000;
    let answer = null;
    while (!answer && Date.now() < deadline) {
      answer = rows(app.hub, "ask").find((a) => a.title === TITLE)?.parts?.[0]?.answer ?? null;
      if (!answer) await sleep(150);
    }
    assert.ok(answer, "answered");
    assert.deepEqual(answer.value, { kind: "yes" });
    // The third of the five the ask brings: named by its place, so the asker knows which one the note is on.
    assert.match(answer.note ?? "", /1\. Picture #3, the whole picture: The legend hides the last bar/, J(answer));
    assert.ok(!/sha256:/.test(answer.note ?? ""), "never the picture's hash");
  } finally {
    await app.close();
  }
});

/**
 * The thread's queue strip opened, as the member opens it: it is drawn folded (`.qh`, "Queued" and its count), its
 * messages (`.qt`) and their buttons only once opened. True once open; a strip already open is left as it is.
 */
const QUEUE_OPEN = `(() => { const h = document.querySelector('.th .qs .qh'); if (!h) return false; if (h.getAttribute('aria-expanded') !== 'true') h.click(); return h.getAttribute('aria-expanded') === 'true'; })()`;
/** A queued message whose words hold `words`, in the opened strip. */
const queued = (words) => `(${QUEUE_OPEN} && [...document.querySelectorAll('.th .qs .qt')].some((m) => m.textContent.includes(${JSON.stringify(words)})))`;

test("a queued message edited in the composer gives the draft back when done or let go", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const thread = app.world.threads[0];
    await app.run(openThread(project, thread));
    await app.until(`document.querySelector('#th-title')?.textContent === 'Client address in the dashboard' && !!document.querySelector('#msg')`, 20_000);
    // While its blocking ask waits, a message goes to the queue and stays there. Its first turn ended by the hub's
    // record, not only by the page (which may not have drawn that turn yet): sent while it runs, the words would go
    // to that turn, and the queued message edited here would be gone from the queue before the edit lands.
    const held = () => {
      const t = rows(app.hub, "thread").find((x) => x.id === thread);
      return !!t && !t.turn && !!t.last_turn && rows(app.hub, "ask").some((a) => a.thread === thread && a.blocking && a.state === "open");
    };
    for (const end = Date.now() + 30_000; !held(); await sleep(150)) assert.ok(Date.now() < end, "its first turn ended, its blocking ask waiting");
    // The turn's own live line gone; the live end (`.le`, U2-A 7.2) stays, naming what holds the thread (its ask).
    await app.until(`!document.querySelector('.th .live:not(.le)') && !document.querySelector('.th .le [aria-label="Stop this turn"]')`, 30_000);
    await app.run(type("Queued words to edit"));
    await app.run(`document.querySelector('.comp').requestSubmit(); true`);
    await app.until(queued("Queued words to edit"), 15_000);

    step("a draft typed while a message waits, then the queued message edited and let go");
    await app.run(type("A draft kept aside"));
    await app.until(`${QUEUE_OPEN} && !!document.querySelector('.th .qs button[aria-label="Edit in the composer"]')`);
    await app.run(`document.querySelector('.th .qs button[aria-label="Edit in the composer"]').click()`);
    await app.until(`${msg} === "Queued words to edit"`);
    assert.equal(await app.run(`localStorage.getItem('pill:draft:${thread}')`), "A draft kept aside", "the edit is not the draft");
    await app.run(`document.querySelector('#msg').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
    await app.until(`${msg} === "A draft kept aside"`);
    assert.equal(await app.run(`localStorage.getItem('pill:draft:${thread}')`), "A draft kept aside");

    step("edited and saved, the same");
    await app.until(`${QUEUE_OPEN} && !!document.querySelector('.th .qs button[aria-label="Edit in the composer"]')`);
    await app.run(`document.querySelector('.th .qs button[aria-label="Edit in the composer"]').click()`);
    await app.until(`${msg} === "Queued words to edit"`);
    await app.run(type("Queued words, edited"));
    await app.run(`document.querySelector('.comp').requestSubmit(); true`);
    await app.until(`${msg} === "A draft kept aside"`);
    await app.until(queued("Queued words, edited"), 15_000);
    assert.equal(await app.run(`localStorage.getItem('pill:draft:${thread}')`), "A draft kept aside");
  } finally {
    await app.close();
  }
});

test("a new draft carrying files reads as its words and its files' names, never a token or an id, and opens with its chips", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const ATT = "att_01ARZ3NDEKTSV4RRFFQ69G5FAY";
    const ATT2 = "att_01ARZ3NDEKTSV4RRFFQ69G5FB0";
    const SHOT = "Screenshot 2026-12-09 at 6.35.41_PM.png";
    const away = madeId(cmd(app.hub, "thread.create", { title: "Somewhere else", harness: "claude-code" }));
    assert.ok(away, "a thread to go to");
    cmd(app.hub, "thread.send", { thread: away, text: "Hello" });
    /** The new draft's row: its words, every word and attribute under it, its mark and what a screen reader hears. */
    const drawn = `(() => { const li = document.querySelector('.col li.ndr'); if (!li) return null; const attrs = [...li.querySelectorAll('*')].flatMap((e) => ['title', 'aria-label'].map((a) => e.getAttribute(a) ?? '')); const nda = li.querySelector('.row > .nda'); return { one: li.querySelector('.row .one').textContent.trim(), all: li.textContent, attrs: attrs.join('|'), html: li.innerHTML, tip: li.querySelector('.row').getAttribute('title') ?? '', icon: nda?.querySelector('use')?.getAttribute('href') ?? null, n: nda?.dataset.n ?? null, sr: [...li.querySelectorAll('.row .sr')].map((s) => s.textContent).join(''), draft: !!li.querySelector('.row .dft') }; })()`;
    const leaks = (r) => /\[\[pill:|pill-(att|ref|file):\/\/|att_[0-9A-Z]{26}/.test(`${r.all}|${r.attrs}`);
    const newThread = async () => {
      await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
      await app.until(`document.querySelector('#nt-t')?.textContent === "New thread" && !!document.querySelector('#msg')`, 20_000);
    };
    const leave = async () => {
      await app.run(openThread(null, away));
      await app.until(`${titled("Somewhere else")} && !!document.querySelector('.col li.ndr')`, 20_000);
    };

    step("a picture first and words after: the words lead, the picture is marked before them, its name on hover");
    await newThread();
    await app.run(type(`[[pill:att:${ATT}:${SHOT}]]\nWhen drafts involve attachments`));
    await app.until(`document.querySelectorAll('#msg .ich[data-token-type=att]').length === 1`);
    assert.equal(await app.run(`localStorage.getItem('pill:draft:new:home')`), `[[pill:att:${ATT}:${SHOT}]]\nWhen drafts involve attachments`, "kept in the wire's form");
    await leave();
    let r = await app.run(drawn);
    assert.equal(r.one, "When drafts involve attachments", J(r));
    assert.equal(r.icon, "#i-image");
    assert.equal(r.n, null, "one picture: no count");
    assert.equal(r.tip, SHOT);
    assert.equal(r.sr, ", 1 image attached");
    assert.equal(r.draft, true);
    assert.ok(!leaks(r), `nothing of the wire's form or an id: ${r.html}`);

    step("opened again, the picture is a chip, never its token; one the hub does not keep shows its icon, not a broken picture");
    // Every read of a kept picture, and how it ended.
    await app.run(`(() => { const p = __pill.the(); const o = p.read.bind(p); window.__picReads = []; p.__readBefore = o; p.read = (n, a) => { if (n !== 'attachment.picture') return o(n, a); const r = { args: a, done: false, ok: null }; window.__picReads.push(r); return o(n, a).then((v) => ((r.done = true), (r.ok = typeof v?.bytes_b64 === 'string'), v), (e) => ((r.done = true), (r.ok = false), Promise.reject(e))); }; return true; })()`);
    await app.run(`document.querySelector('.col li.ndr .row').click()`);
    await app.until(`document.querySelector('#nt-t')?.textContent === "New thread" && document.querySelectorAll('#msg .ich[data-token-type=att]').length === 1`);
    const chip = await app.until(`(() => { const c = document.querySelector('#msg .ich[data-token-type=att]'); return c && { text: document.querySelector('#msg').textContent, label: c.querySelector('.icht')?.textContent ?? '', icon: c.querySelector('svg use')?.getAttribute('href') ?? null }; })()`);
    assert.equal(chip.label, SHOT);
    assert.ok(!/\[\[pill:|att_/.test(chip.text), chip.text);
    // The hub asked once, with no thread (the draft has none yet), and it keeps no such picture: the icon stays.
    const fakeRead = await app.until(`window.__picReads.find((r) => r.args.attachment === ${J(ATT)} && r.done) ?? false`, 15_000);
    assert.deepEqual({ thread: "thread" in fakeRead.args, ok: fakeRead.ok }, { thread: false, ok: false }, J(fakeRead));
    await app.until(`__pillWords.imageCacheState().reading === 0`);
    assert.equal(await app.run(`new Promise((r) => requestAnimationFrame(() => r(document.querySelector('#msg .ich[data-token-type=att] .icth') === null && document.querySelector('#msg .ich[data-token-type=att] svg use')?.getAttribute('href'))))`), "#i-image");

    step("only files: one by its name; more by how many, and a count beside words");
    await app.run(type(`[[pill:att:${ATT}:${SHOT}]]`));
    await leave();
    r = await app.run(drawn);
    assert.deepEqual({ one: r.one, icon: r.icon, n: r.n }, { one: SHOT, icon: "#i-image", n: null }, J(r));
    assert.ok(!leaks(r), r.html);
    await app.run(`document.querySelector('.col li.ndr .row').click()`);
    await app.until(`document.querySelectorAll('#msg .ich[data-token-type=att]').length === 1`);
    await app.run(type(`[[pill:att:${ATT}:a.png]] [[pill:att:${ATT2}:report[1].pdf]]`));
    await leave();
    r = await app.run(drawn);
    assert.deepEqual({ one: r.one, icon: r.icon, n: r.n, tip: r.tip, sr: r.sr }, { one: "2 attachments", icon: "#i-clip", n: null, tip: "a.png\nreport[1].pdf", sr: ", 2 attachments" }, J(r));
    assert.ok(!leaks(r), r.html);
    await app.run(`document.querySelector('.col li.ndr .row').click()`);
    await app.until(`document.querySelectorAll('#msg .ich[data-token-type=att]').length === 2`);
    await app.run(type(`Two to look at [[pill:att:${ATT}:a.png]] [[pill:att:${ATT2}:b.png]]`));
    await leave();
    r = await app.run(drawn);
    assert.deepEqual({ one: r.one, icon: r.icon, n: r.n, sr: r.sr }, { one: "Two to look at", icon: "#i-image", n: "2", sr: ", 2 images attached" }, J(r));

    step("a reference and a file on a node read as their names");
    await app.run(`document.querySelector('.col li.ndr .row').click()`);
    await app.until(`document.querySelectorAll('#msg .ich[data-token-type=att]').length === 2`);
    await app.run(type(`See [[pill:ref:thread:${away}]] and [[pill:file:nod_01ARZ3NDEKTSV4RRFFQ69G5FAZ:/work/src/Sidebar.tsx]]`));
    await leave();
    r = await app.until(`(() => { const r = ${drawn}; return r && r.one === "See Somewhere else and Sidebar.tsx" && r; })()`);
    assert.equal(r.icon, null, "no files, no mark");
    assert.ok(!/thr_|nod_|\[\[pill:/.test(`${r.all}|${r.attrs}`), r.html);

    step("a picture the hub keeps shows small in its chip when the draft is opened again");
    await app.run(`document.querySelector('.col li.ndr .row').click()`);
    await app.until(`document.querySelector('#nt-t')?.textContent === "New thread" && !!document.querySelector('#msg')`);
    await app.run(type(""));
    const DOT = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    await app.run(`(() => { const bytes = Uint8Array.from(atob(${J(DOT)}), (c) => c.charCodeAt(0)); document.querySelector('#msg').__api.upload(new File([bytes], 'dot.png', { type: 'image/png' })); return true; })()`);
    await app.until(`(() => { const c = document.querySelector('#msg .ich[data-token-type=att]'); return !!c && !c.hasAttribute('data-pending'); })()`, 20_000);
    await app.until(`/\\[\\[pill:att:att_[0-9A-Z]{26}:dot\\.png\\]\\]/.test(localStorage.getItem('pill:draft:new:home') ?? '')`);
    // The page's own preview, while the composer that uploaded it is on screen.
    const before = await app.until(`document.querySelector('#msg .ich[data-token-type=att] img.icth')?.getAttribute('src') || false`);
    const dot = await app.run(`/\\[\\[pill:att:(att_[0-9A-Z]{26}):dot\\.png\\]\\]/.exec(localStorage.getItem('pill:draft:new:home'))[1]`);
    await leave();
    r = await app.run(drawn);
    assert.deepEqual({ one: r.one, icon: r.icon }, { one: "dot.png", icon: "#i-image" }, J(r));
    // Its page's own copy went with the composer: what it shows now is the hub's.
    await app.run(`document.querySelector('.col li.ndr .row').click()`);
    const after = await app.until(`(() => { const i = document.querySelector('#msg .ich[data-token-type=att] img.icth'); return !!i && i.complete && i.naturalWidth === 1 && i.getAttribute('src'); })()`, 20_000);
    assert.notEqual(after, before, "a fresh address, not the unmounted composer's preview");
    const kept = await app.run(`window.__picReads.filter((r) => r.args.attachment === ${J(dot)}).map((r) => ({ thread: 'thread' in r.args, ok: r.ok, max_px: r.args.max_px, fit: r.args.fit }))`);
    assert.ok(kept.length >= 1 && kept.every((r) => !r.thread) && kept.some((r) => r.ok), `read from the hub's kept copy, with no thread: ${J(kept)}`);
    // Asked small: a chip never reads the picture whole (a 1px picture comes as it is kept).
    assert.ok(kept.every((r) => r.max_px === 96 && r.fit === "cover"), `as a thumbnail: ${J(kept)}`);

    step("a large picture comes back from the hub as a square thumbnail cut from its middle, as its chip shows it");
    await app.run(type(""));
    // A tall page's capture, each pixel a step off so it does not pack down to nothing.
    await app.run(`(async () => {
      const c = document.createElement('canvas');
      c.width = 300;
      c.height = 1200;
      const x = c.getContext('2d');
      const d = x.createImageData(300, 1200);
      let seed = 7;
      for (let i = 0; i < d.data.length; i += 4) {
        seed = (seed * 1103515245 + 12345) >>> 0;
        d.data[i] = 40 + ((seed >>> 16) & 15);
        d.data[i + 1] = Math.floor(i / 4 / 300 / 4);
        d.data[i + 2] = 200 - ((seed >>> 20) & 15);
        d.data[i + 3] = 255;
      }
      x.putImageData(d, 0, 0);
      const blob = await new Promise((r) => c.toBlob(r, 'image/png'));
      document.querySelector('#msg').__api.upload(new File([blob], 'page.png', { type: 'image/png' }));
      return true;
    })()`);
    await app.until(`(() => { const c = document.querySelector('#msg .ich[data-token-type=att]'); return !!c && !c.hasAttribute('data-pending'); })()`, 20_000);
    await app.until(`/\\[\\[pill:att:att_[0-9A-Z]{26}:page\\.png\\]\\]/.test(localStorage.getItem('pill:draft:new:home') ?? '')`);
    const page = await app.run(`/\\[\\[pill:att:(att_[0-9A-Z]{26}):page\\.png\\]\\]/.exec(localStorage.getItem('pill:draft:new:home'))[1]`);
    // The page's own preview, while the composer that uploaded it is on screen: the picture whole.
    const whole = await app.until(`(() => { const i = document.querySelector('#msg .ich[data-token-type=att] img.icth'); return !!i && i.complete && i.naturalWidth > 0 && { w: i.naturalWidth, h: i.naturalHeight }; })()`);
    assert.deepEqual(whole, { w: 300, h: 1200 });
    await leave();
    await app.run(`document.querySelector('.col li.ndr .row').click()`);
    // Read back from the hub: 96 by 96, its short side made 96 and its middle kept, never a sliver 24 across.
    const square = await app.until(`(() => { const i = document.querySelector('#msg .ich[data-token-type=att] img.icth'); return !!i && i.complete && i.naturalWidth > 0 && i.naturalWidth !== 300 && { w: i.naturalWidth, h: i.naturalHeight }; })()`, 20_000);
    assert.deepEqual(square, { w: 96, h: 96 }, "the hub's square thumbnail, not the picture whole");
    const asked = await app.run(`window.__picReads.filter((r) => r.args.attachment === ${J(page)}).map((r) => ({ thread: 'thread' in r.args, ok: r.ok, max_px: r.args.max_px, fit: r.args.fit }))`);
    assert.ok(asked.length >= 1 && asked.every((r) => !r.thread && r.max_px === 96 && r.fit === "cover") && asked.some((r) => r.ok), J(asked));
    await app.run(`document.querySelector('#msg').value = ''; document.querySelector('#msg').dispatchEvent(new InputEvent('input', { bubbles: true })); true`);
    await app.run(`(() => { const p = __pill.the(); p.read = p.__readBefore; return true; })()`);
  } finally {
    await app.close();
  }
});

/** Drafts' records in the journal (`draftJournal.ts`), by name; with no journal it fails, never waits for good. */
const journaled = `new Promise((done, fail) => {
  const open = indexedDB.open('pill-drafts-v1');
  open.onerror = () => fail(open.error);
  open.onsuccess = () => {
    try {
      const all = open.result.transaction('entries').objectStore('entries').getAll();
      all.onerror = () => fail(all.error);
      all.onsuccess = () => done(Object.fromEntries(all.result.map((r) => [r.name, r.value])));
    } catch (e) {
      fail(e);
    } finally {
      open.result.close();
    }
  };
})`;
const press = async (app, key, code) => {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key, code: key, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code });
  await sleep(150);
};
/** The page put away and shown again, as the app switched from and back to. */
const awayAndBack = `(() => {
  for (const v of ['hidden', 'visible']) {
    Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => v });
    document.dispatchEvent(new Event('visibilitychange'));
  }
  delete document.visibilityState;
  return true;
})()`;

test("drafts thrown away stay away: a page started on an older copy of the store, and a composer still holding the words", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    // On Sonnet 5.5, which the demo serves: "Hello from before" gets its turn, so it is a past message for Up to show. On
    // Opus 5.5 it would wait in the queue for good.
    const id = madeId(cmd(app.hub, "thread.create", { title: "Draft gone", harness: "claude-code", model: "Sonnet 5.5" }));
    const other = madeId(cmd(app.hub, "thread.create", { title: "Draft elsewhere", harness: "claude-code", model: "Opus 5.5" }));
    assert.ok(id && other);
    const sent = cmd(app.hub, "thread.send", { thread: id, text: "Hello from before" });
    assert.ok(sent.ok !== false, J(sent).slice(0, 400));
    const at = (key) => `localStorage.getItem(${J(`pill:draft:${key}`)})`;
    const show = async (thread, title) => {
      await app.run(openThread(null, thread));
      await app.until(`${titled(title)} && !!document.querySelector('#msg')`, 20_000);
    };

    step("a thread's draft and a new discussion's, thrown away, then back in an older copy: gone again on the next start");
    await show(id, "Draft gone");
    await app.run(type("A reply I gave up on"));
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`document.querySelector('#nt-t')?.textContent === "New discussion" && ${msg} === ''`);
    await app.run(type("A discussion I gave up on"));
    const older = await app.run(`JSON.stringify(Object.entries(localStorage).filter(([k]) => /^pill:(draft|cites|notes|refs|dictated|drafts):/.test(k)))`);
    await app.run(type(""));
    await show(id, "Draft gone");
    await app.run(type(""));
    await app.until(`${journaled}.then((r) => r[${J(`pill:draft:${id}`)}] === null && r[${J(`pill:draft:new:${project}`)}] === null)`);
    // Put back as the page goes, after all it writes itself.
    await app.run(`(() => { addEventListener('pagehide', () => { for (const [k, v] of ${older}) localStorage.setItem(k, v); }); window.__before = true; location.reload(); return true; })()`);
    await app.until(`!window.__before && typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await app.until(`${at(id)} === null && ${at(`new:${project}`)} === null`, 10_000);
    await show(id, "Draft gone");
    await app.until(`${msg} === ''`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: "other" } })`);
    await app.until(`!!document.querySelector('.col section[aria-label=Discussions]')`);
    assert.equal(await app.run(`!!document.querySelector('.col li.ndr')`), false, "no row for the discussion's");

    step("emptied in another tab: the composer here empties too, and never keeps the words again");
    await show(id, "Draft gone");
    await app.run(type("Held in two tabs"));
    const tab = await sameDevice(app);
    try {
      await tab.run(openThread(null, id));
      await tab.until(`${titled("Draft gone")} && ${msg} === "Held in two tabs"`, 20_000);
      await tab.run(type(""));
      await app.until(`${msg} === ''`);
      await app.run(awayAndBack);
      await show(other, "Draft elsewhere");
      assert.equal(await app.run(at(id)), null);

      step("while a past message shows here (Up), the draft under it goes, and Escape gives back none");
      await show(id, "Draft gone");
      await app.until(`[...document.querySelectorAll('.th .me')].some((m) => m.textContent.includes("Hello from before"))`, 60_000);
      await app.run(type("Stashed under a past message"));
      await app.run(`(() => { const t = document.querySelector('#msg'); const r = document.createRange(); r.selectNodeContents(t); r.collapse(true); const s = getSelection(); s.removeAllRanges(); s.addRange(r); return true; })()`);
      await sleep(150);
      await press(app, "ArrowUp", 38);
      await app.until(`${msg} === "Hello from before"`);
      await tab.until(`${msg} === "Stashed under a past message"`);
      await tab.run(type(""));
      await app.until(`${at(id)} === null`);
      await sleep(200);
      assert.equal(await app.run(msg), "Hello from before", "what is shown stays");
      await press(app, "Escape", 27);
      await app.until(`${msg} === ''`);
      await app.run(awayAndBack);
      assert.equal(await app.run(at(id)), null);
    } finally {
      await tab.close();
    }

    step("blank words typed over a draft are the member's: nothing kept, nothing taken from the field");
    await app.run(type("Some words"));
    await app.run(type("  "));
    await app.run(awayAndBack);
    await sleep(300);
    assert.equal(await app.run(at(id)), null);
    assert.equal(await app.run(msg), "  ");
    await app.run(type(""));

    step("words put in the field twice over: the next change by hand is still kept");
    await app.run(`(() => { const a = document.querySelector('#msg').__api; a.load("Put in"); a.load("Put in"); a.load(""); a.load(""); return true; })()`);
    await sleep(50);
    await app.run(type("Put in"));
    assert.equal(await app.run(at(id)), "Put in");
    await app.run(type(""));
    assert.equal(await app.run(at(id)), null, "emptied by hand, it goes");
  } finally {
    await app.close();
  }
});

test("the page left and shown again with its store behind it: the composer keeps the words typed, and none of those thrown away", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const made = (title) => madeId(cmd(app.hub, "thread.create", { title, harness: "claude-code", model: "Opus 5.5" }));
    const [typed, gone, full, fresh] = ["Typed on", "Thrown away", "Store full", "Store full, new"].map(made);
    assert.ok(typed && gone && full && fresh);
    const name = (id) => `pill:draft:${id}`;
    const at = (id) => `localStorage.getItem(${J(name(id))})`;
    const show = async (id, title) => {
      await app.run(openThread(null, id));
      await app.until(`${titled(title)} && !!document.querySelector('#msg')`, 20_000);
    };
    const reload = async () => {
      await app.run(`window.__before = true; location.reload(); true`);
      await app.until(`!window.__before && typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    };
    /** The drafts and their number as the store has them now; and the same put back, as an older copy read in under the page. */
    const copy = () => app.run(`JSON.stringify(Object.entries(localStorage).filter(([k]) => /^pill:(draft|cites|notes|refs|dictated|drafts):/.test(k)))`);
    const older = (kept) => `(() => { for (const k of Object.keys(localStorage)) if (/^pill:(draft|cites|notes|refs|dictated|drafts):/.test(k)) localStorage.removeItem(k); for (const [k, v] of ${kept}) localStorage.setItem(k, v); return true; })()`;
    /** Every word the field shows from now on (`window.__fields`), so none shows for a moment either. */
    const watch = `(() => { const t = document.querySelector('#msg'); window.__fields = []; new MutationObserver(() => window.__fields.push(t.value)).observe(t, { childList: true, characterData: true, subtree: true }); return true; })()`;
    const awayBack = async (want, what) => {
      await app.run(watch);
      await app.run(awayAndBack);
      await sleep(600);
      assert.equal(await app.run(msg), want, what);
      assert.deepEqual(await app.run(`window.__fields.filter((v) => v !== ${J(want)})`), [], `${what}: nothing else shown meanwhile`);
    };

    step("words typed on, the store back at shorter ones: the field keeps them, the store has them again, a reload too");
    await show(typed, "Typed on");
    await app.run(type("first"));
    let kept = await copy();
    await app.run(type("first and second, typed on"));
    await app.until(`${journaled}.then((r) => r[${J(name(typed))}] === "first and second, typed on")`);
    await app.run(older(kept));
    await awayBack("first and second, typed on", "typed on");
    await app.until(`${at(typed)} === "first and second, typed on"`);
    await reload();
    await show(typed, "Typed on");
    await app.until(`${msg} === "first and second, typed on"`);

    step("a draft thrown away, the store back with it: the field stays empty, the store is rid of it, a reload too");
    await show(gone, "Thrown away");
    await app.run(type("deleted words"));
    kept = await copy();
    await app.run(type(""));
    await app.until(`${journaled}.then((r) => r[${J(name(gone))}] === null)`);
    await app.run(older(kept));
    assert.equal(await app.run(at(gone)), "deleted words", "back in the older copy");
    await awayBack("", "thrown away");
    await app.until(`${at(gone)} === null`);
    await reload();
    await show(gone, "Thrown away");
    await app.until(`${at(gone)} === null`);
    assert.equal(await app.run(msg), "");

    step("the store full: a draft typed on, and a new one, stay whole in the field, and come back after a reload");
    await show(full, "Store full");
    await app.run(type("short"));
    await app.run(`(() => {
      let n = 0;
      for (let size = 1 << 20; size >= 1; size = Math.floor(size / 2))
        for (;;) {
          try {
            localStorage.setItem('zz-fill-' + n, 'x'.repeat(size));
            n++;
          } catch {
            break;
          }
        }
      return n;
    })()`);
    const long = "short, then a whole paragraph the store has no room for";
    await app.run(type(long));
    assert.equal(await app.run(at(full)), "short", "the store is full");
    await awayBack(long, "typed on, store full");
    await show(fresh, "Store full, new");
    await app.run(type("a new draft with no room at all"));
    assert.equal(await app.run(at(fresh)), null, "the store is full");
    await awayBack("a new draft with no room at all", "new, store full");
    await show(full, "Store full");
    await app.until(`${msg} === ${J(long)}`);
    await app.until(`${journaled}.then((r) => r[${J(name(full))}] === ${J(long)} && r[${J(name(fresh))}] === "a new draft with no room at all")`);
    await reload();
    await show(full, "Store full");
    await app.until(`${msg} === ${J(long)}`);
    await show(fresh, "Store full, new");
    await app.until(`${msg} === "a new draft with no room at all"`);
    await app.run(`(() => { for (const k of Object.keys(localStorage)) if (k.startsWith('zz-fill-')) localStorage.removeItem(k); return true; })()`);
    await app.run(awayAndBack);
    await app.until(`${at(full)} === ${J(long)} && ${at(fresh)} === "a new draft with no room at all"`);
  } finally {
    await app.close();
  }
});

test("a new draft's row shows only where its composer is not on screen: Home, a project's page and the setup guide, wide and on a phone", async (t) => {
  for (const phone of [false, true]) {
    const app = await openApp({ ...(phone ? { width: 390, height: 844 } : {}), signal: t.signal });
    try {
      const project = app.world.projects[0];
      for (const where of [null, project]) {
        const go = async (screen) => {
          await app.run(`__pill.go({ project: ${J(where)}, screen: ${J(screen)} })`);
          await sleep(400);
          return app.run(`({ row: !!document.querySelector('.col li.ndr'), composer: !!document.querySelector('.cmp:not([data-parked] *) #msg'), column: !!document.querySelector('.col') })`);
        };
        await go({ kind: "new" });
        await app.until(`!!document.querySelector('#msg')`);
        await app.run(type("Begun and left"));
        let rows = 0;
        for (const screen of [{ kind: "new" }, { kind: "none" }, { kind: "overview" }, { kind: "onboarding", step: "welcome" }, { kind: "wiki" }]) {
          const seen = await go(screen);
          const said = `${phone ? "phone" : "wide"}, ${where ? "project" : "Home"}, ${screen.kind}: ${J(seen)}`;
          if (seen.column) assert.equal(seen.row, !seen.composer, said);
          if (!phone) assert.equal(seen.composer, screen.kind !== "wiki", said);
          rows += seen.row ? 1 : 0;
        }
        assert.ok(rows > 0, `${phone ? "phone" : "wide"}, ${where ? "project" : "Home"}: its row is drawn somewhere`);
      }
    } finally {
      await app.close();
    }
  }
});

function str(v) {
  return typeof v === "string" ? v : "";
}
