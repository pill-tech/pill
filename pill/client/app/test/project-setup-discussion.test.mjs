// A new project's Project setup discussion (waves/active #44907), in a real Chrome on a real hub: every
// `project.create` opens one with the project's Hive, listed under the member's Discussions whoever made the project.
//
//   1. The member's Create (New project, no "What this project covers") lands in it at once: titled Project setup,
//      opened by the hub's "Project setup started" row, under Discussions, never "Reply or pin to add it to Discussions".
//   2. An agent's project (a Home thread's `project.create` with `metadata`) opens one too: from the agent, never passed
//      off as the member's, yet under Discussions (never Agent discussions), with no "Reply or pin" line, and opened on
//      what the agent handed over.
//   3. Project Settings still shows and saves the project's Description.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { TEAM } from "./np-team.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const hubCli = (hub, args) =>
  new Promise((done) => {
    execFile(HUB, [...args, "--data", hub], { maxBuffer: 64 << 20 }, (err, stdout, stderr) => {
      try {
        done(JSON.parse(String(stdout)));
      } catch {
        done({ ok: false, error: String(stderr || err?.message || "").slice(0, 400) });
      }
    });
  });
const hubRows = async (hub, kind) => {
  const out = await hubCli(hub, ["get", "rows", J({ kind })]);
  return Array.isArray(out?.result) ? out.result.map((r) => r.row) : [];
};
const settle = async (check, ms = 15_000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (await check()) return true;
    await sleep(150);
  }
  return false;
};

const SHEET = `document.querySelector('.u-sheet.np-sh')`;
const NAME = `${SHEET}?.querySelector('.np-name')`;
const typeIn = (input, value) => `(() => { const i = ${input}; i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(value)}); i.dispatchEvent(new Event('input', { bubbles: true })); })()`;
// What the thread on screen shows of its setup discussion `id`: its title, its system rows (each folded or open, and
// whether its words are drawn), and where the sidebar lists it.
const setupFacts = (id) => `(() => {
  const t = document.querySelector('.th h1')?.textContent.trim() ?? null;
  const sys = [...document.querySelectorAll('.th .msgs .sys')].map((e) => ({ said: e.textContent.trim().slice(0, 60), open: e.hasAttribute('data-open'), body: !!e.querySelector('.sys-body') }));
  const sections = [...document.querySelectorAll('section[aria-label]')].map((s) => s.getAttribute('aria-label'));
  const row = document.querySelector('li.trw[data-thread-id=${J(id)}]');
  const rowIn = row?.closest('section[aria-label]')?.getAttribute('aria-label') ?? null;
  // The project's Discussions, or Working while its turn runs: never Agent discussions.
  return { t, sys, listed: rowIn === 'Discussions' || rowIn === 'Working', rowIn, sections, unlisted: document.querySelector('.th-unl')?.textContent.trim() ?? null, hash: location.hash };
})()`;
// A system row's words start with what a screen reader is told it is ("System message: "), then its summary.
const opening = (f) => f.sys.find((x) => x.said.includes("Project setup started"));
const landedOk = (f) => f.t === "Project setup" && !!opening(f) && f.listed;
/**
 * Waits until the setup discussion `id` is on screen as it should be; else fails with what was there. The thread is a
 * virtual list held at its end while its turn writes (follow.ts), let go of by a reader's own input alone: a turn the
 * demo's node runs at once can carry the opening out of the rows drawn, and a scroll set by script is put back. So it
 * scrolls up as a reader does, with the wheel over the thread, until the opening is drawn.
 */
const landed = async (app, id, ms = 30_000, sidebar = true) => {
  const end = Date.now() + ms;
  let f;
  while (Date.now() < end) {
    f = await app.run(setupFacts(id));
    if (f && landedOk({ ...f, listed: f.listed || !sidebar })) return f;
    const at = await app.run(`(() => { const r = document.querySelector('.th .msgs')?.getBoundingClientRect(); return r && r.height > 0 ? { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) } : null; })()`);
    if (at) await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: -4000 });
    await new Promise((r) => setTimeout(r, 250));
  }
  throw new Error(`not landed in Project setup: ${JSON.stringify(f)}`);
};

let app;

// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  app = await openApp({ width: 1440, height: 900, signal: stop.signal });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp && !document.querySelector('.scr.app.isync')`, 60_000);
});

after(async () => {
  await app?.close();
  stop.abort();
});

