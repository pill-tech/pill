// The outward draft's edges on an ask's page and in its thread, in the real app against a real hub
// (itm_01MAGZ1AK9GFKZ9W0PRZV3YT8R):
//
// - Edits not sent yet are the page's alone. Escape, J and K, Close, the stepper and the breadcrumb ask before they leave
//   with them (the kit's Confirm: Keep editing first, Discard), on the card of a hub that sends drafts itself and on the
//   one before it. Nothing edited, nothing is asked.
// - The line a decided ask leaves in its thread (`AskReceipt`) says how the send went: Not sent and Not confirmed in the
//   fault's tone, Sent with its tick. The receipt is read as the answer is given, before the hub has sent anything, so
//   it is the send settling afterwards that is checked, on the page as it stands and on one opened later. It runs the
//   column's whole width, its time under the turns' own, and a screen reader is told what was decided.
//
// PILL_SHOTS=<folder> keeps both at every frame, Dark and Light.
//
//   CHROME=… node --test test/ni-w5-outward-polish.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOVER_FLAGS, openApp } from "./browser.mjs";
import { HUB, J, askOf, cmd, madeId, rows, sleep } from "./asks-interactive-world.mjs";

const skip = !(process.env.CHROME && existsSync(HUB)) && "needs CHROME and a built pill-hub";
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const DESK = { name: "desk", width: 1440, height: 900, finger: false };
const TOUCH = [
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];

async function appOn(t, features, frame, more = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  try {
    const app = await openApp({ width: frame.width, height: frame.height, hover: !frame.finger, chrome: frame.finger ? FINGER : HOVER_FLAGS, signal: t.signal, ...more });
    await app.listen();
    await app.until("typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true", 30_000);
    return app;
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}
const noErrors = (app) => assert.deepEqual(app.said.filter((s) => s.level === "error" && !s.text.startsWith("[network]")).map((s) => s.text.slice(0, 300)), [], "no errors on the console");
async function size(app, f) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
  if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
}
async function mode(app, m) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${m}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(m)} && __pill.the().status.caughtUp === true`, 30_000);
}
async function shoot(app, name) {
  if (!SHOTS) return;
  await app.run("document.fonts.ready.then(() => true)");
  await sleep(450);
  writeFileSync(join(SHOTS, `${name}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
}

const DRAFT = {
  kind: "outward_draft",
  channel: "email",
  to: ["dana.kim@northfield.example"],
  cc: ["finance@northfield.example"],
  subject: "Q4 renewal: signed order form",
  body: "Hi Dana,\n\nThe signed order form for the Q4 renewal is ready. The new term starts 1 January.\n\nThanks,\nSam",
  from_label: "Sam Rivera <sam@atlas.example>",
  integration_id: "fastmail",
};
/** A project of the test's own, and the role a draft is asked from (`ni-w5-outward-draft-shots.mjs`). */
function world(hub, name) {
  const project = madeId(cmd(hub, "project.create", { name }));
  const role = madeId(cmd(hub, "role.create", { scope: { kind: "project", project }, name: "Account manager", harness: "claude-code", drafts_outward: true }));
  const lead = madeId(cmd(hub, "thread.create", { project, title: "Renewals", harness: "claude-code" }));
  assert.ok(project && role && lead, "the project, its role and its lead");
  return { hub, project, role, lead };
}
function raise({ hub, project, role, lead }, title) {
  const thread = madeId(cmd(hub, "thread.create", { project, title: "Northfield renewal", role, harness: "claude-code" }, lead));
  const out = cmd(hub, "ask.raise", { title, context: "Dana asked for the signed form before Friday.", blocking: false, parts: [{ id: "p1", ...DRAFT }] }, thread);
  const id = askOf(out)?.id;
  assert.ok(id, `${title} raised: ${J(out).slice(0, 600)}`);
  return { id, thread, title };
}
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);

// ── leaving with edits not sent ────────────────────────────────────────────────────────────────────────────────

