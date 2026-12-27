// The Inbox's rows and its keys on the live app against a real hub, where the hub offers the row's menu
// (`inbox_row_chooser`, as every hub does) and where it is told to leave it out.
//   Notices stand first, above the asks, and J and K step through them first, then the asks; a group folded away is
//   passed over; E dismisses a notice, with Undo, and steps on; A answers an ask and never a notice.
//   Offered: another answer picked on the row, by its menu or a digit, is held and sent by the tick (or A) alone.
//   Not offered: the answer is said beside the tick, no button and no menu, and a digit picks nothing.
// Needs CHROME, `npm run build` and the release hub (test/browser.mjs).

import assert from "node:assert/strict";
import { test } from "node:test";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";

const J = JSON.stringify;
const live = !!process.env.CHROME;
const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(what, get, ms = 15_000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
}

/** The app on a hub that offers the row's menu, or one that does not. */
const appOn = (offered, { signal, ...opts }) => withHubEnv({ PILL_HUB_FEATURES: offered ? "inbox_row_chooser" : "-inbox_row_chooser" }, () => openApp({ quiet: true, ...opts, signal }));

/** Why each is asked: the line under a title whose answer has nothing to say yet. */
const CONTEXT = "The launch needs this before the press goes out.";
/** A project with three asks (the newest first: a choice with nothing recommended, a choice, an approval) and two notices. */
function seed(hub) {
  const project = made(cmd(hub, "project.create", { name: "Row answers" }));
  const thread = made(cmd(hub, "thread.create", { project, title: "Launch prep", harness: "claude-code" }));
  const raise = (title, part) => {
    cmd(hub, "ask.raise", { title, context: CONTEXT, parts: [part] }, thread);
    return rows(hub, "ask").find((a) => a.title === title).id;
  };
  const restart = raise("Restart the staging worker", { id: "ok", kind: "approve", action: "Restart the staging worker", does: "One service, briefly.", where: "staging", undo: "Start it again." });
  const day = raise("Pick the launch day", { id: "day", kind: "choice", question: "Which day?", recommended: "fri", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }] });
  const colour = raise("Pick a colour", { id: "colour", kind: "choice", question: "Which colour?", options: [{ id: "red", label: "Red", consequence: "Stands out." }, { id: "blue", label: "Blue", consequence: "Sits quietly." }] });
  for (const [key, text] of [["one", "First notice"], ["two", "Second notice"]]) cmd(hub, "notice.post", { project, thread, text, key }, thread);
  return { project, restart, day, colour };
}
const answerIn = (hub, id) => rows(hub, "ask").find((a) => a.id === id)?.parts?.[0]?.answer?.value ?? null;

/** What the desktop's list says and does, read and pressed as a member does. */
function desk(app) {
  const li = (id) => `document.querySelector('.main.akn li:is([data-ask-id="${id}"], [data-notice-id="${id}"])')`;
  return {
    li,
    row: (id) => app.run(`(() => { const l = ${li(id)}; return l && { says: l.querySelector(':is(.akr-ch-w, .akr-a1 .rt)')?.textContent ?? null, own: l.querySelector('.akr-mk')?.textContent ?? null, does: l.querySelector('.akr-g')?.textContent ?? null, why: l.querySelector('.akr-no')?.textContent || null, menu: !!l.querySelector('[data-choose]'), tick: l.querySelector(':scope > .apr')?.title ?? null }; })()`),
    steady: (id) => app.until(`__pillFocus.pressCounts('row:${id}', performance.now())`, 10_000),
    key: async (k, code = `Key${k.toUpperCase()}`, vk = k.toUpperCase().charCodeAt(0)) => {
      await app.send("Input.dispatchKeyEvent", { type: k.length > 1 ? "rawKeyDown" : "keyDown", key: k, code, ...(k.length > 1 ? {} : { text: k }), windowsVirtualKeyCode: vk });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk });
      await sleep(250);
    },
    cursor: () => app.run(`(() => { const l = [...document.querySelectorAll('.main.akn li.cur')]; return l.length > 1 ? 'several' : l.length ? (l[0].dataset.askId ?? l[0].dataset.noticeId) : null; })()`),
    notices: () => app.run(`[...document.querySelectorAll('.main.akn li.akno')].map((l) => l.dataset.noticeId)`),
    groups: () => app.run(`[...document.querySelectorAll('.main.akn .ng > .gp')].map((g) => g.dataset.group)`),
    fold: (group) => app.run(`(document.querySelector('.main.akn .gp[data-group=${group}] h2 .fw').click(), document.activeElement?.blur?.(), true)`),
    /** From the answer's end to the tick that sends it. */
    reach: (id) => app.run(`(() => { const l = ${li(id)}, a = l.querySelector(':is(.akr-ch-p, .akr-a1 .rt)').getBoundingClientRect(), t = l.querySelector(':scope > .apr').getBoundingClientRect(); return Math.round(t.left - a.right); })()`),
  };
}
async function openList(app, s) {
  const d = desk(app);
  await app.run(`(window.__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } }), true)`);
  await app.until(`!!${d.li(s.day)} && !!${d.li(s.restart)} && !!${d.li(s.colour)} && document.querySelectorAll('.main.akn li.akno').length === 2`, 20_000);
  await app.run(`(document.activeElement?.blur?.(), true)`);
  return d;
}

