// How dragging in the sidebar feels, with a real mouse (UI Quality Gate L2b, waves/active #13367 §3): headless Chrome
// with a fine pointer that hovers, driven by CDP mouse events (`Input.dispatchMouseEvent`), against a real hub.
//
//   1. Discussions' + (`New discussion`) never moves: the half's grip comes before it and takes no room at rest, and
//      opening it on hover leaves the + where it was (#12932).
//   2. A half's head dragged by its grip (#12932): a press and a 2px wobble lift nothing; past 4px the head follows the
//      pointer step by step, the other head shows where it lands (a 2px line) and slides into the place left past
//      halfway; let go, the new order is drawn, kept on the hub and after a reload. Up and back alike; Escape puts it
//      back.
//   3. An outcome dragged past the next two (`outcome.reorder`): lifted, previewed in its new place while it moves,
//      dropped there, ranked anew on the hub and after a reload; Up on its handle moves it back one with the focus kept.
//      Discussions' + never moves throughout.
//
// The outcome rows are HTML drag and drop (`draggable`): the mouse goes down on the row for real, and the drag's own
// events (dragstart, dragover at each step, drop, dragend) are sent at the points the mouse passes, each to the element
// under that point, as the browser would: headless Chrome runs no native drag loop of its own.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const settle = async (ok, ms = 10_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await sleep(100);
  return ok();
};

/** How far apart two boxes are, side by side: the most any edge moved. */
const moved = (a, b) => Math.max(Math.abs(a.left - b.left), Math.abs(a.right - b.right), Math.abs(a.top - b.top), Math.abs(a.bottom - b.bottom));
const HEAD = (h) => `document.querySelector('.col .hh[data-half="${h}"]')`;
const GRIP = (h) => `${HEAD(h)}?.querySelector('.hgr')`;
/** Discussions' + in its head (the bar's own "New discussion" is another button). */
const PLUS = `${HEAD("discussions")}?.querySelector('button[aria-label="New discussion"]')`;
const rect = (el) => `(() => { const r = ${el}.getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height }; })()`;
const ORDER = `[...document.querySelectorAll('.col .hh')].map((e) => e.dataset.half)`;
/** A head's drawn offset now: its computed transform's vertical move. */
const translateY = (h) => `(() => { const t = getComputedStyle(${HEAD(h)}).transform; return t && t !== 'none' ? new DOMMatrixReadOnly(t).m42 : 0; })()`;
/** A head's drop line (`::before` above it, `::after` below it): drawn when it has height and a colour. */
const line = (h, pseudo) => `(() => { const s = getComputedStyle(${HEAD(h)}, '${pseudo}'); const bg = s.backgroundColor; return { content: s.content, height: parseFloat(s.height) || 0, bg, painted: !!bg && bg !== 'transparent' && !/rgba\\([^)]*,\\s*0\\)$/.test(bg) }; })()`;

const mouse = (app, type, x, y, extra = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, ...extra });
const key = async (app, k, code, vk) => {
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, windowsVirtualKeyCode: vk });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk });
};
/** The mouse off the column, in the window's far corner: nothing hovered. */
const away = async (app) => (await mouse(app, "mouseMoved", 1420, 880), await sleep(300));

/** The page anew, the hub and the pairing kept: waits for the old page to go first. */
async function reload(app, project) {
  await app.run(`(window.__old = true)`);
  await app.send("Page.reload", {});
  await app.until(`!window.__old && typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp && !document.querySelector('.scr.app.isync')`, 30_000);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
}

/** The member's sidebar order as the hub keeps it. */
const hubOrder = (app, member) => rows(app.hub, "member").find((m) => m.id === member)?.ui_prefs?.sidebar_order ?? null;

async function openProject(app) {
  const project = app.world.projects[0];
  await app.until(`__pill.the().status.caughtUp && !document.querySelector('.scr.app.isync')`, 30_000);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
  await app.until(`!!${HEAD("outcomes")} && !!${HEAD("discussions")} && !!${PLUS}`, 15_000);
  return project;
}