const KEYS = {
  j: { key: "j", code: "KeyJ", text: "j", windowsVirtualKeyCode: 74 },
  k: { key: "k", code: "KeyK", text: "k", windowsVirtualKeyCode: 75 },
  Enter: { key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 },
  Escape: { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 },
};
const press = async (app, name) => {
  const k = KEYS[name];
  await app.send("Input.dispatchKeyEvent", { type: k.text ? "keyDown" : "rawKeyDown", ...k });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k.key, code: k.code, windowsVirtualKeyCode: k.windowsVirtualKeyCode });
};
const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const SHOWN = `([...document.querySelectorAll('.main.akv[data-ask]')].find((e) => e.getClientRects().length > 0)?.dataset.ask ?? null)`;
/** An ask's row in the Inbox: the desktop's list and the tablet's, or the phone's own (`MobileInbox`). */
const row = (id) => `document.querySelector(${J(`.main :is(.akrl, .mbi-l) > li[data-ask-id="${id}"]`)})`;
const ASKS = `[...document.querySelectorAll('[role=alertdialog]')].find((d) => d.getClientRects().length && !d.closest('[data-closed]'))`;
const choice = (words) => `[...(${ASKS}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === ${J(words)})`;
const title = (id) => `${view(id)}.querySelector('.nip :is(textarea.od-title, input[id$="-sub"])')`;
const value = (app, id) => app.run(`${title(id)}?.value`);
/** The screen right above the ask, in its breadcrumb (never the `…` of a path folded up). */
const crumb = (id) => `[...(${view(id)}?.querySelectorAll('.u-cr-a:not(.u-cr-more)') ?? [])].filter((e) => e.getClientRects().length).at(-1)`;

async function fromList(app, project, id) {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
  await app.until(`!!${row(id)}?.querySelector('.ar')`, 20_000);
  await app.until(`__pillFocus.pressCounts(${J(`row:${id}`)}, performance.now())`, 10_000);
  await app.run(`${row(id)}.querySelector('.ar').click()`);
  await app.until(`!!${view(id)}?.querySelector('.nip') && __pillFocus.openedFromList() === ${J(id)}`, 20_000);
}
/** The subject typed over as a member types it, then the field left: the keys are the page's again. */
async function edit(app, id, text) {
  await app.until(`!!${title(id)}`, 10_000);
  await app.run(`(() => { const f = ${title(id)}; f.focus(); f.select(); return true; })()`);
  await app.send("Input.insertText", { text });
  await app.until(`${view(id)}.querySelector('.nip').hasAttribute('data-unsaved')`, 5_000);
  await app.run("(document.activeElement.blur(), true)");
}
const asked = async (app, what) => {
  await app.until(`!!${ASKS}`, 5_000);
  assert.equal(await app.run(`${ASKS}.querySelector('h2, [id^="u-cf"]').textContent.trim()`), "Discard your edits?", what);
  await app.until(`document.activeElement === ${choice("Keep editing")}`, 5_000);
};
/** The question at rest: it opens growing from a little under its size, and a button measured on the way is short of its own. */
const settled = (app) => app.run(`Promise.race([Promise.all(${ASKS}.getAnimations({ subtree: true }).map((a) => a.finished.catch(() => {}))), new Promise((r) => setTimeout(r, 2000))]).then(() => true)`);
const gone = (app) => app.until(`!${ASKS}`, 5_000);