/** The keys over the whole list, as they are on every hub. It ends with the cursor on the first ask. */
async function walkKeys(app, s, d) {
  assert.deepEqual(await d.groups(), ["notices", "open"], "Notices first, above the asks");
  const [first, second] = await d.notices();
  const asks = [s.colour, s.day, s.restart];
  assert.equal(await d.cursor(), null, "nothing picked until a key picks it");
  const seen = [];
  for (let i = 0; i < 6; i++) {
    await d.key("j");
    seen.push(await d.cursor());
  }
  assert.deepEqual(seen, [first, second, ...asks, s.restart], "J: the notices, then the asks, and stops at the last");
  const back = [];
  for (let i = 0; i < 5; i++) {
    await d.key("k");
    back.push(await d.cursor());
  }
  assert.deepEqual(back, [s.day, s.colour, second, first, first], "K: back up into the notices");

  // On a notice: neither A nor a digit does anything; E dismisses it and steps on; Undo brings it back.
  await d.key("a");
  await d.key("1", "Digit1", 49);
  assert.deepEqual(await d.notices(), [first, second], "A and a digit leave a notice as it is");
  assert.equal(await d.cursor(), first);
  await d.key("e");
  await app.until(`!${d.li(first)}`, 8_000);
  assert.equal(await d.cursor(), second, "E dismisses it and steps on to the next notice");
  await d.key("e");
  await app.until(`!${d.li(second)}`, 8_000);
  assert.equal(await d.cursor(), s.colour, "and from the last notice to the first ask");
  await d.key("e");
  assert.ok(await app.run(`!!${d.li(s.colour)}`), "E dismisses no ask");
  const undo = `[...document.querySelectorAll('button.u-toast-a')].find((b) => /^Undo/.test(b.textContent.trim()))`;
  await app.until(`!!${undo}`, 5_000);
  await app.run(`(${undo}.click(), true)`);
  await app.until(`!!${d.li(second)}`, 8_000);
  assert.deepEqual(await d.groups(), ["notices", "open"], "brought back, first again");

  // A group folded away is passed over, and stays folded.
  await d.key("Escape", "Escape", 27);
  await d.fold("notices");
  await d.key("j");
  assert.equal(await d.cursor(), s.colour, "Notices folded: J starts at the asks");
  await d.key("k");
  assert.equal(await d.cursor(), s.colour, "and K goes no higher");
  assert.equal(await app.run(`document.querySelectorAll('.main.akn li.akno').length`), 0, "still folded");
  await d.fold("notices");
  await d.fold("open");
  await d.key("Escape", "Escape", 27);
  for (let i = 0; i < 4; i++) await d.key("j");
  assert.equal(await app.run(`document.querySelectorAll('.main.akn .gp[data-group=open] li').length`), 0, "the asks folded stay folded");
  assert.ok((await d.notices()).includes(await d.cursor()), "J stops at the last notice");
  await d.fold("open");
  await app.until(`!!${d.li(s.colour)}`, 8_000);

  // Enter opens the notice it is on.
  await d.key("Escape", "Escape", 27);
  await d.key("j");
  const at = await d.cursor();
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  await app.until(`location.hash.includes(${J(`/notice/${encodeURIComponent(at)}`)}) || !!document.querySelector('.u-sheet.mbi-sheet')`, 10_000);
}

for (const offered of [true, false]) {
  const hubSays = offered ? "a hub that offers the row's menu" : "a hub told to leave it out";
  test(`Notices first, and the keys over the whole list, on ${hubSays}`, { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
    const app = await appOn(offered, { width: 1440, height: 900, hover: true, signal: t.signal });
    try {
      const s = seed(app.hub);
      const d = await openList(app, s);
      await walkKeys(app, s, d);
      for (const id of [s.colour, s.day, s.restart]) assert.equal(answerIn(app.hub, id), null, "no key of these answered an ask");
    } finally {
      await app.close();
    }
  });
}

