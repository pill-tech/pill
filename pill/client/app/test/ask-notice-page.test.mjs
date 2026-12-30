// An ask and a notice are one kind of page (asks/AskView.tsx, asks/NoticeView.tsx, asks/ask-view.css), in the real app in
// a headless Chrome, on a desktop beside the Inbox's list, on a tablet and on a phone:
//
//   - the title keeps one line, cut with an ellipsis; pressed it shows whole, pressed again it is one line;
//   - what is done with it (Open thread, Snooze beside the list, Copy ID, More) stands in the title's row, at its end;
//   - an ask's menu stays open while the ask syncs under it, and on a phone it is a sheet from the foot;
//   - the questions stand at the head with their answers from two questions on;
//   - the answers and a notice's foot stand in the middle; the phone's dock is away on both;
//   - on a phone, 390 down to 320, where it came from has a line of its own and its names give way: nothing in it stands
//     over the stepper, the files or the time, or runs off the screen, whatever its project and task are called;
//   - on a phone a notice opened from the Inbox slides in and Back slides it out, the list as it was left;
//   - on a phone Back is there while a notice is read and when it is not found, and a notice's title is as it was written.
//
// `SHOTS_DIR=<folder>` also keeps a picture of each, Dark and Light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { registerKept } from "./deliverables-seed.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const live = !!process.env.CHROME && existsSync(HUB);
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const cmd = (hub, name, args, as) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(as ? ["--as-thread-id", as] : []), "--data", hub]).toString());
const madeId = (out, kind) => J(out).match(new RegExp(`${kind}_[0-9A-HJKMNP-TV-Z]{26}`))?.[0];

const LONG = "Choose the hall, the caterer and the coach for the offsite before the deposits fall due at the end of the week and the prices go up for everyone";
const VIEW = (id) => `document.querySelector(${J(`.main.akv:is([data-ask="${id}"], [data-notice="${id}"])`)})`;
const TITLE = (id) => `${VIEW(id)}.querySelector('h1.akv-t')`;
/** The title, its row's actions (named, in order) and whether each is on the title's line and inside the page. */
const HEAD = (id) => `(() => {
  const v = ${VIEW(id)}, t = ${TITLE(id)}, tr = t.getBoundingClientRect(), pane = v.getBoundingClientRect();
  const acts = v.querySelector('.akv-acts');
  const words = document.createRange(); words.selectNodeContents(t);
  const own = [...acts.querySelectorAll('button')].filter((b) => b.getClientRects().length && !b.closest('[role=menu]'));
  const row = (acts.closest('.pgh, .akv-tr') ?? acts).getBoundingClientRect();
  return {
    line: parseFloat(getComputedStyle(t).lineHeight), h: words.getBoundingClientRect().height, press: tr.height, cut: t.scrollWidth > t.clientWidth + 1, whole: t.hasAttribute('data-whole'),
    inTitleRow: acts.parentElement === t.parentElement,
    names: own.map((b) => b.getAttribute('aria-label') ?? b.textContent.trim()),
    words: own.map((b) => [...b.querySelectorAll('.akv-al')].some((s) => s.getClientRects().length > 0)),
    boxes: own.map((b) => { const r = b.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom, w: r.width, h: r.height }; }),
    title: { l: tr.left, r: tr.right, t: tr.top, b: tr.bottom }, row: { t: row.top, b: row.bottom }, pane: { l: pane.left, r: pane.right },
    index: v.querySelectorAll('.akl .agl-q').length, dock: document.documentElement.dataset.uDock ?? 'on',
    over: document.scrollingElement.scrollWidth - innerWidth,
  };
})()`;
const MIDDLE = (id, sel) => `(() => {
  const v = ${VIEW(id)}, bar = v.querySelector('.akb, .akn-foot').getBoundingClientRect(), own = [...v.querySelectorAll(${J(sel)})].filter((b) => b.getClientRects().length).map((b) => b.getBoundingClientRect());
  return { n: own.length, off: Math.abs((Math.min(...own.map((r) => r.left)) + Math.max(...own.map((r) => r.right))) / 2 - (bar.left + bar.right) / 2) };
})()`;

