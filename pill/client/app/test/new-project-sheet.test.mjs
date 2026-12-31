// New project as a sheet (design del_01M9X1WXA8R5A38RW1MJ892EDX, wiki ux/new-project; waves/active #15670), in a real
// Chrome on a real hub, through the latency proxy (`latency-proxy.mjs`), which holds a command on its way to the hub or
// refuses it itself.
//
//   1. Create is off with no name (and with only spaces); the icon chosen in the picker and Enter in the name reach
//      `project.create` with its Project setup discussion's id (`setup_thread`), and Create lands in that discussion:
//      listed under Discussions, opened by the hub's "Project setup started" row, never "Reply or pin".
//   2. Each role's model and limit reach the hub after the sheet has closed and the member has moved on
//      (itm_01M9VSCT0PYTG3KTRR6NGMK1Y0), and while `project.create` is held, until the test releases it, "Creating"
//      holds, nothing typed or stepped snaps back, and the landing waits for the hub's yes.
//   3. A refusal keeps the sheet and what was typed; Create is live and has the focus; pressing it again makes it. One
//      in a developer's words still shows, as "Not created." alone.
//   4. The kept address `#/settings/projects/add` opens the sheet over Settings and leaves no entry that reopens it.
//   5. The stepper: No limit is its floor, + from it gives 1, a number typed over 999 is 999 and + is off there.
//   6. Set up with an agent: Home's unsent brief, carrying the typed name; nothing made.
//   7. The old page and popup are gone from the bundle.
//   8. Closed while it creates and opened again, the sheet is a new one, before and after the left draft's refusal.
//   9. Escape closes the top layer alone: the icon picker (a popover on the desktop, a sheet on the phone), then the
//      sheet. On a window too short for them, the picker stays open as the view scrolls.
//  10. What the project covers is never asked here (its Hive asks it in Project setup): no field, nothing sent.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { createLatencyProxy } from "./latency-proxy.mjs";
import { SCROLLERS_EXPR } from "./layout-lint.mjs";
import { TEAM } from "./np-team.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);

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
/** Polls `check` (async) until it holds, or `ms` passes. */
const settle = async (check, ms = 15_000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (await check()) return true;
    await sleep(150);
  }
  return false;
};

// ------------------------------------------------------------------ the page

const SHEET = `document.querySelector('.u-sheet.np-sh')`;
const CREATE = `${SHEET}?.querySelector('.np-create')`;
const NAME = `${SHEET}?.querySelector('.np-name')`;
const STEP = (who) => `${SHEET}?.querySelector('input[aria-label="${who}: threads at once"]')`;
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
let proxy;

// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  app = await openApp({ width: 1440, height: 900, signal: stop.signal });
  proxy = await createLatencyProxy(app.port);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${proxy.port}/` });
  await app.until(`location.port === ${J(String(proxy.port))} && typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp && !document.querySelector('.scr.app.isync')`, 60_000);
  assert.ok(proxy.lines() >= 1, "the page's feed runs through the proxy");
});

after(async () => {
  await proxy?.close().catch(() => {});
  await app?.close();
  stop.abort();
});

/** Home, then the rail's +: the sheet up with the name focused, then its team opened to its two roles. */
async function openSheet() {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.until(`!${SHEET} && !!document.querySelector('.rail button.npr')`, 15_000);
  await app.run(`document.querySelector('.rail button.npr').click()`);
  await app.until(`!!${SHEET} && document.activeElement === ${NAME}`, 15_000).catch(async () => assert.fail(`the name has the focus on the desktop: ${J(await app.run(`document.activeElement?.className`))}`));
  await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role').length === 2 && !!${STEP("Workhorse")}`, 15_000);
}
const closeSheet = async () => {
  await app.run(`${SHEET}?.querySelector('.u-sheet-x')?.click()`);
  await app.until(`!${SHEET}`, 15_000);
};
/** The first command of that name sent since `from` (an index into the proxy's list). */
async function sentSince(name, from, ms = 15_000) {
  const end = Date.now() + ms;
  for (;;) {
    const c = proxy.commands.slice(from).find((x) => x.name === name);
    if (c) return c;
    if (Date.now() > end) throw new Error(`no ${name} was sent: ${J(proxy.commands.slice(from).map((x) => x.name))}`);
    await sleep(20);
  }
}
/** A project id as the client makes one (`prj_` and a ULID's 26 letters, the first at most 7: 128 bits, as the hub reads it). */
const projectId = () =>
  "prj_" + "01234567"[Math.floor(Math.random() * 8)] + Array.from({ length: 25 }, () => "0123456789ABCDEFGHJKMNPQRSTVWXYZ"[Math.floor(Math.random() * 32)]).join("");
