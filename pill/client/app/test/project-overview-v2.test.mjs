// A project's redesigned Overview (project/ProjectOverview.tsx), against a real hub that offers it, on a project with 47
// outcomes, five asks, three notices and twelve threads at work (outcome-ledger-world.mjs), in Chrome with a mouse and with
// a finger:
//
//   start: a page opened at the project never draws the old one; the outcomes lead it, whatever the band holds.
//   band: what it opens on, its switch, an ask answered once, the rank of what a thread works on.
//   order: the mouse (the browser's own drag), a finger on the handle and one held on the name, the keys and the Move menu,
//          each kept on the hub; what is called off or refused puts nothing in order; over the composer it is a reference.
//   counts: opened from Home on a device that holds only some of the tasks, none drawn before it is exact. A new device's,
//           and what changes that it never held: project-overview-v2-counts.test.mjs.
//   around: Back finds the place and the row, the sidebar's own order and folds are untouched, nothing runs sideways;
//          paused and stopped; and on a hub that does not offer it all is as it was.
//
//   CHROME=… node --test test/project-overview-v2.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { drag, finger, frame, mouse, point, press, settle, sleep, touch } from "./outcome-ledger-hands.mjs";
import { cmd, outcomesWorld, rows } from "./outcome-ledger-world.mjs";