test("1: the member's Create lands in its Project setup discussion, under Discussions, with no Reply or pin", async () => {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.until(`!!document.querySelector('.rail button.npr')`, 15_000);
  await app.run(`document.querySelector('.rail button.npr').click()`);
  await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role').length === 2`, 15_000);
  const sheet = await app.run(`(() => ({ covers: ${SHEET}.textContent.includes('What this project covers'), desc: !!${SHEET}.querySelector('.np-desc'), agent: [...${SHEET}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Set up with an agent') }))()`);
  assert.deepEqual(sheet, { covers: false, desc: false, agent: true }, "no What this project covers; Set up with an agent kept");
  await app.run(typeIn(NAME, "Harbor setup"));
  await app.until(`${SHEET}.querySelector('.np-create').disabled === false`);
  await app.run(`${SHEET}.querySelector('.np-create').click()`);
  const hash = await app.until(`!${SHEET} && /^#\\/p\\/prj_[^/]+\\/t\\/thr_[^/]+$/.test(location.hash) ? location.hash : null`, 15_000);
  const [, project, setup] = hash.match(/^#\/p\/([^/]+)\/t\/([^/]+)$/);
  const f = await landed(app, setup);
  assert.equal(f.unlisted, null, "never Reply or pin to add it to Discussions");
  assert.deepEqual({ open: opening(f).open, body: opening(f).body }, { open: false, body: false }, `the hub's opening is folded: ${JSON.stringify(f)}`);
  const row = (await hubRows(app.hub, "project")).find((p) => p.id === project);
  assert.equal(row?.setup_thread, setup, "the project names it");
  const thread = (await hubRows(app.hub, "thread")).find((t) => t.id === setup);
  assert.equal(thread?.project_setup, true);
  assert.equal(thread?.origin?.kind, "member");
});

test("2: a project an agent asked for opens, on the member's yes, its Project setup discussion on what the agent handed over", async () => {
  const home = (await hubRows(app.hub, "thread")).find((t) => !t.project && t.origin?.kind === "member" && !t.assistant && t.state !== "archived" && !t.parent);
  assert.ok(home, "a Home thread of the demo's");
  const metadata = { covers: "The harbor's printed guides", goals: ["Spring edition out by April"], folders: ["~/harbor/guides"] };
  const made = await hubCli(app.hub, ["cmd", "project.create", J({ name: "Harbor print", metadata }), "--as-thread-id", home.id]);
  assert.notEqual(made?.ok, false, J(made));
  // Asked of the member, never made by the agent itself: his yes makes it.
  const ask = made?.result?.output?.ask ?? made?.output?.ask;
  assert.ok(ask?.id, `asked: ${J(made).slice(0, 600)}`);
  assert.ok(!(await hubRows(app.hub, "project")).some((p) => p.name === "Harbor print"), "nothing made before the yes");
  const yes = await hubCli(app.hub, ["cmd", "ask.answer", J({ ask: ask.id, part: ask.parts[0].id, value: { kind: "yes" }, through: "the app" })]);
  assert.notEqual(yes?.ok, false, J(yes));
  let project;
  assert.ok(await settle(async () => !!(project = (await hubRows(app.hub, "project")).find((p) => p.name === "Harbor print"))), "made");
  const setup = project.setup_thread;
  assert.match(setup ?? "", /^thr_/, J(project));
  const thread = (await hubRows(app.hub, "thread")).find((t) => t.id === setup);
  assert.equal(thread?.origin?.kind, "member", "the member's own: his yes made it");
  assert.equal(thread?.project_setup, true);
  const queuedText = [...(thread?.queued ?? [])].map((m) => m.text).join("\n");
  if (queuedText) {
    assert.match(queuedText, /^Project setup started for Harbor print\./);
    assert.ok(queuedText.includes("Spring edition out by April"), queuedText);
  }
  // The member is handed there: it is theirs from the start.
  await app.run(`__pill.go({ project: ${J(project.id)}, screen: { kind: "thread", id: ${J(setup)} } })`);
  const f = await landed(app, setup);
  assert.equal(f.unlisted, null, "never Reply or pin to add it to Discussions");
  assert.deepEqual({ open: opening(f).open, body: opening(f).body }, { open: false, body: false }, `the hub's opening is folded: ${JSON.stringify(f)}`);
  // Never under Agent discussions.
  await app.run(`__pill.go({ project: ${J(project.id)}, screen: { kind: "agent-discussions" } })`);
  await sleep(1200);
  const agents = await app.run(`[...document.querySelectorAll('[data-thread-id]')].filter((e) => !e.closest('section[aria-label="Discussions"]')).map((e) => e.getAttribute('data-thread-id'))`);
  assert.ok(!agents.includes(setup), `not an agent discussion: ${J(agents)}`);
});

test("3: Project Settings still shows and saves the project's Description", async () => {
  const project = (await hubRows(app.hub, "project")).find((p) => p.name === "Harbor setup");
  assert.ok(project, "the member's project");
  const ROW = `[...document.querySelectorAll('.pjp .pjr')].find((r) => r.querySelector('.pjr-n')?.textContent.trim() === 'Description')`;
  const DSHEET = `[...document.querySelectorAll('.u-sheet')].find((s) => s.querySelector('.u-sheet-h > :first-child')?.textContent.trim() === 'Description')`;
  const FIELD = `${DSHEET}?.querySelector('textarea.u-input')`;
  await app.run(`location.hash = ${J(`#/settings/projects/${project.id}`)}`);
  await app.until(`!!document.querySelector('.pjp #pj-p') && !!${ROW}`, 20_000);
  await app.run(`${ROW}.click()`);
  await app.until(`!!${FIELD}`, 10_000);
  await app.run(`(() => { const i = ${FIELD}; i.focus(); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(i, "Writes and ships the harbor guides"); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await app.run(`[...${DSHEET}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Save').click()`);
  await app.until(`!${DSHEET}`, 10_000);
  assert.ok(await settle(async () => (await hubRows(app.hub, "project")).find((p) => p.id === project.id)?.description === "Writes and ships the harbor guides"), "kept");
  await app.until(`${ROW}?.querySelector('.pjr-s')?.textContent.trim() === 'Writes and ships the harbor guides'`, 10_000);
});