test("an ask and a notice are one kind of page on a desktop, a tablet and a phone", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const shots = process.env.SHOTS_DIR ? resolve(process.env.SHOTS_DIR) : null;
  if (shots) mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Offsite" }), "prj");
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Plan the offsite" }), "thr");
    const choice = (id, question, a, b) => ({ id, kind: "choice", question, recommended: "a", options: [{ id: "a", label: a, consequence: "Holds the date with a deposit." }, { id: "b", label: b, consequence: "Leaves the date open for a week." }] });
    const raise = (title, parts) => madeId(cmd(app.hub, "ask.raise", { title, context: "The offsite is in two weeks and the bookings have to be settled by Friday.\n\n## What I found\nThe hall seats forty and has a projector.", parts }, thread), "ask");
    const hall = choice("hall", "Where do we hold it?", "The hall", "The barn");
    const food = choice("food", "Who brings the food?", "A caterer", "We cook");
    const coach = choice("coach", "How do we get there?", "A coach", "Our own cars");
    const three = raise(LONG, [hall, food, coach]);
    const two = raise("Settle the hall and the food", [hall, food]);
    const one = raise("Book the hall", [hall]);
    const notice = madeId(cmd(app.hub, "notice.post", { project, thread, key: "page-1", text: `The offsite plan is ready with every booking in it, the coach times, the menu for both days and who sits where at dinner\n\nThe hall holds the date until Friday. The menu covers both days.` }, thread), "ntc");
    assert.ok(three && two && one && notice, J({ three, two, one, notice }));

    const open = async (id, kind) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ${kind}: ${J(id)} } })`);
      await app.until(`!!${VIEW(id)}?.querySelector('.akv-a') && !!${VIEW(id)}.querySelector('.akv-acts button')`, 20_000);
      await sleep(350);
    };
    const list = async () => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      await app.until(`!!document.querySelector(${J(`.main li[data-ask-id="${three}"]`)})`, 20_000);
    };
    /** On a desktop an ask or a notice opened from its row stands beside the list; from its address it is the page. */
    const beside = async (id) => {
      await list();
      await app.run(`document.querySelector(${J(`.main.akn li:is([data-ask-id="${id}"], [data-notice-id="${id}"]) > .ar`)}).click()`);
      await app.until(`!!${VIEW(id)}?.querySelector('.akv-x') && !!${VIEW(id)}.querySelector('.akv-acts button')`, 15_000);
      await sleep(350);
    };
    const device = async ({ width, height, touch }, theme) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
      await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await sleep(300);
    };
    const shot = async (name) => {
      if (shots) writeFileSync(join(shots, `${name}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    };
    const escape = async () => {
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    };
    /** The head as it should be, whatever the frame: one line and cut, whole once pressed, one line again. */
    const holds = async (id, names, at, { finger = false } = {}) => {
      const f = await app.run(HEAD(id));
      const say = `${at}: ${J(f)}`;
      assert.ok(f.cut && !f.whole && f.h <= f.line + 4, `the title on one line, cut: ${say}`);
      assert.ok(f.inTitleRow, `the actions in the title's row: ${say}`);
      if (at.includes("390")) assert.ok(f.press >= 44, `a phone's title takes a finger's 44px, to be read whole: ${say}`);
      assert.deepEqual(f.names, names, say);
      assert.equal(f.over, 0, `nothing past the window: ${say}`);
      for (const [i, b] of f.boxes.entries()) {
        // Beside the title; on a phone on its trail's row, right over it.
        const clear = at.includes("390") ? b.b <= f.title.t + 1 : b.l >= f.title.r - 1;
        assert.ok(b.t >= f.row.t - 1 && b.b <= f.row.b + 1 && clear && b.r <= f.pane.r + 1, `${names[i]} beside the title, inside the page: ${say}`);
        if (i) assert.ok(b.l >= f.boxes[i - 1].r - 1, `${names[i]} after ${names[i - 1]}: ${say}`);
        if (finger) assert.ok(b.w >= 44 && b.h >= 44, `${names[i]} a finger's 44: ${say}`);
      }
      await app.run(`${TITLE(id)}.click()`);
      await app.until(`${TITLE(id)}.hasAttribute('data-whole')`, 3_000);
      const w = await app.run(HEAD(id));
      assert.ok(!w.cut && w.h > f.h + 8, `pressed, the title whole: ${at}: ${J(w)}`);
      await app.run(`${TITLE(id)}.click()`);
      await app.until(`!${TITLE(id)}.hasAttribute('data-whole')`, 3_000);
      return f;
    };

    for (const theme of ["dark", "light"]) {
      // ---- A desktop, beside the list.
      await device({ width: 1440, height: 900 }, theme);
      await beside(three);
      const f = await holds(three, ["Open thread", "Snooze", "Copy ask ID", "More"], `beside the list, ${theme}`);
      assert.equal(f.index, 3, "three questions: their index");
      await shot(`ask-split-1440-${theme}`);
      if (theme === "dark") {
        // The ask changing under its open menu leaves it open: the actions are drawn once. An open ask holds an update
        // until its changes are shown; shown here with no pointer, as a press of the member's would close the menu.
        await app.run(`${VIEW(three)}.querySelector('.akd-more').click()`);
        await app.until(`!!document.querySelector('.akd-menu')?.getClientRects().length`, 5_000);
        await app.run(`(window.__more = ${VIEW(three)}.querySelector('.akd-more'), true)`);
        const updated = cmd(app.hub, "ask.update", { ask: three, reason: "Forty are coming.", replace_parts: [{ ...food, question: "Who brings the food for forty?" }] }, thread);
        assert.ok(updated.ok !== false, J(updated).slice(0, 400));
        await app.until(`!!${VIEW(three)}.querySelector('.akv-up .btn')`, 15_000);
        await app.run(`[...${VIEW(three)}.querySelectorAll('.akv-up .btn')].find((b) => b.textContent.trim() === 'Show changes').click()`);
        await app.until(`${VIEW(three)}.textContent.includes('Who brings the food for forty?')`, 15_000);
        assert.deepEqual(await app.run(`[window.__more === ${VIEW(three)}.querySelector('.akd-more'), !!document.querySelector('.akd-menu')?.getClientRects().length]`), [true, true], "the menu still open, its button the same");
        await escape();
        await app.until(`!document.querySelector('.akd-menu')?.getClientRects().length`, 5_000);
      }
      await beside(two);
      assert.equal((await app.run(HEAD(two))).index, 2, "two questions, each with its answer");
      await beside(notice);
      const g = await holds(notice, ["Open thread", "Copy notice ID"], `a notice beside the list, ${theme}`);
      assert.ok(Math.abs(g.title.t - f.title.t) <= 1, `one title line, an ask's or a notice's: ${J([f.title, g.title])}`);
      const foot = await app.run(MIDDLE(notice, ".akn-actions > button"));
      // With a reply line in it (asks_notices_ux_v2) the foot runs from the column's start to its end, its actions last.
      const line = await app.run(`(() => { const v = ${VIEW(notice)}, l = v.querySelector('.akn-foot .nc-line')?.getBoundingClientRect(), c = v.querySelector('.akv-a .akn-words').getBoundingClientRect(), b = [...v.querySelectorAll('.akn-foot .akn-actions > button')].filter((e) => e.getClientRects().length).map((e) => e.getBoundingClientRect()); return l ? { start: Math.abs(l.left - c.left), end: Math.abs(Math.max(...b.map((r) => r.right)) - c.right), after: Math.min(...b.map((r) => r.left)) >= l.right - 1 } : null; })()`);
      if (line) assert.ok(foot.n >= 1 && line.start <= 1 && line.end <= 1 && line.after, `the reply line and the notice's actions from end to end: ${J(line)}`);
      else assert.ok(foot.n >= 2 && foot.off <= 2, `the notice's buttons in the middle: ${J(foot)}`);
      await shot(`notice-split-1440-${theme}`);

      // ---- The page alone (opened from the thread), then a tablet and a phone.
      for (const d of [
        { name: "1440", width: 1440, height: 900 },
        { name: "834", width: 834, height: 1194, touch: true },
        { name: "390", width: 390, height: 844, touch: true },
      ]) {
        const at = `${d.name} ${theme}`;
        const phone = d.width <= 600;
        if (d.name !== "1440") await device(d, theme);
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
        await app.until(`location.hash.includes(${J(thread)})`, 15_000);
        await open(three, "ask");
        // On a phone Copy ID is in More, the title taking its room, and Snooze is the row's own swipe.
        const h = await holds(three, phone ? ["Open thread", "More"] : ["Open thread", "Snooze", "Copy ask ID", "More"], at, { finger: !!d.touch });
        assert.equal(h.words.some(Boolean), d.name === "1440", `their words where the row has the room: ${at}: ${J(h.words)}`);
        assert.equal(h.index, 3, at);
        if (phone) assert.equal(h.dock, "off", `no dock under an ask: ${at}`);
        await shot(`ask-${d.name}-${theme}`);
        if (phone) {
          await app.run(`${VIEW(three)}.querySelector('.akd-more').click()`);
          await app.until(`!!document.querySelector('.akd-menu.u-menu-sheet')?.getClientRects().length`, 5_000);
          await sleep(500);
          const m = await app.run(`(() => { const r = document.querySelector('.akd-menu.u-menu-sheet').getBoundingClientRect(); return { l: r.left, w: r.width, b: r.bottom, vw: innerWidth, vh: innerHeight, rows: [...document.querySelectorAll('.akd-menu .u-menu-i')].map((i) => [i.textContent.trim(), i.getBoundingClientRect().height]) }; })()`);
          assert.ok(m.w >= m.vw - 40 && m.b >= m.vh - 40, `a sheet from the foot: ${J(m)}`);
          assert.ok(m.rows.map((r) => r[0]).join() === "Copy ID,Dismiss ask" && m.rows.every((r) => r[1] >= 44), J(m));
          await shot(`ask-more-${d.name}-${theme}`);
          await escape();
          await app.until(`!document.querySelector('.akd-menu')?.getClientRects().length`, 5_000);
        }
        await open(one, "ask");
        await app.run(`${VIEW(one)}.querySelector('.akb').scrollIntoView({ block: 'end' })`);
        const mid = await app.run(MIDDLE(one, ".akb-acts > button"));
        assert.ok(mid.n >= 1 && mid.off <= 30, `the answer in the bar's middle: ${at}: ${J(mid)}`);
        await open(notice, "notice");
        const n = await holds(notice, ["Open thread", "Copy notice ID"], `notice ${at}`, { finger: !!d.touch });
        if (phone) assert.equal(n.dock, "off", `no dock under a notice: ${at}`);
        await shot(`notice-${d.name}-${theme}`);
      }
    }
    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