process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "project_overview_v2" });
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const LI = (id) => `.led li[data-row-id="${id}"]`;
const GRIP = (id) => `${LI(id)} .led-grip`;
const RANKED = `[...document.querySelectorAll('.led li[data-ranked]')].map((li) => li.dataset.rowId)`;
// A list's whole length scrolled by a drag held at its edge: up about 7 s, and with every CPU busy 17 to 33 s; down about 3 s,
// and 11 to 26 s. A frame counts for 50 ms at most (drag.ts, `edgeScroll`), so what a slow frame takes past that is lost to
// the scroll, not made up.
const SELF_SCROLL_MS = 60_000;
// So how long it takes says nothing of its speed on a busy machine. What does is how far each step went for the time its frame
// counts for: each is kept here as it is made (`scrollTop` set on what scrolls), with its frame's time.
const STEPS = (body) => `(() => { const s = ${body}, top = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop'); window.__steps = []; Object.defineProperty(s, 'scrollTop', { configurable: true, get() { return top.get.call(this); }, set(v) { const from = top.get.call(this); top.set.call(this, v); window.__steps.push([document.timeline.currentTime, Math.abs(top.get.call(this) - from)]); } }); return true; })()`;
/** The speed of the steps since `__steps` was last emptied, in px for a 60 Hz frame. The last, cut short by the list's end, is left out. */
const speedOf = (steps) => {
  let far = 0, time = 0;
  for (let i = 1; i < steps.length - 1; i++) far += steps[i][1], time += Math.min(steps[i][0] - steps[i - 1][0], 50);
  return (far / time) * (1000 / 60);
};
/** Holds the edge scroll to `px` for a 60 Hz frame, within a tenth (a step is a whole number of px). */
const atSpeed = async (app, px, what) => {
  const steps = await app.run(`window.__steps.slice()`), speed = speedOf(steps);
  console.log(`${what}: ${speed.toFixed(2)} px a frame over ${steps.length} steps, ${px.toFixed(2)} wanted`);
  assert.ok(steps.length >= 20, `${what}: scrolled in steps: ${steps.length}`);
  assert.ok(Math.abs(speed / px - 1) <= 0.1, `${what}: ${speed.toFixed(2)} px a 60 Hz frame, ${px.toFixed(2)} wanted`);
};
const READY = (n) => `document.querySelectorAll('.led li[data-ranked]').length === ${n}`;
const WATCH = `(() => { const p = __pill.the(); if (p.__sent) return p.__sent.length = 0, true; const send = p.send.bind(p); p.__sent = []; p.send = (name, args, opts) => (name.startsWith('outcome.') && p.__sent.push([name, args]), send(name, args, opts)); return true; })()`;
const SENT = `__pill.the().__sent.length`;
test("a project's redesigned Overview", { timeout: 1_500_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const { project, member, ids, later, parts, threads, asks, raise } = await outcomesWorld(app.hub, { now: app.port });
    const n = ids.length;
    const go = (screen, where = project) => app.run(`__pill.go({ project: ${J(where)}, screen: ${J(screen)} })`);
    const page = `#/p/${encodeURIComponent(project)}/`;
    const HERE = /\/p\/[^/]+\/?(overview)?$/;
    const hubOrder = async () => (await rows(app.hub, "outcome")).filter((o) => o.project === project && !o.parent && o.state === "open").sort((a, b) => (a.rank < b.rank ? -1 : a.rank > b.rank ? 1 : a.created_rev - b.created_rev)).map((o) => o.id);
    const kept = async (order, what) => {
      assert.deepEqual(await app.run(RANKED), order, `${what}: drawn`);
      assert.ok(await settle(async () => J(await hubOrder()) === J(order)), `${what}: on the hub`);
    };
    const moved = (order, id, to) => (order = order.filter((x) => x !== id), order.splice(to, 0, id), order);
    const prefs = async () => J((await rows(app.hub, "member")).find((m) => m.id === member)?.ui_prefs ?? null);
    const before = await prefs();
    let small = false;
    const reopen = async () => {
      await app.run(`(window.__old = true)`);
      await app.send("Page.reload", {});
      await app.until(`!window.__old && typeof __pill !== 'undefined' && !!document.querySelector('.col, .po') && __pill.the().status.caughtUp`, 30_000);
    };

    step("start: a page opened at the project draws no other page first, and the outcomes lead it");
    await go({ kind: "none" });
    await app.until(READY(n), 20_000);
    assert.deepEqual(await app.run(`Object.keys(localStorage).filter((k) => k.startsWith('pill.overview2')).map((k) => [k.length > 'pill.overview2:'.length, localStorage.getItem(k)])`), [[true, "on"]], "kept by the hub's name");
    const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `window.__old1 = 0; new MutationObserver(() => { if (document.querySelector('.pjo:not(.po)')) window.__old1++; }).observe(document, { childList: true, subtree: true });` });
    await reopen();
    await app.until(`${READY(n)} && document.querySelectorAll('.nb .gl-r').length === 3`, 20_000);
    assert.equal(await app.run(`window.__old1`), 0, "never the old one, not for a frame");
    await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
    const inView = `(() => { const b = document.querySelector('.po > .pj-gl').getBoundingClientRect(), foot = Math.min(innerHeight, document.querySelector('form.comp')?.getBoundingClientRect().top ?? innerHeight, document.querySelector('.u-dock')?.getBoundingClientRect().top ?? innerHeight, b.bottom + (document.querySelector('.u-dock') ? 1e4 : 0)); return [...document.querySelectorAll('.led li[data-ranked]')].filter((li) => { const r = li.getBoundingClientRect(); return r.top >= 0 && r.bottom <= foot; }).length; })()`;
    for (const [name, f, least, most] of [["desktop", { width: 1440, height: 900, finger: false }, 10, 330], ["landscape", { width: 1194, height: 834, finger: true }, 7, 355], ["tablet", { width: 834, height: 1194, finger: true }, 9, 355], ["phone", { width: 390, height: 844, finger: true }, 4, 355]]) {
      await frame(app, f);
      await go({ kind: name === "phone" ? "overview" : "none" });
      await app.until(`${READY(n)} && document.querySelectorAll('.nb .gl-r').length === ${name === "phone" ? 2 : 3}`, 20_000);
      await sleep(400);
      const seen = await app.run(inView);
      const starts = await app.run(`document.querySelector('.led li').getBoundingClientRect().top`);
      console.log(`${name}: ${seen} outcomes in view, the first at ${starts}`);
      assert.ok(seen >= least, `${name}: ${seen} whole outcomes in view, at least ${least}`);
      assert.ok(starts <= most, `${name}: the first outcome starts at ${starts}, no lower than ${most}`);
    }
    await frame(app, { width: 1440, height: 900, finger: false });
    await go({ kind: "none" });
    await app.until(READY(n), 20_000);

    step("edges: what starts and what ends on the page's column does so to the pixel");
    const edges = await app.run(`(() => {
      const box = (sel) => document.querySelector(sel).getBoundingClientRect(), words = (sel) => { const r = document.createRange(); r.selectNodeContents(document.querySelector(sel)); return r.getBoundingClientRect(); };
      const dots = document.querySelector('.led-grip svg use').getBoundingClientRect(), flag = [...document.querySelectorAll('.led li[data-ranked] .gl-st')].map((e) => { const r = document.createRange(); r.selectNodeContents(e); return r.getBoundingClientRect().right; });
      const rule = getComputedStyle(document.querySelector('.led-r + .led-r'), '::before'), row = box('.led-r + .led-r');
      return { starts: { dots: dots.left, head: words('#led-h').left, ask: words('.nb .gl-t').left, seg: box('.nb-seg').left }, ends: { flags: Math.max(...flag), button: box('.nb .gl-do').right, stuck: words('.led-hs').right, rule: row.right - parseFloat(rule.right) } };
    })()`);
    for (const [side, at] of Object.entries(edges)) assert.ok(Math.max(...Object.values(at)) - Math.min(...Object.values(at)) <= 1.5, `${side}: ${J(at)}`);

    step("band: opens on what waits, its switch's counts, the rank of what a thread works on");
    const seg = `[...document.querySelectorAll('.nb-seg button')].map((b) => [b.getAttribute('aria-label'), b.getAttribute('aria-checked') === 'true'])`;
    assert.deepEqual(await app.run(seg), [["Waiting on you: 5", true], ["Working now: 12", false], ["Notices: 3", false]]);
    const firstAt = `document.querySelector('.led li').getBoundingClientRect().top`;
    const tops = [await app.run(firstAt)];
    const show = (i) => app.run(`(document.querySelectorAll('.nb-seg button')[${i}].click(), true)`);
    await show(1);
    await app.until(`document.querySelectorAll('.nb .gl-n').length === 3`, 5_000);
    tops.push(await app.run(firstAt));
    const claims = (await rows(app.hub, "item")).filter((i) => i.project === project && i.claim);
    const byId = new Map((await rows(app.hub, "outcome")).map((o) => [o.id, o]));
    const topOf = (o) => (byId.get(o)?.parent ? topOf(byId.get(o).parent) : o);
    const ranksNow = async () => {
      const order = await app.run(RANKED);
      const drawn = await app.run(`[...document.querySelectorAll('.nb .gl-r')].map((r) => [r.querySelector('.gl-t').textContent, r.querySelector('.gl-n').textContent.trim()])`);
      const names = new Map((await rows(app.hub, "thread")).map((x) => [x.title, x.id]));
      for (const [title, rank] of drawn) {
        const of = claims.filter((i) => i.claim.thread === names.get(title)).map((i) => order.indexOf(topOf(i.outcome)) + 1).filter(Boolean);
        assert.equal(rank, of.length ? `#${Math.min(...of)}` : "", title);
      }
    };
    await ranksNow();
    await show(2);
    await app.until(`document.querySelectorAll('.nb .gl-r').length === 3 && !document.querySelector('.nb .gl-n')`, 5_000);
    tops.push(await app.run(firstAt));
    assert.ok(Math.max(...tops) - Math.min(...tops) <= 1, `the outcomes start where they did: ${tops}`);
    await show(0);
    await app.until(`document.querySelectorAll('.nb .gl-do').length === 3`, 5_000);

    step("band: thirty asks stand no taller than five");
    const five = await app.run(firstAt);
    for (let i = 0; i < 5; i++) await raise();
    await app.until(`document.querySelector('.nb-seg button').getAttribute('aria-label') === 'Waiting on you: 30'`, 20_000);
    assert.equal(await app.run(firstAt), five);
    for (const a of (await rows(app.hub, "ask")).filter((a) => threads.includes(a.thread) && a.state === "open" && !asks.includes(a.id))) await cmd(app.hub, "ask.withdraw", { ask: a.id });
    await app.until(`document.querySelector('.nb-seg button').getAttribute('aria-label') === 'Waiting on you: 5'`, 20_000);

    step("band: an ask answered with two quick presses is answered once, and opens no outcome");
    await sleep(900);
    const openAsks = async () => (await rows(app.hub, "ask")).filter((a) => asks.includes(a.id) && a.state === "open").length;
    assert.equal(await openAsks(), 5);
    const approve = await point(app, ".nb .gl-r .gl-do[data-hold]");
    await mouse(app, "mouseMoved", approve);
    for (let i = 0; i < 2; i++) {
      await mouse(app, "mousePressed", approve, { button: "left", buttons: 1, clickCount: 1 });
      await mouse(app, "mouseReleased", approve, { button: "left", buttons: 0, clickCount: 1 });
      await sleep(60);
    }
    await app.until(`document.querySelector('.nb-seg button').getAttribute('aria-label') === 'Waiting on you: 4'`, 10_000);
    await sleep(800);
    assert.equal(await openAsks(), 4, "one answer");
    assert.match(await app.run(`location.hash`), HERE);

    step("counts: from Home, on a device that holds only some of the tasks");
    await go({ kind: "none" }, null);
    await reopen();
    assert.equal(await app.run(`__pill.the().status.workingSetActive`), true, "a working set");
    await app.run(`(() => { const p = __pill.the(), was = p.itemsPage.bind(p); window.__pages = []; p.itemsPage = (q) => (q.outcome && __pages.push([q.outcome, q.limit]), was(q)); return true; })()`);
    // Every count drawn, from the first frame on, by row.
    await app.run(`(() => {
      window.__seen = {};
      const look = () => { for (const li of document.querySelectorAll('.led li[data-ranked]')) { const of = li.querySelector('.gl-of')?.textContent.trim() ?? '-', s = (__seen[li.dataset.rowId] ??= []); if (s[s.length - 1] !== of) s.push(of); } window.__raf = requestAnimationFrame(look); };
      look();
      return true;
    })()`);
    await go({ kind: small ? "overview" : "none" });
    await app.until(READY(n), 20_000);
    await app.until(`!document.querySelector('.led .gl-d[data-known=no]')`, 30_000);
    await sleep(500);
    const seen = await app.run(`(cancelAnimationFrame(__raf), __seen)`);
    const pages = await app.run(`window.__pages`);
    assert.deepEqual([pages.length, new Set(pages.map(([o]) => o)).size, [...new Set(pages.map(([, l]) => l))]], [ids.length + later.length + parts.length, pages.length, [1]], "each list asked once, for one row");
    const owed = (await rows(app.hub, "item")).filter((i) => i.project === project && (i.state === "open" || i.state === "later"));
    const outcomes = (await rows(app.hub, "outcome")).filter((o) => o.project === project);
    const under = (id) => [id, ...outcomes.filter((o) => o.parent === id).flatMap((o) => under(o.id))];
    for (const id of ids) {
      const all = under(id), mine = owed.filter((i) => all.includes(i.outcome)), active = mine.filter((i) => i.claim && !i.stuck).length;
      const last = mine.length ? `${active} of ${mine.length} active` : "-";
      assert.equal(seen[id].at(-1), last, `${id}: exact`);
      assert.ok(seen[id].length <= 2 && (seen[id].length < 2 || seen[id][0] === `${active} active`), `changed once at most: ${J(seen[id])}`);
    }
    assert.equal(await app.run(`document.querySelector('.led-hn').textContent.trim()`), String(n), "the count at its head is the last rank");
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.col .row.nvw .one')].map((e) => e.textContent.trim())`), ["Inbox", "Routines", "Wiki", "Roles"], "no row of its own in the sidebar");
    assert.equal(await app.run(`!!document.querySelector('.col .ord, .col .hgr, .col .hh[data-half=outcomes]')`), false, "none listed in the sidebar, and no grip there");

    step("a task closed while the page is open is one fewer");
    const gone = owed.find((i) => i.outcome === ids[1] && !i.claim && !i.stuck);
    const total = () => app.run(`document.querySelector(${J(LI(ids[1]))}).querySelector('.gl-of').textContent.trim()`);
    const had = Number(/of (\d+)/.exec(await total())[1]);
    const taken = owed.find((i) => i.outcome === ids[1] && i.claim);
    await cmd(app.hub, "item.close", { item: taken.id, proof: { kind: "manual", by: { kind: "member", member }, note: "Checked by hand" } });
    assert.ok(await settle(async () => (await total()).includes(`of ${had - 1} `)), `one fewer than ${had}: ${await total()}`);
    assert.ok(gone, "and some no agent has");

    step("mouse: #7 dropped above #2 is #2, on the hub and after a reload");
    await app.run(WATCH);
    let order = await app.run(RANKED);
    const seventh = order[6];
    const from = await point(app, LI(seventh), 0.4), second = await point(app, LI(order[1]), 0.4);
    await drag(app, from, [{ x: from.x, y: from.y - 60 }, { x: second.x, y: second.y - 8 }]);
    order = moved(order, seventh, 1);
    await kept(order, "dropped");
    assert.equal(await app.run(SENT), 1, "sent once");
    assert.match(await app.run(`location.hash`), HERE, "no click follows");
    await reopen();
    await app.until(READY(n), 20_000);
    assert.deepEqual(await app.run(RANKED), order, "after a reload");
    await app.run(WATCH);

    step("mouse: let go over the composer, an outcome is attached to the message and nothing is put in order");
    const chips = `document.querySelectorAll('form.comp .ich[data-kind=outcome]').length`;
    const chipsWas = await app.run(chips);
    const fifth = await point(app, LI(order[4]), 0.4), over = await point(app, LI(order[1]), 0.4), words = await point(app, "form.comp", 0.5);
    await drag(app, fifth, [over, { x: words.x, y: words.y }]);
    await app.until(`${chips} > ${chipsWas}`, 5_000);
    assert.deepEqual([await app.run(SENT), await app.run(RANKED)], [0, order], "the rows went back");
    assert.ok((await app.run(`document.querySelector('form.comp').textContent`)).includes((await rows(app.hub, "outcome")).find((o) => o.id === order[4]).title.slice(0, 20)), "it is that outcome");

    step("mouse: called off, or let go over the sidebar, puts nothing in order");
    const third = await point(app, LI(order[2]), 0.4), sixth = await point(app, LI(order[5]), 0.4);
    await drag(app, sixth, [third], { drop: false });
    assert.deepEqual(await app.run(RANKED), order);
    const rail = await point(app, `.rail button[data-project=${J(app.world.projects[0])}]`);
    await drag(app, sixth, [third, rail]);
    assert.equal(await app.run(SENT), 0, "no order sent");
    await app.until(`/\\/new$/.test(location.hash) && location.hash.includes(${J(encodeURIComponent(app.world.projects[0]))})`, 5_000);
    await app.until(`!!document.querySelector('li.ach.chr')`, 5_000);
    await go({ kind: small ? "overview" : "none" });
    await app.until(READY(n), 20_000);

    step("keys on the handle: one place, the ends, the focus kept and each move said");
    const id = order[4];
    const focused = `document.activeElement?.matches('.led-grip') ? document.activeElement.dataset.id : null`;
    const said = `[...document.querySelectorAll('[aria-live=polite]')].map((e) => e.textContent).join(' ')`;
    await app.run(`document.querySelector(${J(GRIP(id))}).focus()`);
    for (const [k, to] of [["ArrowUp", 3], ["ArrowDown", 4], ["Home", 0], ["End", n - 1], ["ArrowDown", n - 1], ["Home", 0]]) {
      await press(app, k);
      order = moved(order, id, to);
      await kept(order, k);
      assert.equal(await app.run(focused), id, `${k}: the focus stays on its handle`);
      assert.ok(await app.run(`(() => { const r = document.activeElement.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })()`), `${k}: in view`);
      if (k !== "ArrowDown" || to < n - 1) assert.match(await app.run(said), new RegExp(`moved to ${to + 1} of ${n}`), k);
    }

    step("the Move menu, from a press on the handle: what would do nothing is off, and the focus comes back");
    const menu = `[...document.querySelectorAll('.u-menu')].find((m) => m.matches(':popover-open') || (m.classList.contains('u-menu-sheet') && m.getClientRects().length > 0))`;
    const items = `[...(${menu})?.querySelectorAll('.u-menu-i') ?? []].map((e) => [e.textContent.trim(), e.getAttribute('aria-disabled') === 'true' || e.hasAttribute('data-disabled')])`;
    const openMenu = async (row) => {
      await app.run(`document.querySelector(${J(LI(row))}).scrollIntoView({ block: 'center' })`);
      const g = await point(app, GRIP(row));
      await mouse(app, "mouseMoved", g);
      await mouse(app, "mousePressed", g, { button: "left", buttons: 1, clickCount: 1 });
      await mouse(app, "mouseReleased", g, { button: "left", buttons: 0, clickCount: 1 });
    };
    await openMenu(id);
    await app.until(`${items}.length === 4`, 5_000);
    assert.deepEqual(await app.run(items), [["Move to top", true], ["Move up", true], ["Move down", false], ["Move to bottom", false]]);
    await openMenu(id);
    await app.until(`!(${menu})`, 3_000);
    for (const [word, at, by] of [["Move to top", 20, -20], ["Move down", 10, 1], ["Move up", 30, -1], ["Move to bottom", 3, n - 4]]) {
      const row = order[at], to = at + by;
      await openMenu(row);
      await app.until(`${items}.length === 4`, 5_000);
      await app.run(`[...(${menu}).querySelectorAll('.u-menu-i')].find((e) => e.textContent.trim() === ${J(word)}).click()`);
      order = moved(order, row, to);
      await kept(order, word);
      assert.ok(await settle(() => app.run(`${focused} === ${J(row)}`), 2_000), `${word}: the focus is on its handle`);
    }

    step("refused: the row goes back, and why is said");
    await app.run(`(() => { const p = __pill.the(), send = p.send; p.__was = send; p.send = (name, args, opts) => send(name, name === 'outcome.reorder' ? { ...args, order: [...args.order, args.order[0]] } : args, opts); return true; })()`);
    await app.run(`document.querySelector(${J(GRIP(order[2]))}).focus()`);
    await press(app, "ArrowUp");
    await app.until(`[...document.querySelectorAll('.u-toasts .u-toast-in')].some((e) => /Couldn.t reorder|twice/.test(e.textContent))`, 6_000);
    assert.ok(await settle(async () => J(await app.run(RANKED)) === J(order)), "back as it was");
    assert.deepEqual(await hubOrder(), order, "and so on the hub");
    await app.run(`(() => { const p = __pill.the(); p.send = p.__was; return true; })()`);

    step("Later and Other: opened, never among the ranks");
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.led .led-ord > li:not([data-ranked])')].map((li) => [li.dataset.rowId, li.querySelector('.led-n')?.textContent ?? '', !!li.querySelector('.led-grip')])`), [...later.map((x) => [x, "Later", false]), ["other", "", false]]);

    step("the keyboard: the list is one stop, and Up and Down go from name to name");
    const stops = `[...document.querySelectorAll('.led-l a, .led-l button')].filter((e) => e.tabIndex === 0 && getComputedStyle(e).display !== 'none').length`;
    assert.equal(await app.run(stops), 3, "one row's name, handle and Copy ID");
    await app.run(`document.querySelector(${J(`${LI(order[5])} .led-go`)}).focus()`);
    await press(app, "ArrowDown");
    assert.equal(await app.run(`document.activeElement.closest('li').dataset.rowId`), order[6]);
    await press(app, "ArrowUp");
    assert.equal(await app.run(`document.activeElement.closest('li').dataset.rowId`), order[5]);
    assert.equal(await app.run(stops), 3);

    step("Back: the same place, the keyboard on the row that was opened");
    await app.run(`document.querySelector(${J(LI(order[33]))}).scrollIntoView({ block: 'center' })`);
    await sleep(200);
    const top = await app.run(`document.querySelector('.po > .pj-gl').scrollTop`);
    const name = await point(app, `${LI(order[33])} .led-go`, 0.2);
    await mouse(app, "mouseMoved", name);
    await mouse(app, "mousePressed", name, { button: "left", buttons: 1, clickCount: 1 });
    await mouse(app, "mouseReleased", name, { button: "left", buttons: 0, clickCount: 1 });
    await app.until(`location.hash.endsWith(${J(`/o/${order[33]}`)}) && !!document.querySelector('.main.s10e .u-cr')`, 10_000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.main.s10e .u-cr .u-cr-l')].map((a) => a.textContent.trim())`), ["Harbor"], "its trail, beside the sidebar too");
    await app.run(`history.back()`);
    await app.until(READY(n), 10_000);
    assert.ok(await settle(() => app.run(`Math.abs(document.querySelector('.po > .pj-gl').scrollTop - ${top}) < 2`), 3_000), "scrolled where it was");
    assert.ok(await settle(() => app.run(`document.activeElement?.closest('li')?.dataset.rowId === ${J(order[33])}`), 3_000), "on its row");

    for (const f of [{ name: "phone", small: true, width: 390, height: 844, finger: true }, { name: "tablet", width: 834, height: 1194, finger: true }]) {
      step(`${f.name}: a finger on the handle lifts at once, the page still under it`);
      small = !!f.small;
      await frame(app, f);
      await go({ kind: small ? "overview" : "none" });
      await reopen();
      await app.until(READY(n), 20_000);
      await app.run(WATCH);
      const body = `document.querySelector('${f.small ? ".main.po" : ".po > .pj-gl"}')`;
      await app.run(STEPS(body));
      if (small) await app.run(`(document.querySelector(${J(LI(order[3]))}).scrollIntoView({ block: 'center' }), true)`), await sleep(200);
      const stood = await app.run(`${body}.scrollTop`);
      const grip = await point(app, GRIP(order[4])), to = await point(app, LI(order[1]));
      assert.ok(grip.x > 40, `clear of the edge a swipe back starts from: ${grip.x}`);
      await finger(app, grip, { x: grip.x, y: to.y - 8 }, { end: null });
      assert.equal(await app.run(`document.querySelector('.led li.lift')?.dataset.rowId`), order[4], "held, with no hold first");
      assert.equal(await app.run(`${body}.scrollTop`), stood, "the page is still");
      await touch(app, "touchEnd", null);
      await sleep(120);
      order = moved(order, order[4], 1);
      await kept(order, f.name);

      step(`${f.name}: called off, nothing is sent; a quick finger on a name scrolls; held first, it reorders`);
      await app.run(WATCH);
      const g2 = await point(app, GRIP(order[5]));
      await finger(app, g2, { x: g2.x, y: to.y }, { end: "touchCancel" });
      assert.deepEqual([await app.run(SENT), await app.run(RANKED)], [0, order]);
      const g5 = await point(app, GRIP(order[small ? 4 : 5]));
      await finger(app, g5, { x: g5.x, y: to.y }, { end: null });
      assert.ok(await app.run(`!!document.querySelector('.led li.lift')`), "held");
      await press(app, "Escape");
      await touch(app, "touchEnd", null);
      await sleep(500);
      assert.deepEqual([await app.run(SENT), await app.run(RANKED), await app.run(`!!document.querySelector('.led li.lift')`)], [0, order, false], "Escape puts it back");
      const nm = await point(app, `${LI(order[small ? 4 : 7])} .led-go`, 0.3);
      await finger(app, nm, { x: nm.x, y: nm.y - 200 }, { steps: 8 });
      await sleep(400);
      assert.ok((await app.run(`${body}.scrollTop`)) > 60, "scrolled");
      assert.deepEqual([await app.run(SENT), HERE.test(await app.run(`location.hash`))], [0, true]);
      await app.run(`(${body}.scrollTop = 0, true)`);
      await sleep(200);
      const held = await point(app, `${LI(order[3])} .led-go`, 0.3), dest = await point(app, LI(order[0]));
      await finger(app, held, { x: held.x, y: dest.y - 8 }, { hold: 600 });
      order = moved(order, order[3], 0);
      await kept(order, `${f.name}, held on the name`);

      step(`${f.name}: #40 to #1 in one drag, the page scrolling by itself`);
      const far = order[39];
      await app.run(`document.querySelector(${J(LI(far))}).scrollIntoView({ block: 'center' })`);
      await sleep(200);
      const g3 = await point(app, GRIP(far)), edge = await app.run(`${body}.getBoundingClientRect().top + 6`);
      await finger(app, g3, { x: g3.x, y: edge }, { end: null, steps: 16 });
      await app.run(`(window.__steps.length = 0, true)`);
      await app.until(`${body}.scrollTop === 0`, SELF_SCROLL_MS);
      // 6px in from the edge, of the 36 it starts at: 30/36 of the 14px a frame right at it.
      await atSpeed(app, (14 * 30) / 36, `${f.name}, up`);
      await touch(app, "touchMove", { x: g3.x, y: edge - 2 });
      await sleep(80);
      await touch(app, "touchEnd", null);
      await sleep(150);
      order = moved(order, far, 0);
      await kept(order, "to the top");

      step(`${f.name}: and #1 down past #40, held at the foot (a phone's dock)`);
      await app.run(`(${body}.scrollTop = 0, true)`);
      await sleep(500);
      const down = order[0];
      if (small) await app.run(`(document.querySelector(${J(LI(down))}).scrollIntoView({ block: 'center' }), true)`), await sleep(200);
      const g6 = await point(app, GRIP(down)), foot = await app.run(`(document.querySelector('.u-dock')?.getBoundingClientRect().top + 30) || ${body}.getBoundingClientRect().bottom - 4`);
      await finger(app, g6, { x: g6.x, y: foot }, { end: null, steps: 16 });
      await app.run(`(window.__steps.length = 0, true)`);
      await app.until(`${RANKED}.indexOf(${J(down)}) >= 39`, SELF_SCROLL_MS);
      // A phone's finger is past the edge, over the dock: all of the 14px. A tablet's is 4px in from it: 32/36.
      await atSpeed(app, small ? 14 : (14 * 32) / 36, `${f.name}, down`);
      await touch(app, "touchEnd", null);
      await sleep(200);
      const went = (await app.run(RANKED)).indexOf(down);
      assert.ok(went >= 39, `#${went + 1}`);
      order = moved(order, down, went);
      await kept(order, "down past #40");
      await app.run(`(${body}.scrollTop = 0, true)`);

      step(`${f.name}: a tap on the handle opens the menu; every target is a finger's; nothing runs sideways`);
      // A finger's click right after a drag is the drag's own (`swallowClick`).
      await sleep(500);
      const g4 = await point(app, GRIP(order[2]));
      await touch(app, "touchStart", g4);
      await touch(app, "touchEnd", null);
      await app.until(`${items}.length === 4`, 5_000);
      const tiny = await app.run(`[...document.querySelectorAll('.led-grip, .led li, .u-menu-i, .led-fold')].filter((e) => e.getClientRects().length && e.getBoundingClientRect().height < 43.5).map((e) => e.className)`);
      assert.deepEqual(tiny, []);
      await press(app, "Escape");
      await app.until(`!(${menu})`, 3_000);
      assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth && ${body}.scrollWidth <= ${body}.clientWidth`), true);
      if (f.name !== "phone") continue;
      step("phone: a swipe from the edge goes back; the project's list leads with Overview, and lists no outcome");
      const y = 300;
      await finger(app, { x: 10, y }, { x: 300, y: y + 4 }, { steps: 14 });
      assert.ok(await settle(() => app.run(`!document.querySelector('.po') || !location.hash.endsWith('/overview') || document.documentElement.dataset.drawer === '1' || !!document.querySelector('.col .row')?.getClientRects().length`), 4_000), "gone up");
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.col .row.nvw .one')].map((e) => e.textContent.trim()).slice(0, 4)`), ["Overview", "Routines", "Wiki", "Roles"]);
    }
    step("paused, then stopped: said first, with the way on");
    small = false;
    await frame(app, { width: 1440, height: 900, finger: false });
    await go({ kind: "none" });
    await app.until(READY(n), 20_000);
    for (const [name, word, button] of [["project.pause", "Paused", "Resume"], ["project.stop", "Stopped", "Start"]]) {
      await cmd(app.hub, name, { project, reason: "" });
      await app.until(`document.querySelector('.po-off')?.textContent.trim() === ${J(word + button)}`, 10_000);
      assert.ok(await app.run(`document.querySelector('.po-off').getBoundingClientRect().height`) >= 44);
      await app.run(`(document.querySelector('.po-off button').click(), true)`);
      await app.until(`!document.querySelector('.po-off')`, 10_000);
      assert.equal((await rows(app.hub, "project")).find((p) => p.id === project).state, "active", `${button} works`);
    }
    assert.equal(await prefs(), before, "the member's own order and folds of the sidebar are untouched");
    assert.ok(threads.length);
  } finally {
    await app.close();
  }
});