test("offered: an answer picked on the row is held, then sent by the tick; a digit picks and A sends", { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
  const app = await appOn(true, { width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const s = seed(app.hub);
    const d = await openList(app, s);
    assert.deepEqual(await d.row(s.day), { says: "Friday", own: null, does: "Before the weekend.", why: null, menu: true, tick: "Friday" }, "the recommended answer, as its tick sends it");
    assert.deepEqual(await d.row(s.restart), { says: "Approve", own: null, does: "One service, briefly.", why: null, menu: true, tick: "Approve" }, "an approval says Approve, never Choose");
    assert.deepEqual(await d.row(s.colour), { says: "Choose", own: null, does: CONTEXT, why: null, menu: true, tick: null }, "nothing recommended: no tick until one is picked");
    assert.ok((await d.reach(s.day)) <= 160, `the answer beside its tick: ${await d.reach(s.day)}`);

    // By the pointer: Monday, held, nothing sent.
    await app.run(`(${d.li(s.day)}.querySelector('[data-choose]').click(), true)`);
    await app.until(`document.querySelectorAll('[role=menu] [role^=menuitem]').length === 2`, 8_000);
    await app.run(`([...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((e) => /Monday/.test(e.textContent)).click(), true)`);
    await app.until(`${d.li(s.day)}.querySelector('.akr-ch-w')?.textContent === 'Monday'`, 8_000);
    assert.deepEqual(await d.row(s.day), { says: "Monday", own: null, does: "A quieter start.", why: null, menu: true, tick: "Monday" }, "the pick is the pill: nothing beside it says so again");
    await sleep(1200);
    assert.equal(answerIn(app.hub, s.day), null, "a pick sends nothing");
    await d.steady(s.day);
    await app.run(`(${d.li(s.day)}.querySelector(':scope > .apr').click(), true)`);
    assert.deepEqual(await until("the day answered", () => answerIn(app.hub, s.day)), { kind: "chosen", options: ["mon"] }, "the tick sends the pick, not the recommendation");
    await app.until(`!${d.li(s.day)}`, 10_000);

    // By the keys, past the notices to the asks: a digit picks by place, A sends it.
    await app.run(`(document.activeElement?.blur?.(), true)`);
    for (let i = 0; i < 3; i++) await d.key("j");
    assert.equal(await d.cursor(), s.colour, "past two notices, the first ask");
    await d.key("9", "Digit9", 57);
    assert.equal((await d.row(s.colour)).says, "Choose", "no ninth answer: nothing picked");
    await d.key("2", "Digit2", 50);
    assert.deepEqual(await d.row(s.colour), { says: "Blue", own: null, does: "Sits quietly.", why: null, menu: true, tick: "Blue" }, "picked, it has a tick");
    await d.key("j");
    await d.key("2", "Digit2", 50);
    assert.deepEqual(await d.row(s.restart), { says: "Decline", own: null, does: null, why: null, menu: true, tick: "Decline" }, "declined, the row never says what approving would do");
    await sleep(1200);
    assert.deepEqual([answerIn(app.hub, s.colour), answerIn(app.hub, s.restart)], [null, null], "a digit sends nothing");
    await d.steady(s.restart);
    await d.key("a");
    assert.deepEqual(await until("the restart declined", () => answerIn(app.hub, s.restart)), { kind: "no" }, "A sends the pick");
  } finally {
    await app.close();
  }
});

for (const offered of [true, false]) {
  test(`a row out of sight takes no key, ${offered ? "with" : "without"} the row's menu: its group folded from the keyboard, or pushed behind Show more`, { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
    const app = await appOn(offered, { width: 1440, height: 900, hover: true, signal: t.signal });
    try {
      const s = seed(app.hub);
      const d = await openList(app, s);
      const enter = async () => {
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
        await sleep(300);
      };
      /** Folds or unfolds a group as Tab and Enter do: no press of the pointer lets the cursor go. */
      const byKey = async (group) => {
        await app.run(`(document.querySelector('.main.akn .gp[data-group=${group}] h2 .fw').focus(), true)`);
        await enter();
      };
      const keys = async () => {
        await d.key("a");
        await d.key("e");
        await d.key("2", "Digit2", 50);
        await sleep(1200);
      };
      const states = () => [s.colour, s.day, s.restart].map((id) => rows(app.hub, "ask").find((a) => a.id === id)?.state);
      const thread = rows(app.hub, "ask").find((a) => a.id === s.day).thread;
      const [first, second] = await d.notices();

      // A notice lit, its group folded: E dismisses nothing.
      await d.key("j");
      assert.equal(await d.cursor(), first);
      await byKey("notices");
      assert.equal((await d.notices()).length, 0, "folded");
      await keys();
      await byKey("notices");
      assert.deepEqual(await d.notices(), [first, second], "both still there");

      // An ask lit, its group folded: A answers nothing and a digit picks nothing.
      await d.key("Escape", "Escape", 27);
      for (let i = 0; i < 4; i++) await d.key("j");
      assert.equal(await d.cursor(), s.day);
      await d.steady(s.day);
      await byKey("open");
      await keys();
      assert.deepEqual(states(), ["open", "open", "open"], "nothing answered");
      await byKey("open");
      await app.until(`!!${d.li(s.day)}`, 8_000);
      assert.equal((await d.row(s.day)).says, "Friday", "nothing picked");

      // The last ask lit, then pushed behind "Show more" by newer ones.
      await d.key("Escape", "Escape", 27);
      for (let i = 0; i < 5; i++) await d.key("j");
      assert.equal(await d.cursor(), s.restart);
      await d.steady(s.restart);
      for (let i = 1; i <= 5; i++) cmd(app.hub, "ask.raise", { title: `Newer ${i}`, context: CONTEXT, parts: [{ id: "ok", kind: "approve", action: `Rename board ${i}`, does: "One name.", where: "staging", undo: "Rename it back." }] }, thread);
      await app.until(`!${d.li(s.restart)} && [...document.querySelectorAll('.main.akn .gp[data-group=open] button')].some((b) => /^Show \\d+ more/.test(b.textContent.trim()))`, 15_000);
      await keys();
      assert.deepEqual(states(), ["open", "open", "open"], "nothing answered behind Show more");
      assert.ok(rows(app.hub, "ask").filter((a) => /^Newer/.test(a.title)).every((a) => a.state === "open"), "nor any newer one in its place");
    } finally {
      await app.close();
    }
  });
}

test("E on the only notice left, with nothing under it, leaves the keyboard on the screen's heading, never on the page", { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
  const app = await appOn(true, { width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const project = made(cmd(app.hub, "project.create", { name: "One notice" }));
    const thread = made(cmd(app.hub, "thread.create", { project, title: "Reports", harness: "claude-code" }));
    cmd(app.hub, "notice.post", { project, thread, text: "The only notice", key: "only" }, thread);
    const d = desk(app);
    await app.run(`(window.__pill.go({ project: ${J(project)}, screen: { kind: "needs" } }), true)`);
    await app.until(`document.querySelectorAll('.main.akn li.akno').length === 1`, 20_000);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await d.key("j");
    assert.equal(await app.run(`document.activeElement?.matches('.main.akn li.akno > .akno-face')`), true, "J puts the keyboard on its row");
    await d.key("e");
    await app.until(`!document.querySelector('.main.akn li.akno')`, 8_000);
    await sleep(300);
    assert.equal(await app.run(`document.activeElement?.matches('.main.akn h1')`), true, `the keyboard is on ${await app.run(`document.activeElement?.outerHTML.slice(0, 120)`)}`);
  } finally {
    await app.close();
  }
});

test("asks that spend, go outside or cannot be undone, by any of their gates, offer no menu and take no digit", { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
  const app = await appOn(true, { width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const s = seed(app.hub);
    const thread = rows(app.hub, "ask").find((a) => a.id === s.day).thread;
    const ids = [["Spends", { gate: "spends" }], ["Spends for good", { gates: ["spends", "irreversible"] }], ["Goes outside too", { gates: ["spends", "outside"] }]].map(([title, more]) => {
      cmd(app.hub, "ask.raise", { title, context: CONTEXT, parts: [{ id: "ok", kind: "approve", action: title, does: "Something that counts.", where: "staging", undo: "None." }], ...more }, thread);
      const a = rows(app.hub, "ask").find((x) => x.title === title);
      assert.equal(a?.state, "open", `${title} raised: ${J(a)}`);
      console.log(`gates of "${title}": ${J({ gate: a.gate, gates: a.gates })}`);
      return a.id;
    });
    const d = await openList(app, s);
    await app.until(ids.map((id) => `!!${d.li(id)}`).join(" && "), 15_000);
    for (const id of ids) {
      assert.deepEqual(await d.row(id), { says: "Approve", own: null, does: "Something that counts.", why: null, menu: false, tick: "Approve" });
      // From the top each time: Escape lets the cursor go, but J goes on from the row the keyboard is still on.
      await d.key("Escape", "Escape", 27);
      await app.run(`(document.activeElement?.blur?.(), true)`);
      for (let i = 0; i < 9 && (await d.cursor()) !== id; i++) await d.key("j");
      assert.equal(await d.cursor(), id);
      await d.key("2", "Digit2", 50);
      assert.equal((await d.row(id)).says, "Approve", "a digit picks nothing");
    }
    assert.equal((await d.row(s.day)).menu, true, "an ordinary ask beside them still has its menu");
    assert.ok(ids.every((id) => answerIn(app.hub, id) === null), "nothing was sent");
  } finally {
    await app.close();
  }
});

test("the answer's button is seen in every state, Dark and Light: at rest, under the pointer, on the picked row, its menu open", { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
  const app = await appOn(true, { width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const s = seed(app.hub);
    const all = [];
    for (const mode of ["ink", "paper"]) {
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 5, y: 895 });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      const d = await openList(app, s);
      const btn = `${d.li(s.day)}.querySelector('[data-choose]')`;
      /** The pill's contrast against all that is painted under it. */
      const seen = async () => {
        await sleep(350);
        return app.run(`(() => {
          const cv = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true });
          const lum = (from) => { cv.fillStyle = '#fff'; cv.fillRect(0, 0, 1, 1); const all = []; for (let e = from; e; e = e.parentElement) all.unshift(getComputedStyle(e).backgroundColor); for (const c of all) { cv.fillStyle = c; cv.fillRect(0, 0, 1, 1); } const [r, g, b] = [...cv.getImageData(0, 0, 1, 1).data].map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
          const p = ${btn}.querySelector('.akr-ch-p'), [x, y] = [lum(p), lum(p.parentElement)].sort((a, b) => b - a);
          return Math.round(((x + 0.05) / (y + 0.05)) * 1000) / 1000;
        })()`);
      };
      const m = { mode, rest: await seen() };
      const [x, y] = await app.run(`(() => { const r = ${btn}.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      assert.ok(await app.run(`${btn}.matches(':hover')`), `${mode}: the pointer is on it`);
      m.hover = await seen();
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 5, y: 895 });
      for (let i = 0; i < 6 && (await d.cursor()) !== s.day; i++) await d.key("j");
      assert.equal(await d.cursor(), s.day, mode);
      m.picked = await seen();
      await d.key("Escape", "Escape", 27);
      assert.equal(await d.cursor(), null, mode);
      await app.run(`(${btn}.click(), true)`);
      await app.until(`${btn}.getAttribute('aria-expanded') === 'true'`, 8_000);
      m.open = await seen();
      all.push(m);
      assert.ok(m.rest >= 1.1, `seen at rest: ${J(m)}`);
      for (const k of ["hover", "open"]) assert.ok(m[k] >= m.rest + 0.05, `${k}: further off the ground than at rest: ${J(m)}`);
      // The picked row is lit whole, under its answer too: as far off that fill as it is off the list at rest.
      assert.ok(m.picked >= 1.1, `picked: seen on the lit row: ${J(m)}`);
    }
    console.log(`the answer's button: ${J(all)}`);
  } finally {
    await app.close();
  }
});

test("not offered: the answer is said beside its tick, with no button and no menu, and a digit picks nothing", { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
  const app = await appOn(false, { width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const s = seed(app.hub);
    const d = await openList(app, s);
    assert.equal(await app.run(`document.querySelectorAll('.main.akn :is([data-choose], .akr-ch, .akr-cs, .akr-chw)').length`), 0, "nothing of the menu is drawn");
    assert.deepEqual(await d.row(s.day), { says: "Friday", own: null, does: "Before the weekend.", why: null, menu: false, tick: "Friday" });
    assert.deepEqual(await d.row(s.colour), { says: null, own: null, does: CONTEXT, why: "No recommendation", menu: false, tick: null }, "nothing recommended: it says why, as before");
    assert.ok((await d.reach(s.day)) <= 160, `the answer beside its tick all the same: ${await d.reach(s.day)}`);
    assert.equal(await app.run(`${d.li(s.day)}.querySelector('.akr-a1').closest('button')?.matches('.ar')`), true, "the answer is part of the row's own button");
    for (let i = 0; i < 4; i++) await d.key("j");
    assert.equal(await d.cursor(), s.day);
    await d.key("2", "Digit2", 50);
    assert.deepEqual(await d.row(s.day), { says: "Friday", own: null, does: "Before the weekend.", why: null, menu: false, tick: "Friday" }, "a digit picks nothing");
    await d.steady(s.day);
    await d.key("a");
    assert.deepEqual(await until("the day answered", () => answerIn(app.hub, s.day)), { kind: "chosen", options: ["fri"] }, "A sends what the row says");
  } finally {
    await app.close();
  }
});

for (const offered of [true, false]) {
  test(`the phone: ${offered ? "the answers open in a sheet, the pick is held, and the tick sends it" : "not offered, the answer is plain words and the tick sends it"}`, { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
    const app = await appOn(offered, { width: 390, height: 844, signal: t.signal });
    try {
      const s = seed(app.hub);
      const li = `document.querySelector('.main.mbi li[data-ask-id="${s.day}"]')`;
      await app.run(`(window.__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } }), true)`);
      // Every row there before any is measured: each comes as its ask does.
      await app.until(`!!${li}?.querySelector('.mbi-tick') && document.querySelectorAll('.main.mbi li[data-ask-id]').length === 3`, 20_000);
      assert.equal(await app.run(`!!${li}.querySelector('[data-choose]')`), offered);
      // Every row's own button is a finger's 44 by its box, whatever its answer is, and none stands over another.
      const boxes = await app.run(`[...document.querySelectorAll('.main.mbi li[data-ask-id]')].map((l) => { const r = (e) => e?.getBoundingClientRect(), f = r(l.querySelector(':scope > .mbi-face')), c = r(l.querySelector('.akr-ch')); return { face: Math.round(f.height), under: c ? Math.round(c.top - f.bottom) : 0 }; })`);
      assert.ok(boxes.length === 3 && boxes.every((b) => b.face >= 44 && b.under >= 0), `44px rows: ${J(boxes)}`);
      let sent = "fri";
      if (offered) {
        await app.run(`(${li}.querySelector('[data-choose]').click(), true)`);
        await app.until(`document.querySelectorAll('.u-menu-sheet [role^=menuitem]').length === 2`, 8_000);
        await app.run(`([...document.querySelectorAll('.u-menu-sheet [role^=menuitem]')].find((e) => /Monday/.test(e.textContent)).click(), true)`);
        await app.until(`${li}.querySelector('.akr-ch-w')?.textContent === 'Monday' && ${li}.querySelector('.mbi-gist')?.textContent === 'A quieter start.'`, 8_000);
        await sleep(1200);
        assert.equal(answerIn(app.hub, s.day), null, "a pick sends nothing");
        sent = "mon";
      } else {
        assert.equal(await app.run(`document.querySelectorAll('.main.mbi :is(.akr-ch, .akr-cs, .mbi-chw)').length`), 0, "nothing of the menu is drawn");
        assert.equal(await app.run(`${li}.querySelector('.mbi-chip')?.textContent`), "Friday");
      }
      await app.until(`__pillFocus.pressCounts('row:${s.day}', performance.now()) && !document.querySelector('.u-menu-sheet')`, 10_000);
      await app.run(`(${li}.querySelector('.mbi-tick').click(), true)`);
      assert.deepEqual(await until("the day answered", () => answerIn(app.hub, s.day)), { kind: "chosen", options: [sent] });
    } finally {
      await app.close();
    }
  });
}

// A long answer wraps under its row at rest; swiped, it keeps to one line clear of the actions, and the row its height.
for (const [what, width, height] of [["a phone", 390, 844], ["an iPad in portrait", 834, 1194], ["an iPad in landscape", 1194, 834]]) {
  test(`a row with a long answer, swiped on ${what}: its height kept, its answer clear of the actions and not pressed`, { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
    const app = await appOn(true, { width, height, signal: t.signal });
    try {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      const s = seed(app.hub);
      const title = "Where the archive goes";
      cmd(app.hub, "ask.raise", { title, context: CONTEXT, parts: [{ id: "where", kind: "choice", question: "Where?", recommended: "cold", options: [{ id: "cold", label: "Keep it in cold storage until the January review is done and signed", consequence: "Slower to open." }, { id: "hot", label: "Here", consequence: "Costs more." }] }] }, rows(app.hub, "ask").find((a) => a.id === s.day).thread);
      const id = rows(app.hub, "ask").find((a) => a.title === title).id;
      const li = `document.querySelector('.main li[data-ask-id="${id}"]')`;
      await app.run(`(window.__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } }), true)`);
      await app.until(`!!${li}?.querySelector('[data-choose]')`, 20_000);
      await sleep(600);
      // Picked over the offered one, it stays on the line it is on as the row is swiped.
      await pickAnswer(app, li, "/Here/");
      await pickAnswer(app, li, "/cold storage/");
      const picked = () => app.run(`(() => { const l = ${li}, r = (e) => e.getBoundingClientRect(), mid = (e) => (e ? r(e).top + r(e).height / 2 : null), top = r(l).top; const snooze = [...l.querySelectorAll(':scope > .ra button')].find((b) => l.dataset.sw && b.checkVisibility()); return { pill: Math.round(r(l.querySelector('.akr-ch-p')).top - top), snooze: snooze ? Math.round(mid(snooze) - top) : null, tick: Math.round(mid(l.querySelector(':scope > :is(.apr, .mbi-tick)')) - top) }; })()`);
      const atRest = await picked();
      const now = () => app.run(`(() => { const l = ${li}, r = (e) => e.getBoundingClientRect(), p = l.querySelector('.akr-ch-p'), w = l.querySelector('.akr-ch-w'); const acts = [...l.querySelectorAll(':scope > .ra button')].filter((b) => l.dataset.sw && b.checkVisibility()).map((b) => r(b).left); return { sw: l.dataset.sw ?? null, h: Math.round(r(l).height), pill: Math.round(r(p).height), clear: acts.length ? Math.round(Math.min(...acts) - r(p).right) : null, seen: p.checkVisibility({ visibilityProperty: true }) && r(w).width > 40, press: getComputedStyle(l.querySelector(':is(.akr-chw, .mbi-chw)')).pointerEvents }; })()`);
      const rest = await now();
      const b = await app.run(`(() => { const r = ${li}.querySelector(':scope > .ar').getBoundingClientRect(); return { x: r.left + 200, y: r.top + 12 }; })()`);
      const touch = (type, x) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y: b.y, id: 1 }] });
      await touch("touchStart", b.x);
      for (let i = 1; i <= 12; i++) {
        await touch("touchMove", b.x - i * 10);
        await sleep(16);
      }
      await touch("touchEnd");
      await app.until(`${li}?.dataset.sw === 'open'`, 3000);
      await sleep(400);
      const open = await now();
      console.log(`long answer ${width} ${J({ rest, open })}`);
      const swiped = await picked();
      assert.ok(Math.abs(swiped.pill - atRest.pill) <= 1, `the answer stays on its line: ${J({ atRest, swiped })}`);
      if (width >= 640 && width !== 834) assert.ok(swiped.snooze !== null && Math.abs(swiped.snooze - swiped.tick) <= 2, `Snooze comes in on the tick's middle: ${J({ atRest, swiped })}`);
      assert.equal(open.h, rest.h, `the row keeps its height: ${J({ rest, open })}`);
      assert.ok(open.pill <= 26 && open.seen && open.clear >= 0 && open.press === "none", `one line, read, clear of the actions: ${J({ rest, open })}`);
    } finally {
      await app.close();
    }
  });
}

/** A finger's page: what a tablet or a phone says of its pointer, which decides every 44px target. */
async function finger(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}
/** Picks the answer that reads `re` from a row's menu (`li`: the row, as an expression). */
async function pickAnswer(app, li, re) {
  await app.run(`(${li}.querySelector('[data-choose]').click(), true)`);
  await app.until(`!!document.querySelector('[role=menu] [role^=menuitem]')`, 8_000);
  await app.run(`([...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((e) => ${re}.test(e.textContent)).click(), true)`);
  await app.until(`${re}.test(${li}.querySelector('.akr-ch-w')?.textContent ?? '') && !document.querySelector('[role=menu]')`, 8_000);
}

/** A comment on the answer the row holds, written on the open ask, and back to the list. */
async function comment(app, project, id, li) {
  await app.run(`(window.__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(id)} } }), true)`);
  const view = `document.querySelector('.main.akv[data-ask="${id}"]')`;
  await app.until(`!!${view}?.querySelector('.akq')`, 15_000);
  await sleep(700);
  const box = `[...(${view}?.querySelectorAll('textarea') ?? [])].find((x) => /^Add a comment/.test(x.placeholder || x.ariaLabel || '') && x.checkVisibility())`;
  await app.run(`(() => { if (!${box}) ${view}.querySelector('.akb-cm')?.click(); return true; })()`);
  await app.until(`!!${box}`, 6_000);
  await app.run(`(${box}.focus(), true)`);
  await app.send("Input.insertText", { text: "Tell support before it starts." });
  await sleep(500);
  await app.run(`(window.__pill.go({ project: ${J(project)}, screen: { kind: "needs" } }), true)`);
  await app.until(`/With your comment/.test(${li}?.querySelector('.akr-mk')?.textContent ?? '')`, 15_000);
  await app.run(`(document.activeElement?.blur?.(), true)`);
  await sleep(500);
}
/** A row, its answer's pill, the mark of what goes with it, and its tick, as boxes; what the row says; how much of the pill's words is cut. */
const readRow = (app, li) => app.run(`(() => {
  const l = ${li}, r = (e) => { const b = e?.getBoundingClientRect(); return b ? { l: b.left, r: b.right, t: b.top, b: b.bottom, w: b.width, h: b.height, m: b.top + b.height / 2 } : null; };
  const pill = l.querySelector(':is(.akr-ch-p, .akr-a1 .rt)'), mark = l.querySelector('.akr-mk'), w = pill.querySelector('.akr-ch-w') ?? pill;
  return { row: r(l), pill: r(pill), mark: r(mark), icons: mark ? mark.querySelectorAll('svg').length : 0, says: l.innerText, title: mark?.title ?? null, box: r(l.querySelector('.akr-ch')), tick: r(l.querySelector(':scope > :is(.apr, .mbi-tick)')), cut: w.scrollWidth - w.clientWidth };
})()`);

// The answer a row holds is said once, by its pill (owner, 26 Dec 2026: "Remove your pick"): one line down the whole list,
// short or long, picked or offered. A comment that goes with it is a mark beside it, never a line of its own.
for (const [what, width, height, touch] of [["a desktop", 1440, 900, false], ["a large iPad on its side", 1366, 1024, true], ["an iPad on its side", 1194, 834, true], ["an iPad in portrait", 834, 1194, true], ["a phone", 390, 844, true]]) {
  test(`a picked answer on ${what}: its pill alone, on one line with every other, and a comment marked beside it`, { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
    const app = await appOn(true, { width, height, hover: !touch, signal: t.signal });
    try {
      if (touch) await finger(app);
      const s = seed(app.hub);
      const thread = rows(app.hub, "ask").find((a) => a.id === s.day).thread;
      const add = (title, part, more = {}) => (cmd(app.hub, "ask.raise", { title, context: CONTEXT, parts: [part], ...more }, thread), rows(app.hub, "ask").find((a) => a.title === title).id);
      const long = add("Where the archive goes", { id: "where", kind: "choice", question: "Where?", recommended: "hot", options: [{ id: "cold", label: "Keep it in cold storage until the January review is done and signed", consequence: "Slower to open." }, { id: "hot", label: "Here", consequence: "Costs more." }] });
      const plain = add("Renew the plan", { id: "ok", kind: "approve", action: "Renew the plan", does: "Charges the card.", where: "Billing", undo: "Refund it." }, { gate: "spends" });
      const li = (id) => `document.querySelector('.main li[data-ask-id="${id}"]')`;
      await app.run(`(window.__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } }), true)`);
      await app.until([long, plain, s.day, s.restart].map((id) => `!!${li(id)}`).join(" && ") + ` && !!${li(long)}.querySelector('[data-choose]')`, 20_000);
      await sleep(500);
      const read = (id) => readRow(app, li(id));
      const before = await read(long);
      const title = () => app.run(`(() => { const l = ${li(s.restart)}; return { h: Math.round(l.getBoundingClientRect().height), weight: getComputedStyle(l.querySelector(':is(.l1, .mbi-t)')).fontWeight }; })()`);
      const undeclined = await title();
      await pickAnswer(app, li(s.restart), "/Decline/");
      const declined = await title();
      assert.equal(declined.weight, undeclined.weight, `${what}: declined, its title keeps its weight`);
      if (width >= 1366) assert.equal(declined.h, undeclined.h, `${what}: and a wide row its height`);
      await pickAnswer(app, li(s.restart), "/Approve/");
      await pickAnswer(app, li(long), "/cold storage/");
      await pickAnswer(app, li(s.day), "/Monday/");
      await sleep(300);
      const wide = width > 834;
      const check = (got, tag) => {
        const why = `${what}, ${tag}: ${J(got)}`;
        for (const x of Object.values(got)) {
          assert.ok(!/your (pick|answer)/i.test(x.says), `whose the answer is goes unsaid ${why}`);
          assert.ok(x.pill.t >= x.row.t && x.pill.b <= x.row.b, `inside the row ${why}`);
          // In a narrow pane on a tablet the tick keeps the title's line, and the answer closes the row.
          if (wide || width === 390) assert.ok(Math.abs(x.tick.m - x.pill.m) <= 1.5, `the answer on the middle of the tick that sends it ${why}`);
          if (wide) assert.ok(x.pill.h <= 26, `one line ${why}`);
          else assert.equal(x.cut, 0, `read whole ${why}`);
          if (touch && x.box) assert.ok(x.box.h >= 44 && x.box.t >= x.row.t - 0.5 && x.box.b <= x.row.b + 0.5, `a finger's 44 inside its own row ${why}`);
        }
        const edge = Object.values(got).map((x) => (wide ? x.pill.r : x.pill.l));
        assert.ok(Math.max(...edge) - Math.min(...edge) <= 1, `every pill ${wide ? "ends" : "starts"} on one line ${J(edge)}`);
        if (wide) assert.ok(Math.abs(got.long.row.h - before.row.h) <= 1, `the row keeps its height: ${before.row.h} then ${got.long.row.h}`);
        return why;
      };
      const all = async () => ({ long: await read(long), short: await read(s.day), plain: await read(plain), other: await read(s.restart) });
      const got = await all(), why = check(got, "picked");
      assert.deepEqual([got.long.mark, got.short.mark], [null, null], `nothing beside a pick ${why}`);
      if (wide) assert.ok(got.long.pill.w >= 215, `a long one has its column's whole width ${why}`);
      // A comment goes with both: a mark on the pill's middle, beside it, in no more room than itself.
      for (const id of [long, s.day]) await comment(app, s.project, id, li(id));
      const noted = await all(), also = check(noted, "with a comment");
      for (const x of [noted.long, noted.short]) {
        assert.deepEqual([x.icons, x.title], [1, "With your comment"], also);
        assert.ok(Math.abs(x.mark.m - x.pill.m) <= 1 && x.mark.w <= 17 && (wide ? x.mark.r <= x.pill.l - 7 && x.mark.r >= x.pill.l - 9 : x.mark.l >= x.pill.r + 7 && x.mark.l <= x.pill.r + 9), `the mark beside the answer, on its line ${also}`);
      }
      if (wide) assert.ok(noted.long.pill.w >= 190, `and the answer keeps nearly all its column ${also}`);
    } finally {
      await app.close();
    }
  });
}

// Where the hub does not offer the menu, an answer is picked on the ask, and its row says it the same way.
for (const [what, width, height, touch] of [["a desktop", 1440, 900, false], ["an iPad in portrait", 834, 1194, true], ["a phone", 390, 844, true]]) {
  test(`with no menu, an answer picked on its ask on ${what}: the row's pill alone, a comment marked beside it on one line`, { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
    const app = await appOn(false, { width, height, hover: !touch, signal: t.signal });
    try {
      if (touch) await finger(app);
      const s = seed(app.hub);
      const thread = rows(app.hub, "ask").find((a) => a.id === s.day).thread;
      const LABEL = "Keep it in cold storage until the January review is done and signed";
      cmd(app.hub, "ask.raise", { title: "Where the archive goes", context: CONTEXT, parts: [{ id: "where", kind: "choice", question: "Where?", recommended: "hot", options: [{ id: "cold", label: LABEL, consequence: "Slower to open." }, { id: "hot", label: "Here", consequence: "Costs more." }] }] }, thread);
      const long = rows(app.hub, "ask").find((a) => a.title === "Where the archive goes").id;
      const li = `document.querySelector('.main li[data-ask-id="${long}"]')`;
      const view = `document.querySelector('.main.akv[data-ask="${long}"]')`;
      await app.run(`(window.__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", ask: ${J(long)} } }), true)`);
      await app.until(`!!${view}?.querySelector('.aop-o input')`, 20_000);
      await sleep(500);
      await app.run(`([...${view}.querySelectorAll('.aop-o')].find((o) => /cold storage/.test(o.textContent)).querySelector('input').click(), true)`);
      await sleep(300);
      await app.run(`(window.__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } }), true)`);
      await app.until(`/cold storage/.test(${li}?.querySelector('.rt')?.textContent ?? '')`, 15_000);
      await sleep(500);
      const wide = width > 834;
      const check = (x, tag) => {
        const why = `${what}, ${tag}: ${J(x)}`;
        assert.equal(x.box, null, `no button of its own ${why}`);
        assert.ok(!/your (pick|answer)/i.test(x.says), `whose the answer is goes unsaid ${why}`);
        assert.ok(Math.abs(x.tick.m - x.pill.m) <= 1.5 || !wide, `on the tick's middle ${why}`);
        assert.ok(wide ? x.pill.h <= 26 : x.cut === 0, `one line where the row is wide, else read whole ${why}`);
        return why;
      };
      const picked = await readRow(app, li);
      assert.equal(picked.mark, null, check(picked, "picked"));
      await comment(app, s.project, long, li);
      const noted = await readRow(app, li), why = check(noted, "with a comment");
      assert.deepEqual([noted.icons, noted.title], [1, "With your comment"], why);
      assert.ok(Math.abs(noted.mark.m - noted.pill.m) <= 1 && (wide ? noted.mark.r <= noted.pill.l - 7 : noted.mark.l >= noted.pill.r + 7), `the mark beside the answer, on its line ${why}`);
    } finally {
      await app.close();
    }
  });
}

test("on an iPad on its side a notice says when beside who sent it, where an ask does", { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
  const app = await appOn(true, { width: 1194, height: 834, signal: t.signal });
  try {
    await finger(app);
    const s = seed(app.hub);
    await openList(app, s);
    await sleep(500);
    const got = await app.run(`[...document.querySelectorAll('.main.akn .akrl > li.akr')].map((l) => { const r = (q) => l.querySelector(q).getBoundingClientRect(), who = r(':scope > .ar > .l2'), at = r(':scope > .ar > .akr-at'); return { notice: l.classList.contains('akno'), who: who.left, gap: Math.round(at.left - who.right), at: Math.round(at.left), line: Math.abs(who.top + who.height / 2 - at.top - at.height / 2) }; })`);
    assert.ok(got.filter((x) => x.notice).length === 2 && got.filter((x) => !x.notice).length === 3, J(got));
    assert.ok(got.every((x) => x.gap === 12 && x.line <= 1.5), `12px after who, on its line: ${J(got)}`);
    assert.equal(new Set(got.map((x) => x.at)).size, 1, `the same sender's times start on one line: ${J(got)}`);
  } finally {
    await app.close();
  }
});

for (const [what, width] of [["a wide list", 1440], ["a narrow list", 900]]) {
  test(`${what}: a row is lit whole under the pointer and the cursor, and the room round its answer opens the ask`, { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
    const app = await appOn(true, { width, height: 900, hover: true, signal: t.signal });
    try {
      const s = seed(app.hub);
      const d = await openList(app, s);
      await sleep(400);
      const lit = (id) => app.run(`(() => { const l = ${d.li(id)}, bg = (e) => getComputedStyle(e).backgroundColor; return { row: bg(l), face: bg(l.querySelector(':scope > .ar')), pill: l.querySelector('.akr-ch-p') ? bg(l.querySelector('.akr-ch-p')) : null }; })()`);
      const none = "rgba(0, 0, 0, 0)";
      const move = async ([x, y]) => (await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y }), await sleep(250));
      /** On the row's words; beside its answer, clear of the answer's own button; on that button. */
      const at = await app.run(`(() => { const l = ${d.li(s.day)}, r = (q) => l.querySelector(q).getBoundingClientRect(), c = r('.akr-ch'), w = r('.akr-chw'), t = r('.l1'); const beside = c.left - w.left > 40 ? c.left - 20 : c.right + 20; return { words: [t.left + 20, t.top + t.height / 2], beside: [beside, c.top + c.height / 2], button: [c.left + c.width / 2, c.top + c.height / 2] }; })()`);
      await move([4, 895]);
      const rest = await lit(s.day);
      assert.equal(rest.row, none, J(rest));
      const [words, beside] = [(await move(at.words), await lit(s.day)), (await move(at.beside), await lit(s.day))];
      for (const [k, v] of Object.entries({ words, beside })) assert.ok(v.row !== none && v.face === none && v.pill !== v.row && v.pill !== rest.pill, `${what}, the pointer ${k === "words" ? "on its words" : "beside its answer"}: one fill, the answer a step off it ${J({ rest, [k]: v })}`);
      await move(at.button);
      assert.equal((await lit(s.day)).row, none, "on the answer's button, that alone");
      await move([4, 895]);
      for (let i = 0; i < 6 && (await d.cursor()) !== s.day; i++) await d.key("j");
      const cur = await lit(s.day);
      assert.deepEqual([cur.row, cur.face], [words.row, none], `the cursor lights the same whole row ${J(cur)}`);
      const [first] = await d.notices();
      for (let i = 0; i < 6 && (await d.cursor()) !== first; i++) await d.key("k");
      assert.equal((await lit(first)).row, words.row, "a notice's too");
      await d.key("Escape", "Escape", 27);
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.beside[0], y: at.beside[1], button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
      await app.until(`location.hash.includes(${J(s.day)})`, 8_000);
      assert.equal(answerIn(app.hub, s.day), null, "opened, nothing sent");
    } finally {
      await app.close();
    }
  });
}