test("1 (#12932): Discussions' + never moves: the grip comes before it, no room at rest, and its reveal on hover leaves the + in place", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    assert.equal(await app.run(`matchMedia('(any-hover: hover)').matches`), true, "a mouse that hovers");
    await openProject(app);
    await away(app);
    const at = await app.run(`(() => {
      const e = ${HEAD("discussions")}.querySelector('.hh-e'), g = e?.querySelector('.hgr[data-half-grip="discussions"]'), p = ${PLUS};
      return { inE: !!g && !!p && e.contains(p), before: !!g && !!p && !!(g.compareDocumentPosition(p) & Node.DOCUMENT_POSITION_FOLLOWING), width: g ? g.getBoundingClientRect().width : -1, tagged: !!e?.querySelector('.hgr[data-half-grip="discussions"]') };
    })()`);
    assert.ok(at.tagged, `Discussions' grip is .hgr[data-half-grip="discussions"] (what the keys' focus return finds it by): ${J(at)}`);
    assert.ok(at.inE, `the grip and the + are in the head's tools: ${J(at)}`);
    assert.ok(at.before, `the grip comes before the +, so the + ends the row (tools, then grip, puts the + left of a hidden grip): ${J(at)}`);
    assert.ok(Math.abs(at.width) <= 0.5, `the grip takes no room at rest: ${at.width}px wide (opacity alone leaves a 24px hole beside the +)`);
    const rest = await app.run(rect(PLUS));
    const hb = await app.run(rect(HEAD("discussions")));
    await mouse(app, "mouseMoved", hb.left + 20, hb.top + hb.height / 2);
    await sleep(350);
    assert.equal(await app.run(`${HEAD("discussions")}.matches(':hover')`), true, "the head is hovered");
    const shown = await app.run(rect(GRIP("discussions")));
    assert.ok(Math.abs(shown.width - 24) <= 0.5, `the grip opens to 24px on hover: ${shown.width}`);
    const hovered = await app.run(rect(PLUS));
    assert.ok(moved(rest, hovered) <= 0.5, `the + moved ${moved(rest, hovered).toFixed(2)}px on hover: ${J({ rest, hovered })}`);
    await away(app);
    assert.ok(moved(rest, await app.run(rect(PLUS))) <= 0.5, "and back at rest");
  } finally {
    await app.close();
  }
});