/**
 * What is wrong in the row that says where `id` came from, as drawn: a piece over another, past the row, or wider than its
 * own box with nothing to cut it. A link's box is measured without its reach for a finger (its padding). And its lines.
 */
const ROW = (id) => `(() => {
  const m = ${VIEW(id)}.querySelector('.akv-h > .akv-m'), from = m.querySelector(':scope > .akv-from'), R = m.getBoundingClientRect(), bad = [];
  const box = (e) => { const r = e.getBoundingClientRect(), c = getComputedStyle(e); return { l: r.left, r: r.right, t: r.top + parseFloat(c.paddingTop), b: r.bottom - parseFloat(c.paddingBottom), w: r.width }; };
  const names = [...from.children], rest = [...m.children].filter((e) => e !== from);
  const all = [...names, ...rest].filter((e) => e.getClientRects().length).map((e) => ({ e, what: (e.className || 'words') + ' "' + e.textContent.trim() + '"', ...box(e) }));
  for (const [i, x] of all.entries()) {
    if (x.l < R.left - 0.5 || x.r > R.right + 0.5) bad.push(x.what + ' past the row: ' + x.l + '..' + x.r + ' in ' + R.left + '..' + R.right);
    if (getComputedStyle(x.e).overflowX === 'visible' && x.e.scrollWidth > x.e.clientWidth + 1) bad.push(x.what + ' runs out of its box');
    for (const y of all.slice(i + 1)) if (Math.min(x.r, y.r) - Math.max(x.l, y.l) > 0.5 && Math.min(x.b, y.b) - Math.max(x.t, y.t) > 0.5) bad.push(x.what + ' over ' + y.what);
  }
  const over = document.scrollingElement.scrollWidth - innerWidth, pane = ${VIEW(id)};
  if (over > 0 || pane.scrollWidth > pane.clientWidth) bad.push('the page scrolls sideways by ' + Math.max(over, pane.scrollWidth - pane.clientWidth));
  const F = box(from), under = rest.filter((e) => e.getClientRects().length).map(box);
  const mids = names.map((e) => { const b = box(e); return (b.t + b.b) / 2; });
  if (Math.max(...mids) - Math.min(...mids) > 1) bad.push('its words are not on one line: ' + mids.join(', '));
  const narrow = names.filter((e) => e.matches('.akp, .ask-from-l, .ask-from-i')).map((e) => [e.textContent.trim(), box(e).w]).filter(([, w]) => w < 24);
  const hit = [...from.querySelectorAll('a'), ...${VIEW(id)}.querySelectorAll('.akv-sp > button')].filter((e) => { const r = e.getBoundingClientRect(), h = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return !(h && (e === h || e.contains(h))); }).map((e) => e.textContent.trim() || e.getAttribute('aria-label'));
  return { bad, narrow, hit, own: under.every((u) => u.t >= F.b - 0.5), oneLine: under.length < 2 || Math.max(...under.map((u) => (u.t + u.b) / 2)) - Math.min(...under.map((u) => (u.t + u.b) / 2)) <= 1, under: rest.map((e) => e.textContent.trim()), says: from.textContent.replace(/\\s+/g, ' ').trim() };
})()`;