for (const offered of [true, false]) {
  test(`a sweep's count says what its rows send, ${offered ? "a no picked on its row among them" : "with no menu on the row"}; Escape sends none`, { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
    const app = await appOn(offered, { width: 1440, height: 900, hover: true, signal: t.signal });
    try {
      const s = seed(app.hub);
      const d = await openList(app, s);
      /** What the count says as a drag from the day's tick has reached the restart's. */
      const swept = async () => {
        const [a, z] = [await app.run(`(() => { const r = ${d.li(s.day)}.querySelector(':scope > .apr').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`), await app.run(`(() => { const r = ${d.li(s.restart)}.querySelector(':scope > .apr').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`)];
        const mouse = (type, [x, y], buttons) => app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !buttons ? "none" : "left", buttons, clickCount: type === "mouseMoved" ? 0 : 1 });
        await d.steady(s.day);
        await mouse("mouseMoved", a, 0);
        await mouse("mousePressed", a, 1);
        for (let k = 1; k <= 8; k++) await mouse("mouseMoved", [a[0], a[1] + ((z[1] - a[1]) * k) / 8], 1);
        await app.until(`document.querySelectorAll('.main.akn li.swept').length === 2 && !!document.querySelector('.swp-inbox .swp-pill')`, 5_000);
        const says = await app.run(`document.querySelector('.swp-inbox .swp-pill').textContent.replace(/\\s+/g, ' ').trim()`);
        await d.key("Escape", "Escape", 27);
        await mouse("mouseReleased", z, 0);
        await app.until(`!document.querySelector('.swp-inbox')`, 5_000);
        return says;
      };
      assert.equal(await swept(), "Approve 2Esc");
      if (offered) {
        await pickAnswer(app, d.li(s.restart), "/Decline/");
        assert.equal(await swept(), "Approve 1 · Decline 1Esc", "never Approve over a no");
      }
      await sleep(800);
      assert.deepEqual([s.day, s.restart].map((id) => answerIn(app.hub, id)), [null, null], "let go with Escape, nothing is sent");
    } finally {
      await app.close();
    }
  });
}