for (const h of [
  { name: "the card of a hub that sends drafts itself", features: "outward_email_cal_drafts", now: true },
  { name: "the card before it", features: "-outward_email_cal_drafts", now: false },
]) {
  test(`unsaved edits are asked about before Escape, J, K, Close, the stepper or the breadcrumb leaves with them: ${h.name}`, { skip, timeout: 300_000 }, async (t) => {
    const app = await appOn(t, h.features, DESK);
    try {
      const w = world(app.hub, "Leaving a draft");
      const [a, b] = [raise(w, "Reply to Dana about the renewal"), raise(w, "Send Dana the order form")];
      const list = `!${SHOWN}`;
      await fromList(app, w.project, a.id);
      // Whichever way the other ask stands in the list.
      const on = (await app.run(`!${view(a.id)}.querySelector('button[aria-label^="Next"]')?.disabled`)) ? "j" : "k";
      const off = on === "j" ? "k" : "j";

      // Nothing edited: nothing asked.
      await press(app, on);
      await app.until(`${SHOWN} === ${J(b.id)}`, 10_000);
      assert.equal(await app.run(`!!${ASKS}`), false, "a draft as it was asked is left at once");
      await press(app, off);
      await app.until(`${SHOWN} === ${J(a.id)} && !!${title(a.id)}`, 10_000);

      await edit(app, a.id, "Changed by hand");
      // Towards the end of the list there is nowhere to go, so nothing to ask.
      await press(app, off);
      await sleep(300);
      assert.deepEqual(await app.run(`[${SHOWN}, !!${ASKS}]`), [a.id, false], "a step that goes nowhere asks nothing");

      for (const key of ["Escape", on]) {
        await press(app, key);
        await asked(app, key);
        assert.equal(await app.run(SHOWN), a.id, `${key}: the ask stays under it`);
        // Escape in it is Keep editing, and never the page's as well.
        await press(app, "Escape");
        await gone(app);
        await sleep(300);
        assert.deepEqual(await app.run(`[${SHOWN}, !!${ASKS}]`), [a.id, false], `${key}: kept`);
        assert.equal(await value(app, a.id), "Changed by hand", `${key}: the edit is as it was`);
      }
      // The same ways out by mouse.
      const held = async (what, button) => {
        await app.run(`(${button}.click(), true)`);
        await asked(app, what);
        await app.run(`(${choice("Keep editing")}.click(), true)`);
        await gone(app);
        assert.deepEqual([await app.run(SHOWN), await value(app, a.id)], [a.id, "Changed by hand"], `${what}: kept`);
      };
      await held("the stepper", `${view(a.id)}.querySelector('button[aria-label^="${on === "j" ? "Next" : "Previous"}"]')`);
      await held("Close", `${view(a.id)}.querySelector('.akv-x')`);
      // Beside the list the ask has no breadcrumb: expanded it has, and the edit is carried there and back.
      await app.run(`(${view(a.id)}.querySelector('.akv-exp').click(), true)`);
      await app.until(`!!${crumb(a.id)}`, 10_000);
      assert.equal(await app.run(`!!${ASKS}`), false, "expanding it leaves nothing");
      await held("the breadcrumb", crumb(a.id));
      await app.run(`(${view(a.id)}.querySelector('.akv-col').click(), true)`);
      await app.until(`!!${view(a.id)}?.querySelector('.akv-exp')`, 10_000);
      assert.deepEqual([await app.run(`!!${ASKS}`), await value(app, a.id)], [false, "Changed by hand"], "beside the list again");

      if (h.now) {
        // The mouse's last press is a second old: the kit gives the focus back to a button just pressed, else to what had it.
        await sleep(1_100);
        // As it was found: out of a recipient's row by Escape, on its mark, and Escape again.
        await app.run(`(${view(a.id)}.querySelector('.od-row[data-edit]').click(), true)`);
        await app.until(`document.activeElement === ${view(a.id)}.querySelector('.od-add')`, 5_000);
        await press(app, "Escape");
        await app.until(`document.activeElement === ${view(a.id)}.querySelector('.od-plus')`, 5_000);
        assert.equal(await app.run(`!!${ASKS}`), false, "the first Escape is the row's");
        await press(app, "Escape");
        await asked(app, "the second Escape");
        await press(app, "Escape");
        await gone(app);
        await app.until(`document.activeElement === ${view(a.id)}.querySelector('.od-plus')`, 5_000);
      }

      // Discard goes where the key was going; the draft is as it was asked.
      await press(app, on);
      await asked(app, "the step");
      await app.run(`(${choice("Discard")}.click(), true)`);
      await app.until(`${SHOWN} === ${J(b.id)}`, 10_000);
      await gone(app);
      await press(app, off);
      await app.until(`${SHOWN} === ${J(a.id)} && !!${title(a.id)}`, 10_000);
      assert.equal(await value(app, a.id), DRAFT.subject, "let go");
      await edit(app, a.id, "Changed again");
      await press(app, "Escape");
      await asked(app, "Escape");
      await app.run(`(${choice("Discard")}.click(), true)`);
      await app.until(list, 10_000);
      assert.equal(askRow(app.hub, a.id).parts[0].spec.subject, DRAFT.subject, "nothing was saved");
      assert.equal(askRow(app.hub, a.id).state, "open", "nothing was answered");
      noErrors(app);
    } finally {
      await app.close();
    }
  });
}