test("2 (#12932): a half's head dragged by a real mouse: not under 4px; down and up step by step with the drop line, kept on the hub and after a reload; Escape puts it back", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const project = await openProject(app);
    const member = await app.run(`__pill.the().status.member`);
    await away(app);
    const before = await app.run(ORDER);
    assert.deepEqual(before, ["outcomes", "discussions"], "Outcomes on top to start");
    const restPlus = await app.run(rect(PLUS));
    /**
     * The head, once it has stood in one place for 12 frames running, with what is under its grip's middle read in that
     * same frame: measured in one call and hit-tested in another, a list that moves between the two puts the point off
     * the grip. `open`: its grip at its full width too, its reveal over. A head that never rests is said, where it was.
     */
    const still = (h, open) => app.run(`new Promise((done, fail) => {
      const end = performance.now() + 10_000, tops = [];
      let last = '', same = 0;
      const tick = () => {
        const hd = ${HEAD(h)}?.getBoundingClientRect(), r = ${GRIP(h)}?.getBoundingClientRect();
        const now = hd && r ? [hd.left, hd.top, hd.width, hd.height, r.left, r.width].join() : '';
        if (hd && tops.at(-1) !== hd.top) tops.push(hd.top);
        same = now && now === last ? same + 1 : 0;
        last = now;
        if (same >= 12 && (!${J(open)} || r.width > 0 || !${HEAD(h)}.matches(':hover'))) {
          const x = r.left + r.width / 2, y = r.top + r.height / 2;
          return done({ x, y, w: r.width, top: hd.top, hx: hd.left + 20, hy: hd.top + hd.height / 2, hit: document.elementFromPoint(x, y)?.closest('.hgr')?.dataset.halfGrip ?? null });
        }
        if (performance.now() > end) return fail(new Error(${J(h)} + "'s head did not rest in 10 s: its tops " + tops.slice(-20).join(', ')));
        requestAnimationFrame(tick);
      };
      tick();
    })`);
    /** Hovers the head where it rests (its grip opens), then presses the grip's middle. */
    const press = async (h) => {
      await app.run(`${HEAD(h)}.scrollIntoView({ block: 'nearest' })`);
      let at = await still(h, false);
      let g;
      // A list that moved after the mouse came leaves it off the head, the grip shut: it goes where the head now rests.
      for (let i = 0; i < 5; i++) {
        await mouse(app, "mouseMoved", at.hx, at.hy);
        g = await still(h, true);
        if (g.top === at.top) break;
        at = g;
      }
      assert.ok(g.w > 0, `the grip of ${h} is there to press: ${J(g)}`);
      assert.equal(g.hit, h, `the press lands on ${h}'s grip, nothing over it: ${J(g)}`);
      await mouse(app, "mouseMoved", g.x, g.y);
      await mouse(app, "mousePressed", g.x, g.y, { button: "left", buttons: 1, clickCount: 1 });
      await sleep(30);
      return g;
    };
    const move = async (x, y) => (await mouse(app, "mouseMoved", x, y, { button: "left", buttons: 1 }), await sleep(40));
    const release = async (x, y) => (await mouse(app, "mouseReleased", x, y, { button: "left", buttons: 0, clickCount: 1 }), await sleep(60));
    const marks = `[...document.querySelectorAll('.col .hh.lift, .col .hh.dpa, .col .hh.dpb, .col .hh.hh-sh')].map((e) => e.dataset.half + ':' + e.className)`;
    /** Where the other head's place is from the dragged head's own (both unshifted), once lifted. */
    const travelOf = (h, o) => app.run(`${HEAD(o)}.getBoundingClientRect().top - (${HEAD(h)}.getBoundingClientRect().top - ${translateY(h)})`);
    /** `n` steps from `from` to `to` (both included past the first): the head's offset after each. */
    const drag = async (x, from, to, n = 12) => {
      const seen = [];
      for (let i = 1; i <= n; i++) {
        await move(x, from + ((to - from) * i) / n);
        seen.push(await app.run(translateY("outcomes")));
      }
      return seen;
    };

    step("a press and a 2px wobble lift nothing");
    let g = await press("outcomes");
    await move(g.x, g.y + 2);
    const wobble = await app.run(`({ lift: !!document.querySelector('.col .hh.lift'), open: [...document.querySelectorAll('.col .hh .hf')].map((b) => b.getAttribute('aria-expanded')), list: !!document.querySelector('ol#half-outcomes') })`);
    await release(g.x, g.y + 2);
    assert.equal(wobble.lift, false, `lifted under 4px (a press alone, or a click, lifts the head and folds both halves): ${J(wobble)}`);
    assert.ok(wobble.open.every((x) => x === "true") && wobble.list, `both halves stay open under 4px: ${J(wobble)}`);
    assert.deepEqual(await app.run(ORDER), before, "a click moves nothing");

    step("down: Outcomes past Discussions in 12 steps");
    await sleep(250);
    g = await press("outcomes");
    const lift1 = g.y + 6;
    await move(g.x, lift1);
    await app.until(`${HEAD("outcomes")}.classList.contains('lift')`, 2_000);
    const down = await travelOf("outcomes", "discussions");
    assert.ok(down > 0, `the other head's place is below: ${down}`);
    const seenDown = await drag(g.x, lift1, lift1 + down);
    const st = await app.run(`({ order: ${ORDER}, lift: ${HEAD("outcomes")}.classList.contains('lift'), dpa: ${HEAD("discussions")}.classList.contains('dpa'), dpb: ${HEAD("discussions")}.classList.contains('dpb'), sh: ${HEAD("discussions")}.classList.contains('hh-sh'), after: ${line("discussions", "::after")} })`);
    // Each step, exactly the pointer's travel since the lift (never snapped to a slot): k/12 of the way after step k.
    assert.ok(seenDown.every((y, k) => Math.abs(y - (down * (k + 1)) / seenDown.length) <= 1.5), `translateY follows the pointer down, step by step: ${J(seenDown.map((y) => +y.toFixed(1)))} for ${J(seenDown.map((_, k) => +((down * (k + 1)) / seenDown.length).toFixed(1)))}`);
    assert.ok(Math.abs(seenDown.at(-1) - down) <= 1.5, `the head reaches the other's place: ${seenDown.at(-1)} of ${down}`);
    assert.ok(st.lift && st.dpa && !st.dpb && st.sh, `past halfway the line is below Discussions, which slides up: ${J(st)}`);
    assert.ok(st.after.height >= 1.5 && st.after.painted && st.after.content !== "none", `the drop line is drawn: ${J(st.after)}`);
    assert.deepEqual(st.order, before, "no jump while dragging");
    await release(g.x, lift1 + down);
    await app.until(`${ORDER}.join() === 'discussions,outcomes'`, 5_000);
    assert.deepEqual(await app.run(marks), [], "the drag's marks gone");
    await away(app);
    const plusDown = await app.run(rect(PLUS));
    assert.ok(Math.abs(plusDown.right - restPlus.right) <= 0.5, `the +'s right edge stays: ${plusDown.right} vs ${restPlus.right}`);
    assert.ok(await settle(() => J(hubOrder(app, member)) === J(["discussions", "outcomes"])), `kept on the hub: ${J(hubOrder(app, member))}`);
    await reload(app, project);
    await app.until(`!!${HEAD("outcomes")} && !!${HEAD("discussions")}`, 15_000);
    assert.deepEqual(await app.run(ORDER), ["discussions", "outcomes"], "kept after a reload");

    step("up: Outcomes back above Discussions in 12 steps");
    g = await press("outcomes");
    const lift2 = g.y - 6;
    await move(g.x, lift2);
    await app.until(`${HEAD("outcomes")}.classList.contains('lift')`, 2_000);
    const up = await travelOf("outcomes", "discussions");
    assert.ok(up < 0, `the other head's place is above: ${up}`);
    const seenUp = await drag(g.x, lift2, lift2 + up);
    const st2 = await app.run(`({ lift: ${HEAD("outcomes")}.classList.contains('lift'), dpa: ${HEAD("discussions")}.classList.contains('dpa'), dpb: ${HEAD("discussions")}.classList.contains('dpb'), sh: ${HEAD("discussions")}.classList.contains('hh-sh'), before: ${line("discussions", "::before")} })`);
    assert.ok(seenUp.every((y, k) => Math.abs(y - (up * (k + 1)) / seenUp.length) <= 1.5), `translateY follows the pointer up, step by step: ${J(seenUp.map((y) => +y.toFixed(1)))} for ${J(seenUp.map((_, k) => +((up * (k + 1)) / seenUp.length).toFixed(1)))}`);
    assert.ok(Math.abs(seenUp.at(-1) - up) <= 1.5, `the head reaches the other's place: ${seenUp.at(-1)} of ${up}`);
    assert.ok(st2.lift && st2.dpb && !st2.dpa && st2.sh, `past halfway the line is above Discussions, which slides down: ${J(st2)}`);
    assert.ok(st2.before.height >= 1.5 && st2.before.painted && st2.before.content !== "none", `the drop line is drawn: ${J(st2.before)}`);
    await release(g.x, lift2 + up);
    await app.until(`${ORDER}.join() === 'outcomes,discussions'`, 5_000);
    assert.deepEqual(await app.run(marks), [], "the drag's marks gone");
    assert.ok(await settle(() => J(hubOrder(app, member)) === J(["outcomes", "discussions"])), `kept on the hub: ${J(hubOrder(app, member))}`);
    await reload(app, project);
    await app.until(`!!${HEAD("outcomes")} && !!${HEAD("discussions")}`, 15_000);
    assert.deepEqual(await app.run(ORDER), ["outcomes", "discussions"], "kept after a reload");

    step("Escape mid-drag puts it back");
    g = await press("outcomes");
    await move(g.x, g.y + 6);
    await app.until(`${HEAD("outcomes")}.classList.contains('lift')`, 2_000);
    const t3 = await travelOf("outcomes", "discussions");
    await drag(g.x, g.y + 6, g.y + 6 + t3, 6);
    assert.equal(await app.run(`${HEAD("outcomes")}.classList.contains('lift') && ${HEAD("discussions")}.classList.contains('dpa')`), true, "lifted, past halfway");
    await key(app, "Escape", "Escape", 27);
    await app.until(`!document.querySelector('.col .hh.lift, .col .hh.hh-sh, .col .hh.dpa, .col .hh.dpb')`, 2_000);
    await release(g.x, g.y + 6 + t3);
    await sleep(300);
    assert.deepEqual(await app.run(ORDER), ["outcomes", "discussions"], "Escape keeps the order");
    assert.deepEqual(hubOrder(app, member), ["outcomes", "discussions"], "nothing saved");
  } finally {
    await app.close();
  }
});