test("on a phone where an ask or a notice came from never runs into what follows it, and Back is always there", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const shots = process.env.SHOTS_DIR ? resolve(process.env.SHOTS_DIR) : null;
  if (shots) mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  await app.listen();
  try {
    const NAME = "pill.dev Accounting";
    const project = madeId(cmd(app.hub, "project.create", { name: NAME }), "prj");
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Close the December books with the accountant" }), "thr");
    const home = madeId(cmd(app.hub, "thread.create", { project: null, title: "Sort out the household paperwork" }), "thr");
    const TASK = "Reconcile the card statement against every receipt";
    const item = madeId(cmd(app.hub, "item.file", { project, title: TASK }), "itm");
    // Under no project and no outcome: a task with no page to open, so its title is words and no link (`linkedTask`).
    const loose = madeId(cmd(app.hub, "item.file", { thread: home, title: TASK }, home), "itm");
    assert.ok(project && thread && home && item && loose, J({ project, thread, home, item, loose }));
    const raise = (title, as, args = {}) => madeId(cmd(app.hub, "ask.raise", { title, context: "The month closes on Friday and the accountant needs an answer before then.", parts: [{ id: "p", kind: "choice", question: "Which one?", recommended: "a", options: [{ id: "a", label: "The first", consequence: "Settles it today." }, { id: "b", label: "The second", consequence: "Leaves it for Monday." }] }], ...args }, as), "ask");
    const linked = raise("Which statement do we use", thread, { item });
    const unlinked = raise("Which folder do these go in", home, { item: loose });
    const closed = raise("Which bank holds the deposit", thread, { item });
    cmd(app.hub, "ask.answer", { ask: closed, part: "p", value: { kind: "chosen", options: ["a"] } });
    const post = (key, text) => madeId(cmd(app.hub, "notice.post", { project, thread, key, text }, thread), "ntc");
    const files = post("row-files", "The December books are closed\n\nThe three reports are attached.");
    const pinned = ["Profit and loss.md", "Balance sheet.md", "Cash flow.md"].map((name) => registerKept(app.hub, { project, thread, name, mime: "text/markdown", bytes: Buffer.from(`# ${name}\n\nDecember.\n`, "utf8") }));
    cmd(app.hub, "deliverable.pin", { notice: files, deliverables: pinned.map((deliverable) => ({ deliverable })) });
    cmd(app.hub, "notice.dismiss", { notice: files });
    const ios = post("row-ios", "iOS build ready\n\nIt is on the test track.");
    // One that delivers a file: its row opens the page (one of words alone opens its sheet).
    const live = post("row-live", "The January plan is ready\n\nOne page.");
    cmd(app.hub, "deliverable.pin", { notice: live, deliverables: [{ deliverable: pinned[0] }] });
    assert.ok(linked && unlinked && closed && files && ios && live, J({ linked, unlinked, closed, files, ios, live }));

    const device = async (width, theme) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height: 844, deviceScaleFactor: 0, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until(`typeof __pill !== 'undefined' && innerWidth === ${width} && !!document.querySelector('.col, .main')`, 30_000);
      await sleep(300);
    };
    const shot = async (name) => {
      if (shots) writeFileSync(join(shots, `${name}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    };
    /** From the phone's Inbox, every project's: its row pressed, so the ask counts where it stands in the list. */
    const fromList = async (id) => {
      await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
      await app.until(`!!document.querySelector(${J(`.main.mbi .mbi-r[data-ask-id="${id}"] .mbi-face`)})`, 20_000);
      await app.run(`document.querySelector(${J(`.main.mbi .mbi-r[data-ask-id="${id}"] .mbi-face`)}).click()`);
      await app.until(`/\\d+ of \\d+/.test(${VIEW(id)}?.querySelector('.pgh .akv-pos')?.textContent ?? '')`, 15_000);
      await sleep(350);
    };
    const go = async (kind, id, ready) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ${kind}: ${J(id)} } })`);
      await app.until(`!!${VIEW(id)}?.querySelector('.akv-m') && (${ready})`, 20_000);
      await sleep(350);
    };
    const clean = async (id, at, says) => {
      const r = await app.run(ROW(id));
      const say = `${at}: ${J(r)}`;
      assert.deepEqual(r.bad, [], say);
      assert.deepEqual(r.narrow, [], `every name still says something: ${say}`);
      assert.deepEqual(r.hit, [], `a tap on each is its own: ${say}`);
      assert.ok(r.own && r.oneLine, `a line of its own, the rest on one line under it: ${say}`);
      for (const w of says) assert.ok(r.says.includes(w) || r.under.some((u) => u.includes(w)), `${w} is said: ${say}`);
    };
    const BACK = (id) => `(() => { const b = ${VIEW(id)}?.querySelector(':scope > .pgh nav.u-cr .u-cr-it[data-parent]>.u-cr-a'), r = b?.getBoundingClientRect(); return b && { name: b.textContent.trim(), w: r.width, h: r.height, shown: r.top >= 0 && r.left >= 0 && r.right <= innerWidth, dock: document.documentElement.dataset.uDock ?? 'on' }; })()`;
    const backIsThere = async (id, at) => {
      const b = await app.run(BACK(id));
      assert.ok(b?.shown && b.w >= 43.5 && b.h >= 43.5 && b.name === "Inbox", `${at}: up to the Inbox, a finger's 44px: ${J(b)}`);
      assert.equal(b.dock, "off", `${at}: the dock is away, so its trail is the way out`);
    };

    for (const theme of ["dark", "light"])
      for (const width of [390, 360, 320]) {
        const at = `${width} ${theme}`;
        await device(width, theme);
        await fromList(linked);
        await clean(linked, `an ask of ${NAME}, its task a link, ${at}`, [NAME, TASK]);
        await shot(`row-ask-linked-${width}-${theme}`);
        await fromList(unlinked);
        assert.equal(await app.run(`${VIEW(unlinked)}.querySelector('.akv-from .ask-from-i')?.textContent`), TASK, "the task's title, no link");
        await clean(unlinked, `a Home ask, its task no link, ${at}`, ["Home", TASK]);
        assert.ok(await app.run(`(() => { const n = ${VIEW(unlinked)}.querySelector('.akv-from .akp-n'); return n.scrollWidth <= n.clientWidth; })()`), `a short place is said whole, ${at}`);
        await shot(`row-ask-unlinked-${width}-${theme}`);
        await go("ask", closed, `!!${VIEW(closed)}.querySelector('.akv-m > .akv-st')`);
        await clean(closed, `an answered ask, ${at}`, [NAME, "Answered"]);
        await go("notice", files, `/3 files/.test(${VIEW(files)}.querySelector('.akv-m').textContent) && !!${VIEW(files)}.querySelector('.akn-past')`);
        await clean(files, `a dismissed notice with three files, ${at}`, [NAME, "Delivered", "Dismissed", "3 files"]);
        await backIsThere(files, `a notice read, ${at}`);
        await shot(`row-notice-dismissed-${width}-${theme}`);
        if (width === 320 && theme === "dark") {
          // The check sees what it is for: the row as it was, on one line with nothing giving way. A notice's, as an
          // ask's has nothing after its names: its stepper stands in the page's head.
          await app.run(`(() => { const s = document.createElement('style'); s.id = 'was'; s.textContent = '.phn .akv-m.akv-m.akv-m{flex-wrap:nowrap!important}.phn .akv-m>.akv-from.akv-from{flex:0 1 auto!important;order:0!important}.phn .akv-from.akv-from>.akp.akp{flex:none!important;max-width:45cqi!important}'; document.head.append(s); return true; })()`);
          assert.ok((await app.run(ROW(files))).bad.some((b) => b.includes(" over ") || b.includes("past the row")), "the old row is caught");
          await app.run(`(document.getElementById('was').remove(), true)`);
        }
        if (width === 320) {
          // One of Home has no line over its facts, and twelve files and an older date are the longest they get: they wrap.
          const bare = await app.run(`(() => { const m = ${VIEW(files)}.querySelector('.akv-m'), f = m.querySelectorAll('.akv-fact > bdi'); m.querySelector(':scope > .akv-from').remove(); f[0].textContent = '12 files'; f[1].textContent = '23 Nov 2025, 14:03'; const R = m.getBoundingClientRect(); return { over: document.scrollingElement.scrollWidth - innerWidth, inner: m.scrollWidth - m.clientWidth, past: [...m.children].filter((e) => e.getBoundingClientRect().right > R.right + 0.5).map((e) => e.textContent.trim()) }; })()`);
          assert.deepEqual(bare, { over: 0, inner: 0, past: [] }, `a notice of Home's facts inside the screen, ${at}`);
        }
      }

    // ---- A tablet, a finger too: one line there as well, the thread and the task beside each other.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1194, deviceScaleFactor: 0, mobile: false });
    await app.until(`innerWidth === 834 && !document.documentElement.dataset.uDock`, 10_000).catch(() => {});
    await go("ask", linked, `!!${VIEW(linked)}.querySelector('.akv-tr')`);
    await clean(linked, "a tablet", [NAME, TASK]);
    await shot("row-ask-linked-834-light");

    // ---- From the phone's Inbox to a notice and back: a page pushed over the list, then off it, nothing left behind.
    await device(390, "dark");
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`!!document.querySelector('.main.mbi #mbi-tab-notices')`, 20_000);
    await app.run(`(document.querySelector('#mbi-tab-notices').click(), true)`);
    const FACE = `document.querySelector(${J(`.main.mbi .mbi-r[data-notice-id="${live}"].mbi-pinned > .mbi-face`)})`;
    await app.until(`!!${FACE}`, 20_000);
    await sleep(500);
    await app.run(`(() => { globalThis.__PILL_MOTION__ = true; window.__tx = []; new MutationObserver((rs) => { for (const r of rs) for (const n of r.addedNodes) if (n.nodeType === 1 && /\\bu-tx-/.test(String(n.className))) window.__tx.push(String(n.className)); }).observe(document.documentElement, { childList: true, subtree: true }); return true; })()`);
    const SETTLED = `!document.querySelector('.u-tx-scrim, .u-tx-ghost, .u-tx-dock, .u-tx-plate, .u-tx-still, [data-tx-in], [data-tx-left]') && !document.getAnimations().some((a) => a.id === 'n9b' && a.playState === 'running')`;
    await app.run(`(${FACE}.click(), true)`);
    await app.until(`location.hash.includes(${J(live)}) && !!${VIEW(live)}?.querySelector('.akv-a')`, 15_000);
    assert.equal(await app.run(`__pill.nav.transition()`), "push", "a notice is a screen pushed over the Inbox, as an ask is");
    await app.until(SETTLED, 5_000);
    assert.ok((await app.run(`window.__tx.splice(0)`)).some((c) => /u-tx-scrim/.test(c)), "it slid in over the list");
    await backIsThere(live, "a notice opened from the Inbox");
    await app.run(`(${VIEW(live)}.querySelector(':scope > .pgh nav.u-cr .u-cr-it[data-parent]>.u-cr-a').click(), true)`);
    await app.until(`location.hash === '#/inbox' && !!${FACE}`, 10_000);
    assert.equal(await app.run(`__pill.nav.transition()`), "pop", "Back takes it off again");
    await app.until(SETTLED, 5_000);
    assert.ok((await app.run(`window.__tx.splice(0)`)).some((c) => /u-tx-ghost/.test(c)), "it slid out");
    const landed = await app.run(`({ gone: !${VIEW(live)}, tab: document.querySelector('#mbi-tab-notices').getAttribute('aria-selected'), dock: document.documentElement.dataset.uDock ?? 'on', over: document.scrollingElement.scrollWidth - innerWidth })`);
    assert.deepEqual(landed, { gone: true, tab: "true", dock: "on", over: 0 }, "the Inbox's Notices as they were, the dock back");

    // ---- Back while a notice is read, and when there is none.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(ios)} } })`);
    await app.until(`!!${VIEW(ios)}?.querySelector('.akv-a')`, 20_000);
    assert.equal(await app.run(`${TITLE(ios)}.textContent.trim()`), "iOS build ready", "the title as it was written, as its row has it");
    await app.run(`(() => { const p = __pill.the(), o = p.read.bind(p); window.__held = []; window.__hold = true; p.read = (n, a) => (window.__hold ? new Promise((r) => window.__held.push(r)).then(() => o(n, a)) : o(n, a)); return true; })()`);
    const none = `ntc_${"0".repeat(25)}1`;
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(none)} } })`);
    await app.until(`!!${VIEW(none)}?.querySelector(':scope > .akv-ld') && ${SETTLED}`, 15_000);
    await backIsThere(none, "a notice still read");
    await shot("notice-loading-390-dark");
    await app.run(`(window.__hold = false, window.__held.splice(0).forEach((r) => r()), true)`);
    await app.until(`!!${VIEW(none)}?.querySelector(':scope > .akv-nf')`, 30_000);
    await backIsThere(none, "a notice not found");
    await shot("notice-not-found-390-dark");
    await app.run(`${VIEW(none)}.querySelector(':scope > .pgh nav.u-cr .u-cr-it[data-parent]>.u-cr-a').click()`);
    await app.until(`!${VIEW(none)}`, 10_000);

    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});