// ── what its thread keeps of it ────────────────────────────────────────────────────────────────────────────────

const ENDS = [
  { as: "Not sent", icon: "#i-fault", failed: true, went: { status: "cancelled", summary: "Not sent: the server refused the message" } },
  { as: "Not confirmed", icon: "#i-fault", failed: true, went: { status: "cancelled", summary: "Not confirmed: the server gave no answer" } },
  { as: "Sent", icon: "#i-check", failed: false, went: { status: "resolved" } },
];
/** The yes used and how the send went, as the hub's own seat says them (`outward_email_cal::settle`). */
function settle(hub, ask, went) {
  const out = JSON.parse(execFileSync(HUB, ["cmd", "hub.answer_used", J({ ask, part: "p1" }), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  assert.ok((out?.result ?? out)?.ok !== false && !out?.error, `used: ${J(out).slice(0, 400)}`);
  const action = askRow(hub, ask)?.parts?.[0]?.spec?.outward_action_id;
  assert.ok(action, "its outward action");
  cmd(hub, "outward.record", { id: action, ...went });
}
const ARC = `document.querySelector('.th .arc')`;
const receipt = (app) => app.run(`(() => { const a = ${ARC}; if (!a) return null; const probe = document.createElement('i'); probe.style.color = 'var(--u-fault)'; a.append(probe); const fault = getComputedStyle(probe).color; probe.remove(); const i = a.querySelector('.arc-i'); return { says: a.querySelector('.arc-s').textContent.trim(), icon: i.querySelector('use').getAttribute('href'), fault: getComputedStyle(i).color === fault, failed: a.hasAttribute('data-failed') }; })()`);
/** The line in its column: from edge to edge of its turn, its time at the end of it, and what it tells a screen reader. */
const column = (app) =>
  app.run(`(() => { const a = ${ARC}, turn = a.closest('.ag').getBoundingClientRect(), card = a.closest('.mc').getBoundingClientRect(), at = a.querySelector('.arc-w').getBoundingClientRect(); return { start: Math.round(card.left - turn.left), end: Math.round(turn.right - card.right), time: Math.round(turn.right - at.right), wide: Math.round(card.width), told: document.getElementById(a.getAttribute('aria-describedby'))?.textContent.trim() ?? null }; })()`);
const inColumn = async (app, words, what) => {
  const { wide, ...is } = await column(app);
  assert.deepEqual(is, { start: 0, end: 0, time: 0, told: words }, what);
  return wide;
};
const says = (app, words) =>
  app.until(`${ARC}?.querySelector('.arc-s')?.textContent.trim() === ${J(words)}`, 15_000).catch(async (e) => {
    // What was there instead: the address, the line, and the thread's own words.
    const was = await app.run(`({ at: location.hash, line: ${ARC}?.textContent ?? null, unread: document.querySelectorAll('.th .arc-at').length, thread: [...document.querySelectorAll('.th')].map((e) => e.innerText.slice(0, 400)) })`).catch(() => null);
    throw new Error(`${e.message}\n  instead: ${J(was)}`);
  });
/** The turn that raised it, as its node tells it: a thread opened later draws a closed ask only where a turn holds it. */
async function told(app, ask) {
  const entries = [{ kind: "text", text: "The signed order form is ready for Dana." }, { kind: "ask", ask: ask.id }];
  const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread: ask.thread, entries }) }).then((r) => r.json());
  assert.ok(said.ok, J(said));
}
const inThread = (app, w, ask) => app.run(`(__pill.go(${J({ project: w.project, screen: { kind: "thread", id: ask.thread } })}), true)`);
/**
 * The line brought to the middle of the screen as a reader brings it. A thread opens at its newest turn and draws only
 * the turns near the screen, and the demo's agent goes on answering: the line may be above all that is drawn.
 */