test("3: an outcome dragged past the next two: lifted, previewed, dropped, ranked on the hub and after a reload; Up moves it back one; Discussions' + never moves", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const open = () => rows(app.hub, "outcome").filter((o) => o.project === project && !o.parent && (o.state ?? "open") === "open");
    for (let i = open().length; i < 3; i++) assert.notEqual(cmd(app.hub, "outcome.create", { project, title: `Drag feel outcome ${i + 1}` })?.ok, false);
    assert.ok(open().length >= 3, `three open outcomes at least: ${open().length}`);
    await openProject(app);
    const LIST = `document.querySelector('.col ol#half-outcomes')`;
    const IDS = `[...document.querySelectorAll('.col ol#half-outcomes > li.og > .ogh')].map((b) => b.dataset.id)`;
    const RANKS = `[...document.querySelectorAll('.col ol#half-outcomes > li.og .og-n')].map((n) => n.textContent.trim())`;
    const LI = (id) => `document.querySelector('.col ol#half-outcomes > li.og > .ogh[data-id=${J(id)}]').closest('li.og')`;
    await app.until(`${IDS}.length >= 3`, 15_000);
    await away(app);
    const ids0 = await app.run(IDS);
    const [id0, id1, id2] = ids0;
    const restPlus = await app.run(rect(PLUS));
    const plusShift = async () => moved(restPlus, await app.run(rect(PLUS)));
    /** Ranked as the hub keeps them: by rank, then as made. */
    const hubRanked = () => {
      const by = new Map(open().map((o) => [o.id, o]));
      const cmp = (a, b) => {
        const ra = by.get(a)?.rank, rb = by.get(b)?.rank;
        if (ra !== rb) return ra === undefined || ra === null ? 1 : rb === undefined || rb === null ? -1 : ra < rb ? -1 : 1;
        return Number(by.get(a)?.created_rev ?? 0) - Number(by.get(b)?.created_rev ?? 0);
      };
      return [id0, id1, id2].sort(cmp);
    };
    // Each row's place now; the rows keep their places while their contents move in the preview.
    const slots = await app.run(`[...document.querySelectorAll('.col ol#half-outcomes > li.og')].slice(0, 3).map((li) => { const r = li.getBoundingClientRect(); return { x: r.left + r.width / 2, top: r.top, bottom: r.bottom, h: r.height }; })`);
    const x = slots[0].x;

    step("the mouse goes down on #1's row");
    const ogh = await app.run(rect(`${LI(id0)}.querySelector('.ogh')`));
    const px = ogh.left + ogh.width / 2, py = ogh.top + ogh.height / 2;
    await mouse(app, "mouseMoved", px, py);
    await sleep(150);
    await mouse(app, "mousePressed", px, py, { button: "left", buttons: 1, clickCount: 1 });
    // The drag starts on the row the mouse went down on, its data carried from event to event.
    await app.run(`(() => { window.__dt = new DataTransfer(); ${LI(id0)}.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, clientX: ${px}, clientY: ${py}, dataTransfer: window.__dt })); return true; })()`);
    await app.until(`${LIST}.classList.contains('dragging') && ${LI(id0)}.classList.contains('lift')`, 2_000);
    /** Sends a drag event to what is under the point: what it hit, and whether the page took it (`preventDefault`, a drop allowed). */
    const over = (cx, cy, type = "dragover") => app.run(`(() => { const t = document.elementFromPoint(${cx}, ${cy}); if (!t) return null; const ev = new DragEvent(${J(type)}, { bubbles: true, cancelable: true, clientX: ${cx}, clientY: ${cy}, dataTransfer: window.__dt }); const accepted = !t.dispatchEvent(ev); return { target: t.closest('li.og')?.querySelector('.ogh')?.dataset.id ?? t.tagName, accepted }; })()`);

    step("dragged step by step past #2 to the lower half of #3");
    const from = slots[0].top + slots[0].h / 2, to = slots[2].top + slots[2].h * 0.75;
    let most = 0;
    const hits = [];
    for (let i = 1; i <= 12; i++) {
      const cy = from + ((to - from) * i) / 12;
      await mouse(app, "mouseMoved", x, cy, { button: "left", buttons: 1 });
      const res = await over(x, cy);
      hits.push(res);
      assert.ok(res?.accepted === true, `dragover ${i} taken (preventDefault), so a drop there is allowed: ${J(res)}`);
      await sleep(30);
      most = Math.max(most, await plusShift());
    }
    const last = await over(x, to);
    assert.ok(last?.accepted === true, `the last dragover, where it is dropped, taken: ${J(last)}`);
    const targets = new Set(hits.map((r) => r?.target));
    assert.ok(targets.has(id1) && targets.has(id2), `dragged over #2 and #3: ${J(hits)}`);
    await sleep(60);
    const mid = await app.run(`({ ids: ${IDS}.slice(0, 3), dragging: ${LIST}.classList.contains('dragging'), lift: ${LI(id0)}.classList.contains('lift') })`);
    assert.ok(mid.dragging && mid.lift, `.ord.dragging and .og.lift while it moves: ${J(mid)}`);
    assert.deepEqual(mid.ids, [id1, id2, id0], "previewed in its new place while it moves");
    assert.ok(most <= 0.5, `Discussions' + moved ${most.toFixed(2)}px during the drag`);

    step("dropped there");
    const dropped = await over(x, to, "drop");
    assert.ok(dropped?.accepted === true, `the drop taken: ${J(dropped)}`);
    await app.run(`(() => { ${LI(id0)}.dispatchEvent(new DragEvent('dragend', { bubbles: true, dataTransfer: window.__dt })); delete window.__dt; return true; })()`);
    await mouse(app, "mouseReleased", x, to, { button: "left", buttons: 0, clickCount: 1 });
    await app.until(`${IDS}.slice(0, 3).join() === ${J([id1, id2, id0].join())} && !${LIST}.classList.contains('dragging') && !document.querySelector('.col ol#half-outcomes > li.og.lift')`, 5_000);
    assert.deepEqual((await app.run(RANKS)).slice(0, 3), ["#1", "#2", "#3"], "ranks drawn anew");
    assert.ok((await plusShift()) <= 0.5, `Discussions' + moved ${(await plusShift()).toFixed(2)}px after the drop`);
    assert.ok(await settle(() => J(hubRanked()) === J([id1, id2, id0])), `ranked on the hub: ${J(hubRanked())}`);
    await reload(app, project);
    await app.until(`${IDS}.length >= 3`, 15_000);
    assert.deepEqual((await app.run(IDS)).slice(0, 3), [id1, id2, id0], "kept after a reload");
    await away(app);
    assert.ok((await plusShift()) <= 0.5, `Discussions' + moved ${(await plusShift()).toFixed(2)}px after the reload`);

    step("Up on its handle: back one, the focus kept");
    await app.run(`${LI(id0)}.querySelector('.ogh').focus()`);
    await key(app, "ArrowUp", "ArrowUp", 38);
    await app.until(`${IDS}.slice(0, 3).join() === ${J([id1, id0, id2].join())}`, 5_000);
    await app.until(`document.activeElement?.matches('.ogh') && document.activeElement.dataset.id === ${J(id0)}`, 3_000);
    assert.ok(await settle(() => J(hubRanked()) === J([id1, id0, id2])), `ranked on the hub: ${J(hubRanked())}`);
    assert.ok((await plusShift()) <= 0.5, `Discussions' + moved ${(await plusShift()).toFixed(2)}px on the key's move`);
  } finally {
    await app.close();
  }
});