test("on a hub that does not offer it: the page, the sidebar and the way up from an outcome are as they were", { timeout: 240_000 }, async (t) => {
  const was = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "-project_overview_v2" });
  let app;
  try {
    app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
    const project = app.world.projects[0];
    await app.run(`(location.hash = ${J(`#/p/${encodeURIComponent(project)}`)}, true)`);
    await app.until(`!!document.querySelector('.main.pjo #pj-t') && document.querySelectorAll('.pjo .gl-oc').length > 0`, 15_000);
    assert.deepEqual(await app.run(`[!!document.querySelector('.po, .led, .nb'), !!document.querySelector('.pjo .pj-nd'), !!document.querySelector('.pjn a')]`), [false, true, false]);
    await app.until(`!!document.querySelector('.col .hh[data-half=outcomes]') && document.querySelectorAll('.col .ord li.og').length > 0`, 10_000);
    await app.run(`(document.querySelector('.pjo .gl-oc').click(), true)`);
    await app.until(`/\\/o\\//.test(location.hash) && !!document.querySelector('.main.s10e .oc-strip, .main.s10e .itm, .main.s10e .oc-ng')`, 10_000);
    assert.equal(await app.run(`document.querySelectorAll('.main.s10e .u-cr a').length`), 0, "no trail beside the sidebar that lists it");
  } finally {
    process.env.PILL_DEMO_HUB_ENV = was;
    await app?.close();
  }
});