async function readUp(app) {
  const pane = `[...document.querySelectorAll('.th .msgs')].find((e) => e.getClientRects().length > 0)`;
  await app.until(`!!${pane}?.querySelector('[data-k]')`, 15_000);
  for (let n = 0; n < 40; n++) {
    const at = await app.run(`(() => { const t = ${pane}.getBoundingClientRect(), r = ${ARC}?.getBoundingClientRect(); return { x: t.left + t.width / 2, y: t.top + t.height / 2, top: r ? r.top - t.top : null, h: t.height, up: ${pane}.scrollTop }; })()`);
    if (at.top !== null && (at.up <= 0 || at.top >= at.h * 0.2) && at.top < at.h * 0.8) return;
    const by = at.top === null ? -400 : Math.round(at.top - at.h * 0.4);
    await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: by });
    await sleep(120);
  }
}

/** The line kept in a picture: a turn still coming in under it takes the thread to its end again, so it is looked for after. */
async function shootLine(app, name) {
  const inView = `(() => { const r = ${ARC}?.getBoundingClientRect(), p = ${ARC}?.closest('.msgs')?.getBoundingClientRect(); return !!r && !!p && r.top >= p.top && r.bottom <= p.bottom; })()`;
  for (let n = 0; n < 8; n++) {
    await readUp(app);
    await shoot(app, name);
    if (await app.run(inView)) return;
  }
  throw new Error(`${name}: the line never stayed in view`);
}

test("a draft's line in its thread says how the send went, as it settles and when it is opened later", { skip, timeout: 300_000 }, async (t) => {
  const app = await appOn(t, "outward_email_cal_drafts,asks_notices_ux_v2", DESK);
  try {
    const w = world(app.hub, "A send's end");
    const done = [];
    for (const end of ENDS) {
      const ask = raise(w, `Reply to Dana (${end.as})`);
      await told(app, ask);
      await inThread(app, w, ask);
      const SEND = `[...document.querySelectorAll('.th article.ask .nip-acts button')].find((b) => /^Send/.test(b.textContent.trim()))`;
      await app.until(`!!${SEND} && !${SEND}.disabled`, 20_000);
      await app.run(`(${SEND}.click(), true)`);
      // Read before the hub has sent anything: approved is all that is known.
      await says(app, "Approved");
      assert.deepEqual(await receipt(app), { says: "Approved", icon: "#i-check", fault: false, failed: false });
      settle(app.hub, ask.id, end.went);
      await says(app, end.as);
      assert.deepEqual(await receipt(app), { says: end.as, icon: end.icon, fault: end.failed, failed: end.failed }, `${end.as}, as it settles`);
      done.push({ ask, end });
    }
    // Opened afresh.
    await mode(app, "ink");
    for (const { ask, end } of done) {
      await inThread(app, w, ask);
      await says(app, end.as);
      assert.deepEqual(await receipt(app), { says: end.as, icon: end.icon, fault: end.failed, failed: end.failed }, `${end.as}, opened later`);
      // Past the 640 a card stops at, where the column has the room.
      assert.ok((await inColumn(app, end.as, `${end.as}, in its column`)) > 640, "the whole column");
    }
    // A hub that sends nothing itself: the yes stays unused, its record is not read over and over, and Approved holds.
    const quiet = raise(w, "Reply to Dana (unused)");
    await inThread(app, w, quiet);
    await app.until(`!!document.querySelector('.th article.ask .nip-od')`, 20_000);
    await app.run(`(() => { const p = __pill.the(), read = p.read.bind(p); window.__asked = 0; p.read = (n, a) => { if (n === 'record.rows' && a?.id === ${J(quiet.id)}) window.__asked++; return read(n, a); }; return true; })()`);
    cmd(app.hub, "ask.answer", { ask: quiet.id, part: "p1", value: { kind: "yes" }, through: "web" });
    await says(app, "Approved");
    await sleep(3000);
    assert.ok((await app.run("window.__asked")) <= 4, `read a few times at most: ${await app.run("window.__asked")}`);
    assert.equal((await receipt(app)).says, "Approved");
    noErrors(app);
  } finally {
    await app.close();
  }
});