test("who asked is read whole in a project's own Inbox, and the answers open over the list, never the sidebar", { skip: !live && "needs CHROME and a built pill-hub", timeout: 170_000 }, async (t) => {
  for (const [width, height] of [[1440, 900], [834, 1194]]) {
    const app = await appOn(true, { width, height, hover: width > 1000, signal: t.signal });
    try {
      const s = seed(app.hub);
      const d = await openList(app, s);
      await sleep(500);
      const who = await app.run(`(() => { const w = ${d.li(s.day)}.querySelector('.akr-who'); return { says: w.textContent, cut: w.scrollWidth > w.clientWidth }; })()`);
      assert.deepEqual(who, { says: "Hive", cut: false }, `${width}`);
      await app.run(`(${d.li(s.day)}.querySelector('[data-choose]').scrollIntoView({ block: 'center' }), true)`);
      await sleep(300);
      await app.run(`(${d.li(s.day)}.querySelector('[data-choose]').click(), true)`);
      await app.until(`document.querySelectorAll('[role=menu] [role^=menuitem]').length === 2`, 8_000);
      await sleep(400);
      const at = await app.run(`(() => { const r = (e) => e.getBoundingClientRect(), m = r(document.querySelector('[role=menu]')), l = r(document.querySelector('.main.akn')), b = r(${d.li(s.day)}.querySelector('.akr-ch')); return { menu: [m.left, m.right].map(Math.round), pane: [l.left, l.right].map(Math.round), button: [b.left, b.right].map(Math.round) }; })()`);
      assert.ok(at.menu[0] >= at.pane[0] && at.menu[1] <= at.pane[1], `${width}: over the list alone: ${J(at)}`);
      const edge = width > 1000 ? 1 : 0;
      assert.ok(Math.abs(at.menu[edge] - at.button[edge]) <= 2, `${width}: on its button's edge: ${J(at)}`);
    } finally {
      await app.close();
    }
  }
});