/** A key as a person presses it (its default action included, as a synthetic event's is not). */
const press = async (key, code = key, keyCode = 13) => {
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key, code, windowsVirtualKeyCode: keyCode, ...(key === "Enter" ? { text: "\r" } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: keyCode });
};
const roleOf = async (project, kind) => (await hubRows(app.hub, "role")).find((r) => r.scope?.project === project && r.project_role === kind) ?? null;

test("1: Create is off with no name; the icon and Enter in the name reach project.create; it lands in its Project setup discussion", async () => {
  // A rail long enough to scroll, so bringing the new project into view is something to do.
  for (let i = 0; i < 16; i++) await hubCli(app.hub, ["cmd", "project.create", J({ id: projectId(), name: `Filler ${i + 1}` })]);
  await app.until(`(() => { const r = document.querySelector('.rail'); return !!r && r.querySelectorAll('button[data-project]').length >= 16 && r.scrollHeight > r.clientHeight + 40; })()`, 20_000);
  await app.run(`document.querySelector('.rail').scrollTo({ top: 0 })`);
  await openSheet();
  assert.equal(await app.run(`${CREATE}.disabled`), true, "off with no name");
  await app.run(typeIn(NAME, "   "));
  await sleep(100);
  assert.equal(await app.run(`${CREATE}.disabled`), true, "off with only spaces");
  await app.run(typeIn(NAME, "Spring catalogue"));
  await app.until(`${CREATE}.disabled === false`);
  assert.equal(await app.run(`!!${SHEET}.querySelector('.np-tile .pic.cap') && !${SHEET}.querySelector('.np-tile .np-ltr')`), true, "the tile shows its capsule while no icon is chosen");

  step("the icon picker: the first letter, the capsules, the record's glyphs, Upload a picture");
  await app.run(`${SHEET}.querySelector('.np-tile').click()`);
  const grid = await app.until(`(() => { const c = [...document.querySelectorAll('.np-ik .ikc')]; return c.length ? { n: c.length, first: c[0].getAttribute('aria-label'), last: c.at(-1).getAttribute('aria-label'), focus: document.activeElement?.getAttribute('aria-label'), expanded: ${SHEET}.querySelector('.np-tile').getAttribute('aria-expanded') } : null; })()`, 15_000);
  assert.equal(grid.first, "First letter");
  assert.equal(grid.last, "Upload a picture");
  assert.match(grid.focus ?? "", / capsule$/, "the chosen cell, its capsule's, has the focus as it opens");
  assert.equal(grid.expanded, "true");
  await app.run(`[...document.querySelectorAll('.np-ik .ikc')].find((b) => b.getAttribute('aria-label') === 'Leaf').click()`);
  await app.until(`!document.querySelector('.np-ik .ikc') && !!${SHEET}.querySelector('.np-tile use[href="#i-leaf"], .np-tile svg')`, 15_000);

  step("Enter in the name creates");
  const from = proxy.commands.length;
  await app.run(`${NAME}.focus(); ${NAME}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`);
  const cmd = await sentSince("project.create", from);
  assert.equal(cmd.args.name, "Spring catalogue");
  assert.deepEqual(cmd.args.icon, { kind: "glyph", glyph: "leaf" }, J(cmd.args));
  assert.match(cmd.args.id, /^prj_/);
  assert.match(cmd.args.setup_thread ?? "", /^thr_[0-9A-HJKMNP-TV-Z]{26}$/, J(cmd.args));
  assert.equal("description" in cmd.args, false, "what it covers is its Hive's to ask");
  await app.until(`!${SHEET} && location.hash === ${J(`#/p/${cmd.args.id}/t/${cmd.args.setup_thread}`)}`, 15_000);
  const f = await landed(app, cmd.args.setup_thread);
  assert.equal(f.unlisted, null, "never Reply or pin: it is the member's from the start");
  assert.deepEqual({ open: opening(f).open, body: opening(f).body }, { open: false, body: false }, `the hub's opening is folded: ${JSON.stringify(f)}`);
  const setup = await settle(async () => (await hubRows(app.hub, "thread")).some((t) => t.id === cmd.args.setup_thread && t.project_setup === true && t.origin?.kind === "member"));
  assert.ok(setup, "the hub made it, the member's own");
  assert.ok(await settle(async () => (await hubRows(app.hub, "project")).some((p) => p.id === cmd.args.id && p.icon?.glyph === "leaf")), "made with its icon");
  assert.ok(await settle(() => app.run(`(() => { const b = document.querySelector('.rail button[data-project=${J(cmd.args.id)}]'); if (!b) return false; const r = b.getBoundingClientRect(), n = document.querySelector('.rail').getBoundingClientRect(); return r.top >= n.top - 1 && r.bottom <= n.bottom + 1; })()`)), "the new project's rail button is in view");
});

test("2: each role's model and limit reach the hub after the sheet has closed; Creating holds through a 2s wait with nothing snapping back", async () => {
  await openSheet();
  await app.run(typeIn(NAME, "Harbor launch two"));
  // Hive from no limit to 1; Workhorse from 3 to 5.
  await app.run(`${SHEET}.querySelector('[aria-label="More Hive threads at once"]').click()`);
  await app.until(`${STEP("Hive")}.value === '1'`);
  await app.run(`${SHEET}.querySelector('[aria-label="More Workhorse threads at once"]').click()`);
  await app.until(`${STEP("Workhorse")}.value === '4'`);
  await app.run(`${SHEET}.querySelector('[aria-label="More Workhorse threads at once"]').click()`);
  await app.until(`${STEP("Workhorse")}.value === '5'`);
  const chip = await app.run(`${SHEET}.querySelector('.np-role[data-role=hive] .u-mp-chip')?.getAttribute('aria-label')`);
  assert.match(chip ?? "", /^Model, Hive: /, "the model's chip named by its role");

  const from = proxy.commands.length;
  // Held until the hub has been read without it, however long this machine takes to sample the page and read the hub.
  proxy.hold("project.create", {});
  // What the hub makes reaches the page late: its answer comes, its rows (the project's two roles among them) wait.
  proxy.holdRows();
  try {
  await app.run(`${CREATE}.click()`);
  const cmd = await sentSince("project.create", from);
  const id = cmd.args.id;
  // While it is on its way: sampled every 50ms for 2s.
  const samples = [];
  const end = cmd.heldAt + 2000;
  while (Date.now() < end || samples.length < 5) {
    samples.push(await app.run(`(() => ({ open: !!${SHEET}, say: ${CREATE}?.textContent.trim(), busy: ${CREATE}?.getAttribute('aria-busy'), focus: document.activeElement === ${CREATE}, name: ${NAME}?.value, off: ${NAME}?.disabled, hive: ${STEP("Hive")}?.value, wh: ${STEP("Workhorse")}?.value, hash: location.hash }))()`));
    await sleep(50);
  }
  for (const s of samples) {
    assert.deepEqual({ ...s, hash: s.hash.includes(id) }, { open: true, say: "Creating", busy: "true", focus: true, name: "Harbor launch two", off: true, hive: "1", wh: "5", hash: false }, J(samples));
  }
  const had = await hubRows(app.hub, "project");
  assert.ok(had.length > 0, "the hub was read");
  assert.ok(!had.some((p) => p.id === id), "the hub has not had it yet");
  assert.equal(proxy.release("project.create"), 1, "it was held until now");
  // Taken: the sheet closes and lands in its Project setup discussion before the project's roles (and that discussion's
  // row) reach this device (itm_01M9VSCT0PYTG3KTRR6NGMK1Y0).
  await app.until(`!${SHEET} && location.hash === ${J(`#/p/${id}/t/${cmd.args.setup_thread}`)}`, 15_000);
  const closedAt = Date.now();
  assert.ok((await app.run(`__pillNewProject.pending()`)).includes(id), "the limits wait, with the sheet gone");
  // The member moves on at once: the wait lives with the shell, not with the sheet.
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page" } })`);
  await sleep(900);
  assert.ok(proxy.heldRows() > 0, "the project's rows are still held");
  assert.equal(proxy.commands.filter((c) => c.name === "role.update" && c.at >= cmd.at).length, 0, "nothing sent for roles not here yet");
  assert.ok((await app.run(`__pillNewProject.pending()`)).includes(id), "still waiting for them");
  step(`releasing ${proxy.releaseRows()} held rows frames`);
  assert.ok(await settle(async () => (await roleOf(id, "hive"))?.at_once === 1 && (await roleOf(id, "workhorse"))?.at_once === 5), `limits: ${J([await roleOf(id, "hive"), await roleOf(id, "workhorse")].map((r) => r?.at_once))}`);
  const updates = proxy.commands.filter((c) => c.name === "role.update" && c.at >= cmd.at);
  assert.ok(updates.length >= 2 && updates.every((c) => c.at > closedAt), `each limit sent after the sheet closed: ${J(updates.map((c) => [c.args, c.at - closedAt]))}`);
  assert.ok(!(await app.run(`__pillNewProject.pending()`)).includes(id), "nothing left waiting");
  const ws = (await hubRows(app.hub, "workspace"))[0] ?? {};
  const dm = ws.default_model;
  if (dm?.model) {
    assert.equal(cmd.args.hive?.model, dm.model, "Hive starts on the workspace's default model");
    assert.equal((await roleOf(id, "hive"))?.model, dm.model);
  }
  } finally {
    proxy.release("project.create");
    proxy.releaseRows();
  }
});

test("3: a refusal keeps the sheet and what was typed; Create has the focus and tries again", async () => {
  await openSheet();
  await app.run(typeIn(NAME, "Refused once"));
  await app.run(`${SHEET}.querySelector('[aria-label="More Workhorse threads at once"]').click()`);
  await app.until(`${STEP("Workhorse")}.value === '4'`);
  proxy.hold("project.create", { delayMs: 600, refuse: { reason: "The hub is busy" } });
  await app.run(`${CREATE}.click()`);
  const after = await app.until(`(() => { const w = ${SHEET}?.querySelector('.np-why[role=alert]'); return w ? { why: w.textContent.trim(), name: ${NAME}.value, off: ${NAME}.disabled, wh: ${STEP("Workhorse")}.value, say: ${CREATE}.textContent.trim(), busy: ${CREATE}.getAttribute('aria-busy'), disabled: ${CREATE}.disabled } : null; })()`, 15_000);
  assert.equal(after.why, "Not created. The hub is busy.", "Not created., then the hub's reason");
  assert.deepEqual({ ...after, why: "" }, { why: "", name: "Refused once", off: false, wh: "4", say: "Create", busy: null, disabled: false });
  await app.until(`document.activeElement === ${CREATE}`, 5_000);
  assert.ok(!(await hubRows(app.hub, "project")).some((p) => p.name === "Refused once"), "nothing made");
  await app.run(`${CREATE}.click()`);
  await app.until(`!${SHEET} && /\\/t\\/thr_/.test(location.hash)`, 15_000);
  assert.ok(await settle(async () => (await hubRows(app.hub, "project")).some((p) => p.name === "Refused once")), "made the second time");
});

test("3b: a refusal in a developer's words still says Not created, and keeps the sheet", async () => {
  await openSheet();
  await app.run(typeIn(NAME, "Refused in code words"));
  proxy.hold("project.create", { delayMs: 300, refuse: { reason: "`project.create` is not built yet" } });
  await app.run(`${CREATE}.click()`);
  const why = await app.until(`${SHEET}?.querySelector('.np-why[role=alert]')?.textContent.trim() || null`, 15_000);
  assert.equal(why, "Not created.", "said, and in plain words: no command's name");
  assert.equal(await app.run(`${NAME}.value`), "Refused in code words", "what was typed is kept");
  await closeSheet();
});

test("4: the kept address opens the sheet over Settings and leaves no entry that reopens it", async () => {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.until(`location.hash === '#/' || location.hash === '' || location.hash === '#'`, 15_000).catch(() => {});
  const before = await app.run(`location.hash`);
  await app.run(`location.hash = '#/settings/projects/add'`);
  await app.until(`${TEAM} && !!${SHEET}?.querySelector('.np-role') && location.hash === '#/settings'`, 15_000);
  await sleep(400);
  assert.equal(await app.run(`!!${SHEET}`), true, "the sheet stays up once the address has moved");
  await closeSheet();
  await app.run(`history.back()`);
  await sleep(900);
  const back = await app.run(`({ hash: location.hash, sheet: !!${SHEET} })`);
  assert.notEqual(back.hash, "#/settings/projects/add", J(back));
  assert.equal(back.sheet, false, "Back never reopens it");
  assert.equal(back.hash, before, "Back goes where the member was");
  await app.run(`history.forward()`);
  await sleep(900);
  assert.deepEqual(await app.run(`({ hash: location.hash, sheet: !!${SHEET} })`), { hash: "#/settings", sheet: false }, "nor does Forward");
});

test("5: the stepper: No limit is the floor, + from it gives 1, 999 the ceiling", async () => {
  await openSheet();
  const less = `${SHEET}.querySelector('[aria-label="Fewer Hive threads at once"]')`;
  const more = `${SHEET}.querySelector('[aria-label="More Hive threads at once"]')`;
  const off = (b) => `(${b}.disabled || ${b}.hasAttribute('data-disabled'))`;
  assert.deepEqual(await app.run(`({ v: ${STEP("Hive")}.value, ph: ${STEP("Hive")}.placeholder, less: ${off(less)} })`), { v: "", ph: "No limit", less: true }, "− is off at no limit");
  await app.run(`${more}.click()`);
  await app.until(`${STEP("Hive")}.value === '1' && !${off(less)}`);
  await app.run(`${less}.click()`);
  await app.until(`${STEP("Hive")}.value === '' && ${off(less)}`);
  await app.run(typeIn(STEP("Hive"), "1500"));
  await app.run(`${STEP("Hive")}.blur()`);
  await app.until(`${STEP("Hive")}.value === '999' && ${off(more)}`, 5_000);
  await app.run(typeIn(STEP("Hive"), "0"));
  await app.run(`${STEP("Hive")}.blur()`);
  await app.until(`${STEP("Hive")}.value === ''`, 5_000);
  // Enter in a limit takes the number typed, and never creates: only the name's Enter does.
  await app.run(typeIn(NAME, "Not by a limit's Enter"));
  const from = proxy.commands.length;
  await app.run(typeIn(STEP("Workhorse"), "7"));
  await press("Enter");
  await app.until(`${STEP("Workhorse")}.value === '7'`, 5_000);
  await sleep(600);
  assert.equal(await app.run(`!!${SHEET} && ${CREATE}.getAttribute('aria-busy') === null`), true, "the sheet stays, not creating");
  assert.equal(proxy.commands.slice(from).filter((c) => c.name === "project.create").length, 0, "no project.create");
  await closeSheet();
});

test("6: Set up with an agent: Home's unsent brief carries the typed name; nothing is made", async () => {
  await openSheet();
  const projects = (await hubRows(app.hub, "project")).length;
  await app.run(typeIn(NAME, "Reading group"));
  await app.run(`${SHEET}.querySelector('.np-agent').click()`);
  await app.until(`!${SHEET} && location.hash === '#/new' && document.querySelector('.brc .brk')?.textContent === 'New project'`, 15_000);
  const brief = await app.run(`__pill.briefs.get()`);
  assert.equal(brief.project, null);
  assert.deepEqual(brief.facts, [["Name", "Reading group"]]);
  assert.match(brief.instruction, /^Help me set up a new project from what I describe\. It is called Reading group\. /);
  assert.doesNotMatch(brief.instruction, /Pick a clear name for it/);
  await sleep(600);
  assert.equal((await hubRows(app.hub, "project")).length, projects, "nothing made");
  assert.equal(await app.run(`!!document.querySelector('.th.fresh>.desk')`), false, "no pal on a new thread");
});

test("7: the old page and popup are gone from the bundle", () => {
  const dir = resolve(HERE, "../dist/assets");
  const js = readdirSync(dir).filter((f) => f.endsWith(".js")).map((f) => readFileSync(resolve(dir, f), "utf8")).join("\n");
  for (const gone of ["We suggest you create the project with an agent in", "Checkout redesign", "Enter a whole number from 1 to 999."]) assert.ok(!js.includes(gone), gone);
  for (const here of ["Set up with an agent", "Team & models", "The one you talk to. It plans the work."]) assert.ok(js.includes(here), here);
});

test("8: closed while it creates and opened again, the sheet is a new one: never Creating, never the left draft's refusal", async () => {
  await openSheet();
  await app.run(typeIn(NAME, "Left while creating"));
  const from = proxy.commands.length;
  // Refused only once the sheet has been opened again and read, however long that takes here.
  proxy.hold("project.create", { refuse: { reason: "The hub is busy" } });
  try {
    await app.run(`${CREATE}.click()`);
    const cmd = await sentSince("project.create", from);
    await app.until(`${CREATE}?.getAttribute('aria-busy') === 'true'`, 15_000);
    await closeSheet();
    await app.run(`document.querySelector('.rail button.npr').click()`);
    await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role').length === 2`, 15_000);
    /** The sheet read every 80ms for `ms`, five times at least: each time a new one, with nothing of the left draft's. */
    const isNew = async (when, ms) => {
      const samples = [];
      const end = Date.now() + ms;
      while (Date.now() < end || samples.length < 5) {
        samples.push(await app.run(`(() => ({ open: !!${SHEET}, say: ${CREATE}?.textContent.trim(), busy: ${CREATE}?.getAttribute('aria-busy'), name: ${NAME}?.value, off: ${NAME}?.disabled, step: ${STEP("Hive")}?.disabled, agent: ${SHEET}?.querySelector('.np-agent')?.disabled, alert: !!${SHEET}?.querySelector('[role=alert]') }))()`));
        await sleep(80);
      }
      for (const x of samples) assert.deepEqual(x, { open: true, say: "Create", busy: null, name: "", off: false, step: false, agent: false, alert: false }, `${when}: ${J(samples)}`);
    };
    await isNew("while the left draft is still creating", 600);
    assert.ok((await app.run(`__pill.the().status.waiting`)) > 0, "the left draft's Create has no answer yet");
    assert.equal(proxy.release("project.create"), 1, "it was held until now");
    assert.ok(cmd.refusedAt, "the left draft was refused, with the new sheet up");
    // The page has the refusal once no command of its waits for an answer.
    await app.until(`__pill.the().status.waiting === 0`, 15_000);
    await isNew("after the left draft's refusal", 1000);
    await closeSheet();
  } finally {
    proxy.release("project.create");
  }
});

test("9: Escape closes the top layer alone: the icon picker (a popover on the desktop, a sheet on the phone), then the sheet", async () => {
  // Never held up by a sheet an earlier test left open.
  if (await app.run(`!!${SHEET}`)) await closeSheet();
  const PICKER = `document.querySelector('.np-ik .ikc')`;
  /**
   * How the picker is presented, who places it, and what of it layout-lint's scroll walk would scroll: `walked` from the
   * picker out to its sheet's host, `outside` past that. The New project sheet's own body is outside and may be walked:
   * on a phone it scrolls where the capsules' ring is drawn (WebGL), and has nothing to scroll where it is not.
   */
  const SHOWN = `(() => {
    const ik = document.querySelector('.np-ik');
    if (!ik) return null;
    let host = ik.parentElement;
    while (host && getComputedStyle(host).scrollSnapType.indexOf('y mandatory') !== 0) host = host.parentElement;
    ${"const marked = " + SCROLLERS_EXPR + ";"}
    const own = ${SHEET}?.querySelector('.u-sheet-b');
    const over = [...document.querySelectorAll('[data-lint-scroll]')].filter((e) => e.contains(ik));
    const called = (e) => e === document.scrollingElement ? 'document' : e.className || e.tagName;
    const walked = over.filter((e) => host?.contains(e)).map(called);
    const outside = over.filter((e) => !host?.contains(e) && e !== own && e !== document.scrollingElement).map(called);
    for (const e of document.querySelectorAll('[data-lint-scroll]')) e.removeAttribute('data-lint-scroll');
    return { presentation: ik.getAttribute('data-presentation'), driver: ik.getAttribute('data-driver'), focus: ik.contains(document.activeElement), host: !!host, scrolls: host ? host.scrollHeight - host.clientHeight : 0, walked, outside };
  })()`;
  /** Up: its layer has the focus and, as a sheet, the library has taken its placing (it is in the page before either). */
  const UP = (sheet) => `(() => { const ik = document.querySelector('.np-ik'); return !!ik && ik.contains(document.activeElement)${sheet ? " && ik.hasAttribute('data-driver')" : ""}; })()`;
  const esc = () => press("Escape", "Escape", 27);
  /**
   * layout-lint's scroll walk (`acrossScroll`) without its reads: each scroller it marks taken to its top, down by its
   * steps to its end, then put back. What each is, and how far down it got, also where it left the page on the way.
   */
  const walkScroll = async () => {
    const scrollers = await app.run(SCROLLERS_EXPR);
    const to = (i, top) => app.run(`(() => { const e = document.querySelector('[data-lint-scroll="${i}"]'); if (!e) return null; e.scrollTo({ top: ${top}, behavior: 'instant' }); return { what: e === document.scrollingElement ? 'document' : e.className || e.tagName, top: Math.round(e.scrollTop) }; })()`);
    const walked = [];
    for (const { i, max, step: by, top: was } of scrollers) {
      let got = await to(i, 0);
      let gone = !got;
      for (let at = by, n = 0; !gone && n < 24; at += by, n++) {
        const now = await to(i, Math.min(at, max));
        if (now) got = now;
        else gone = true;
        await sleep(60);
        if (at >= max) break;
      }
      walked.push({ what: "", top: 0, ...got, max, ...(gone ? { gone } : {}) });
      await to(i, 0);
      await sleep(60);
      await to(i, was);
    }
    await app.run(`document.querySelectorAll('[data-lint-scroll]').forEach((e) => e.removeAttribute('data-lint-scroll'))`);
    return walked;
  };
  const openPicker = async (sheet) => {
    await app.run(`${SHEET}.querySelector('.np-tile').click()`);
    await app.until(`document.querySelectorAll('.np-ik .ikc').length > 2`, 15_000);
    // Not up in time is said by what is read next, with all of it.
    await app.until(UP(sheet), 15_000).catch(() => {});
  };
  /** `scrolls`: on a window too short for the view, the classes of what the walk must scroll with the picker up. */
  const pickThenEscape = async (where, sheet, scrolls = []) => {
    await openPicker(sheet);
    const shown = await app.run(SHOWN);
    assert.equal(shown?.focus, true, `${where}: the picker has the focus (${J(shown)})`);
    if (sheet) {
      assert.equal(shown?.presentation, "sheet", `${where}: the picker is a sheet (${J(shown)})`);
      assert.equal(shown.driver, "scroll-snap", `${where}: the library's scroll-snap driver places it (${J(shown)})`);
      assert.equal(shown.host, true, `${where}: the sheet sits in a host snapping mandatory on y (${J(shown)})`);
      assert.ok(shown.scrolls >= 8, `${where}: the host scrolls, so the walk would take it for a view (${J(shown)})`);
      assert.deepEqual(shown.walked, [], `${where}: layout-lint's scroll walk passes over the sheet's host (${J(shown)})`);
      assert.deepEqual(shown.outside, [], `${where}: nothing else under the picker's sheet scrolls but the New project sheet's body (${J(shown)})`);
    } else {
      assert.ok(shown && shown.presentation !== "sheet", `${where}: the picker is a popover, not a sheet (${J(shown)})`);
      assert.notEqual(shown.driver, "scroll-snap", `${where}: no scroll-snap sheet driver (${J(shown)})`);
    }
    if (scrolls.length) {
      const walked = await walkScroll();
      step(`${where}: walked ${J(walked)}`);
      // A close the scroll caused may come a beat after it.
      await sleep(600);
      assert.equal(await app.run(`!!${PICKER} && ${UP(sheet)}`), true, `${where}: the picker stays open, with the focus, through the scroll walk (${J(walked)})`);
      for (const c of scrolls) assert.ok(walked.some((w) => w.what.split(" ").includes(c) && w.top > 0), `${where}: the walk scrolled .${c} (${J(walked)})`);
    }
    await esc();
    await app.until(`!${PICKER}`, 15_000);
    await sleep(300);
    assert.equal(await app.run(`!!${SHEET}`), true, `${where}: Escape in the icon picker closed the sheet too`);
    assert.equal(await app.run(`document.activeElement === ${SHEET}.querySelector('.np-tile') || ${SHEET}.contains(document.activeElement)`), true, `${where}: the focus stays in the sheet`);
    await esc();
    await app.until(`!${SHEET}`, 15_000);
  };

  step("the desktop: the picker is a popover under the tile");
  await openSheet();
  await pickThenEscape("1440", false);

  step("the desktop, on a short window: the sheet's body and the popover both scroll");
  await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 320, deviceScaleFactor: 0, mobile: false });
  try {
    await app.until(`innerHeight === 320`, 15_000);
    await sleep(300);
    await openSheet();
    await pickThenEscape("1440x320", false, ["u-sheet-b", "np-ik"]);
  } finally {
    await app.send("Emulation.clearDeviceMetricsOverride");
    await sleep(300);
  }

  step("the phone: the picker is a sheet over the sheet");
  await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  try {
    await app.until(`document.documentElement.dataset.uAt === "phone"`, 15_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await sleep(300);
    await app.run(`window.__pillNewProject.open()`);
    await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role').length === 2`, 15_000);
    await sleep(500);
    await app.run(typeIn(NAME, "Spring catalogue"));
    await pickThenEscape("390", true);

    step("the phone, on a short window: the sheet's body scrolls under the picker's sheet");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 480, deviceScaleFactor: 0, mobile: true });
    await app.until(`innerHeight === 480`, 15_000);
    await sleep(300);
    await app.run(`window.__pillNewProject.open()`);
    await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role').length === 2`, 15_000);
    await sleep(500);
    await pickThenEscape("390x480", true, ["u-sheet-b"]);
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.send("Emulation.clearDeviceMetricsOverride");
    await sleep(300);
  }
});