// ── both, at every frame ───────────────────────────────────────────────────────────────────────────────────────

test("the question and the thread's line at every frame, Dark and Light", { skip: skip || (!SHOTS && "PILL_SHOTS keeps them"), timeout: 600_000 }, async (t) => {
  // Every frame is gone through before any fault is told.
  const faults = [];
  for (const frames of [[DESK], TOUCH]) {
    const app = await appOn(t, "outward_email_cal_drafts,asks_notices_ux_v2", frames[0], { quiet: true });
    try {
      const w = world(app.hub, "Northfield");
      const open = [raise(w, "Reply to Dana about the renewal"), raise(w, "Send Dana the order form")];
      const ended = [];
      for (const end of ENDS) {
        const ask = raise(w, "Reply to Dana about the renewal");
        await told(app, ask);
        cmd(app.hub, "ask.answer", { ask: ask.id, part: "p1", value: { kind: "yes" }, through: "web" });
        settle(app.hub, ask.id, end.went);
        ended.push({ ask, end });
      }
      for (const f of frames) {
        await size(app, f);
        for (const m of ["ink", "paper"]) {
          try {
            await mode(app, m);
            await fromList(app, w.project, open[0].id);
            await edit(app, open[0].id, "Q4 renewal: signed order form and next steps");
            // As it is left there: by its key, or by a finger on its breadcrumb.
            if (f.finger) await app.run(`(${crumb(open[0].id)}.click(), true)`);
            else await press(app, "Escape");
            await asked(app, `${f.name} ${m}`);
            await settled(app);
            const box = await app.run(`(() => { const r = ${ASKS}.getBoundingClientRect(); return { left: r.left, right: innerWidth - r.right, wide: document.documentElement.scrollWidth - innerWidth, small: [...${ASKS}.querySelectorAll('button')].filter((b) => b.getClientRects().length && b.getBoundingClientRect().height < ${f.finger ? 44 : 28} && b.textContent.trim()).length }; })()`);
            assert.ok(box.left >= 0 && box.right >= 0 && box.wide <= 1 && !box.small, `${f.name} ${m}: the question fits, its buttons in reach: ${J(box)}`);
            await shoot(app, `${f.name}-${m}-leave`);
            await app.run(`(${choice("Discard")}.click(), true)`);
            await gone(app);
            // Back at the list before anything else is opened: the way there is a step through the history.
            await app.until(`!${SHOWN}`, 10_000);
            for (const { ask, end } of ended) {
              await inThread(app, w, ask);
              await readUp(app);
              await says(app, end.as);
              await inColumn(app, end.as, `${f.name} ${m}: ${end.as}, in its column`);
              await shootLine(app, `${f.name}-${m}-thread-${end.as.toLowerCase().replace(" ", "-")}`);
            }
          } catch (e) {
            faults.push(`${f.name} ${m}: ${e.message}`);
          }
        }
      }
      noErrors(app);
    } finally {
      await app.close();
    }
  }
  assert.deepEqual(faults, []);
});