test("10: what the project covers is never asked here: no field under the name, no description sent", async () => {
  // Never held up by a sheet an earlier test left open.
  if (await app.run(`!!${SHEET}`)) await closeSheet();
  await openSheet();
  const shown = await app.run(`(() => { const s = ${SHEET}; return { desc: !!s.querySelector('.np-desc, #np-desc-h'), covers: s.textContent.includes('What this project covers'), inputs: [...s.querySelectorAll('.np-id input')].map((i) => i.getAttribute('aria-label')) }; })()`);
  assert.deepEqual(shown, { desc: false, covers: false, inputs: ["Project name"] }, J(shown));
  await app.run(typeIn(NAME, "Harbor quiet"));
  const from = proxy.commands.length;
  await app.run(`${CREATE}.click()`);
  const plain = await sentSince("project.create", from);
  assert.equal("description" in plain.args, false, J(plain.args));
  assert.match(plain.args.setup_thread ?? "", /^thr_/, J(plain.args));
  await app.until(`!${SHEET}`, 15_000);
  step("a new draft each time: a new setup discussion's id too");
  await openSheet();
  const next = await app.run(`__pillNewProject.draft()`);
  assert.notEqual(next.setup, plain.args.setup_thread);
  assert.match(next.setup, /^thr_/);
  await closeSheet();
});
