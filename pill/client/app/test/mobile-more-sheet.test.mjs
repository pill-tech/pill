// The phone's More, the projects' row and a fold's head, as a finger meets them at 390x844 (waves/active #12987):
// - no sidebar foot; More carries the one dot while Health is not well (the demo's Home server is offline) and its name
//   says why; quiet, More has no count and its rows no signal;
// - More's list: its places, then Health with what is wrong, and the member;
// - Health opens in the same sheet: the focus goes to the trail's More, which gives it back to the Health row, the panel's words and the trail's
//   icon stand on the title's edge and its Fix is a 44px target inside the sheet;
// - closed from Health by Escape, or by the address changing under it, More opens on its list again;
// - the member row closes More and opens Settings;
// - the projects' row is one 44px line that scrolls across only, every icon whole inside it;
// - Settled's mark stands on the rows' edge (16px), as every row's words, and its name 20px in from it (36);
// - senders waiting and a failing Home routine while Health is not well: More's one mark, its count in the fault's colour
//   (never the Health dot beside it, Wave C), its name saying each; the sheet's Assistant row with its count and Routines
//   with the fault mark and "1 failed".

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const MORE = ".u-dock-b[data-tab=more]";
const SHEET = ".u-sheet-in:has(.u-more-l, .u-more-hp)";
const LIST = ".col section[aria-label=Discussions]";
/** Where an element's first words begin, on screen. */
const TEXT_LEFT = `((el) => { if (!el) return null; const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT); for (let t = w.nextNode(); t; t = w.nextNode()) { if (!t.textContent.trim()) continue; const g = document.createRange(); g.selectNodeContents(t); const b = g.getClientRects()[0]; if (b) return b.left; } return null; })`;
const box = (sel) => `(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; const r = e.getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height }; })()`;

async function escape(app) {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
}

async function openMore(app) {
  await app.until(`!!document.querySelector(${J(MORE)})`, 10_000);
  await app.run(`document.querySelector(${J(MORE)}).click()`);
  await app.until(`!!document.querySelector('.u-more .u-more-health') && !document.querySelector('.u-more .u-cr-a')`, 5_000);
  // At rest: the sheet's way in (it rises from the foot) has run.
  await app.run(`Promise.race([Promise.all(document.getAnimations().filter((a) => a.playState === 'running' && a.effect && a.effect.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 3000))]).then(() => true)`);
}

async function openHealth(app) {
  await app.run(`document.querySelector('.u-more .u-more-health').click()`);
  await app.until(`!!document.querySelector('.u-more .u-cr-a') && !!document.querySelector('.u-more .u-more-hp')`, 5_000);
}

/** Under the sheet's last thing (`cls`, in More's body): the body's own foot padding, the sheet's, and the gap from that
 * thing's foot to the sheet's (equal to the sheet's padding when the body adds none); `scrolls`: the body overflows. */
const TAIL = (cls) => `(() => {
  const sh = document.querySelector(${J(SHEET)}), b = sh.querySelector('.u-sheet-b'), last = sh.querySelector('.${cls}');
  return { bodyPad: getComputedStyle(b).paddingBottom, sheetPad: parseFloat(getComputedStyle(sh).paddingBottom), gap: sh.getBoundingClientRect().bottom - last.getBoundingClientRect().bottom, scrolls: b.scrollHeight > b.clientHeight + 1 };
})()`;

const sheetTitle = `document.querySelector(${J(SHEET)})?.querySelector('.u-sheet-h h2')?.textContent.trim() ?? null`;
const moreGone = `!document.querySelector('.u-more .u-more-b')`;

test("phone: More's dot and its Health, the member row, the projects' row and a fold's head", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    const project = app.world.projects[0];

    step("no sidebar foot; More carries the one dot, and its name says what is wrong");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('${MORE} > .u-dock-dot')`, 20_000);
    assert.equal(await app.run(`document.querySelectorAll('.app > .sft').length`), 0, "no sidebar foot on the phone");
    assert.equal(await app.run(`document.querySelectorAll('.u-dock-dot').length`), 1, "one dot, on More alone");
    const label = await app.run(`document.querySelector(${J(MORE)}).getAttribute('aria-label')`);
    assert.match(label, /^More, \S/, `More's name says the fault: ${label}`);
    assert.equal(await app.run(`document.querySelector('${MORE} > .u-dock-dot').getAttribute('aria-hidden')`), "true");
    // Quiet: nothing waits and no Home routine fails, so More has no count and its name no such words.
    assert.equal(await app.run(`document.querySelectorAll('${MORE} > .u-dock-n').length`), 0, "no count on More at zero");
    assert.doesNotMatch(label, /waiting|failed/, `More's name at zero: ${label}`);

    step("More: its places, the rule, Health with the fault, and the member on a tile");
    await openMore(app);
    assert.equal(await app.run(sheetTitle), "More");
    const list = await app.run(`[...document.querySelectorAll('.u-more .u-more-l:not(.u-more-foot) .u-more-b')].map((b) => b.textContent.trim())`);
    assert.deepEqual(list, ["Overview", "Assistant", "Routines", "Files", "Terminal", "Usage", "Views", "Settings"]);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.u-more .u-more-l:not(.u-more-foot) .u-more-b')].map((b) => [b.getAttribute('aria-label'), !!b.querySelector('.u-more-sig')])`), list.map(() => [null, false]), "no row says a signal at zero");
    const foot = await app.run(`(() => {
      const f = document.querySelector('.u-more .u-more-foot'), h = f.querySelector('.u-more-health'), w = f.querySelector('.u-more-who'), pic = w.querySelector('.u-more-pic');
      const cs = getComputedStyle(pic), sheet = getComputedStyle(document.querySelector(${J(SHEET)}));
      return { rule: getComputedStyle(f).borderTopWidth, health: h.querySelector('.u-more-v').textContent.trim(), bad: h.classList.contains('bad'), hLabel: h.getAttribute('aria-label'), who: w.getAttribute('aria-label'), tile: cs.backgroundColor, sheet: sheet.backgroundColor, size: [pic.getBoundingClientRect().width, pic.getBoundingClientRect().height], hh: h.getBoundingClientRect().height, wh: w.getBoundingClientRect().height };
    })()`);
    assert.equal(foot.rule, "1px", J(foot));
    assert.ok(foot.bad && /offline|not working|behind|answering|attention/i.test(foot.health), `Health says the fault: ${J(foot)}`);
    assert.match(foot.hLabel, /^Health, /);
    assert.match(foot.who, /, settings$/);
    assert.notEqual(foot.tile, foot.sheet, `the member's tile shows on the sheet: ${J(foot)}`);
    assert.deepEqual(foot.size.map(Math.round), [22, 22], J(foot));
    assert.ok(foot.hh >= 44 && foot.wh >= 44, `rows a finger's size: ${J(foot)}`);
    // The sheet ends on the member: the sheet's own foot room (max(12px, the home indicator)) is the gap under it, never
    // the body's 12px stacked on top of it as a second, empty band (#37948).
    const tail = await app.run(TAIL("u-more-who"));
    assert.equal(tail.bodyPad, "0px", `More's body adds no foot room of its own: ${J(tail)}`);
    assert.ok(Math.abs(tail.gap - tail.sheetPad) <= 1, `the member ends on the sheet's foot room alone: ${J(tail)}`);

    step("Health in the same sheet: focus on the trail's More, the trail and the panel's words on one edge, a 44px Fix inside the sheet");
    await openHealth(app);
    await app.until(`document.activeElement?.matches('.u-more .u-cr-a')`, 3_000);
    assert.equal(await app.run(sheetTitle), "Health");
    const g = await app.run(`(() => {
      const sh = document.querySelector(${J(SHEET)}).getBoundingClientRect();
      const T = ${TEXT_LEFT};
      const back = document.querySelector('.u-more .u-cr-a');
      const fix = document.querySelector('.u-more .u-more-hp .hs[aria-label=Machines] .hl.bad .hfx');
      const f = fix?.getBoundingClientRect();
      return {
        sheet: [sh.left, sh.right],
        title: T(document.querySelector(${J(SHEET)}).querySelector('.u-sheet-h h2')),
        back: back.getBoundingClientRect().left, backEnd: back.getBoundingClientRect().right, backH: back.getBoundingClientRect().height,
        heads: [...document.querySelectorAll('.u-more .u-more-hp .hs > h3')].map(T),
        // A row's name: its words where no mark leads them, else its mark (a harness's).
        names: [...document.querySelectorAll('.u-more .u-more-hp .hl > .n')].map((n) => (n.querySelector('.pg, svg') ? n.querySelector('.pg, svg').getBoundingClientRect().left : T(n))),
        fix: f ? { left: f.left, right: f.right, width: f.width, height: f.height } : null,
      };
    })()`);
    const edge = g.sheet[0] + 16;
    const at = J(g);
    assert.ok(Math.abs(g.back - edge) <= 1, `the trail on the 16px edge: ${at}`);
    assert.ok(g.title >= g.backEnd - 0.5 && g.title - g.backEnd <= 12, `the title right after it: ${at}`);
    assert.ok(g.backH >= 44, `the trail is a finger's size: ${at}`);
    for (const x of [...g.heads, ...g.names].filter((v) => v !== null)) assert.ok(Math.abs(x - edge) <= 1, `the panel's words on the trail's edge (${x}): ${at}`);
    assert.ok(g.fix && g.fix.width >= 44 && g.fix.height >= 44, `the Fix is 44px: ${at}`);
    assert.ok(g.fix.right <= g.sheet[1] - 16 + 0.5, `the Fix keeps 16px from the sheet's edge: ${at}`);
    // Health's last line, as More's member: the body adds no foot room under it, the sheet's own is the gap (#37948).
    // Scrolled to its end first, so the gap is measured whether or not Health overflows the sheet here.
    await app.run(`(() => { const b = document.querySelector(${J(SHEET)}).querySelector('.u-sheet-b'); b.scrollTop = b.scrollHeight; return true; })()`);
    await sleep(100);
    const htail = await app.run(TAIL("u-more-hp"));
    assert.equal(htail.bodyPad, "0px", `Health's body adds no foot room of its own: ${J(htail)}`);
    assert.ok(Math.abs(htail.gap - htail.sheetPad) <= 1, `Health ends on the sheet's foot room alone${htail.scrolls ? " (scrolled to its end)" : ""}: ${J(htail)}`);
    assert.equal(await app.run(`(() => { const b = document.querySelector('.u-more .u-more-hp .hsi'); return b ? getComputedStyle(b).backgroundColor !== getComputedStyle(document.querySelector(${J(SHEET)})).backgroundColor : null; })()`) ?? true, true, "Sign in again, where it shows, has its own fill");

    step("More in the trail gives the focus to the Health row");
    await app.run(`document.querySelector('.u-more .u-cr-a').click()`);
    await app.until(`document.activeElement?.matches('.u-more .u-more-health')`, 3_000);
    assert.equal(await app.run(sheetTitle), "More");

    step("closed from Health by Escape, More opens on its list");
    await openHealth(app);
    await escape(app);
    await app.until(moreGone, 3_000);
    await sleep(300);
    await openMore(app);
    assert.equal(await app.run(sheetTitle), "More");

    step("closed from Health by the address changing under it, More opens on its list");
    await openHealth(app);
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(moreGone, 3_000);
    await sleep(300);
    await openMore(app);
    assert.equal(await app.run(sheetTitle), "More");

    step("the member row closes More and opens Settings");
    await app.run(`document.querySelector('.u-more .u-more-who').click()`);
    await app.until(`${moreGone} && location.hash.startsWith('#/settings') && !!document.querySelector('.us-page')`, 10_000);

    step("the projects' row: one 44px line, across only, every icon whole");
    for (let i = 1; i <= 10; i++) cmd(app.hub, "project.create", { name: `Rail ${i}` });
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll('.app.phn.side > .rail > button').length >= 12`, 20_000);
    await sleep(300);
    const rail = await app.run(`(() => {
      const r = document.querySelector('.app.phn.side > .rail'), b = r.getBoundingClientRect(), cs = getComputedStyle(r);
      r.scrollTop = 20;
      const top = r.scrollTop;
      r.scrollLeft = 120;
      const left = r.scrollLeft;
      // Every icon drawn (Files is a row of Home's column on a phone, not a stop on the rail: never drawn there).
      const drawn = [...r.children].filter((x) => getComputedStyle(x).display !== 'none' && x.getBoundingClientRect().width > 0);
      const out = drawn.filter((x) => { const c = x.getBoundingClientRect(); return c.top < b.top - 0.5 || c.bottom > b.bottom + 0.5 || Math.round(c.height) !== 44; }).map((x) => x.getAttribute('aria-label'));
      r.scrollLeft = 0;
      return { ch: r.clientHeight, sh: r.scrollHeight, sw: r.scrollWidth, cw: r.clientWidth, oy: cs.overflowY, ox: cs.overflowX, ta: cs.touchAction, oby: cs.overscrollBehaviorY, top, left, out, n: drawn.length };
    })()`);
    const ra = J(rail);
    assert.equal(Math.round(rail.ch), 44, ra);
    assert.ok(rail.sh <= rail.ch + 1, `nothing to scroll up and down: ${ra}`);
    assert.equal(rail.oy, "hidden", ra);
    assert.equal(rail.ox, "auto", ra);
    assert.equal(rail.top, 0, `it never scrolls up and down: ${ra}`);
    assert.ok(rail.sw > rail.cw && rail.left > 0, `with many projects it scrolls across: ${ra}`);
    assert.deepEqual(rail.out, [], `every icon drawn whole inside the row, 44 tall: ${ra}`);
    assert.ok(rail.n >= 12, `the projects drawn: ${ra}`);
    assert.match(rail.ta, /pan-x/, ra);
    assert.equal(rail.oby, "none", ra);

    step("Settled's mark on the rows' edge, as every row's words, and its name 20px in from it");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const name = await app.until(`document.querySelector(${J(`${LIST} li.trw .row .one`)})?.textContent ?? false`, 20_000);
    const settle = rows(app.hub, "thread").find((t) => t.project === project && t.title === name);
    assert.ok(settle, `a discussion to settle: ${name}`);
    cmd(app.hub, "thread.archive", { thread: settle.id });
    await app.until(`!!document.querySelector('.col .tfl[aria-label=Settled] > .cl > .fh') && !!document.querySelector(${J(`${LIST} li.trw .row .one`)})`, 20_000);
    await sleep(300);
    const fold = await app.run(`(() => {
      const T = ${TEXT_LEFT};
      const fh = document.querySelector('.col .tfl[aria-label=Settled] > .cl > .fh');
      // The fold's mark (.fh-ic) leads its name on the rows' edge (E), the name 20px in from it (sidebar-ux.css).
      return { mark: fh.querySelector('.fh-ic')?.getBoundingClientRect().left ?? null, settled: T(fh), row: T(document.querySelector(${J(`${LIST} li.trw .row .one`)})), box: fh.getBoundingClientRect().left, h: fh.getBoundingClientRect().height, cl: fh.parentElement.getBoundingClientRect().height };
    })()`);
    const fa = J(fold);
    assert.ok(fold.mark !== null && Math.abs(fold.mark - fold.row) <= 1, `Settled's mark on the rows' edge: ${fa}`);
    assert.ok(Math.abs(fold.mark - 16) <= 1, `at 16: ${fa}`);
    assert.ok(Math.abs(fold.settled - (fold.row + 20)) <= 1, `its name 20px in from the rows' edge (36): ${fa}`);
    assert.ok(Math.abs(fold.box - 8) <= 1, `its box at 8: ${fa}`);
    assert.ok(fold.h >= 44 && Math.abs(fold.cl - fold.h) <= 1, `a row's height, the head as tall as its button: ${fa}`);

    step("More's signals: senders waiting and a failing Home routine on More (one mark: the count in the fault's colour) and on its rows");
    // A Home routine whose last run failed and is on: its thread removed, run now (it fails at dispatch, which turns it
    // off), then turned on again, as the sidebar marks only one that is on.
    const target = cmd(app.hub, "thread.create", { title: "Signal target", harness: "claude-code" }).result.output.row.id;
    const routine = cmd(app.hub, "routine.create", { scope: { kind: "workspace" }, name: "Nightly digest", when: { kind: "manual" }, does: { kind: "turn", text: "Go.", to: { kind: "thread", thread: target } } }).result.output.row.id;
    cmd(app.hub, "thread.remove", { thread: target });
    cmd(app.hub, "routine.run_now", { routine });
    for (let i = 0; i < 100 && !rows(app.hub, "run").some((r) => r.routine === routine && r.ended); i++) await sleep(200);
    assert.equal(rows(app.hub, "run").find((r) => r.routine === routine && r.ended)?.result, "failed", "the routine's run failed");
    cmd(app.hub, "routine.turn_on", { routine });
    await app.run(`__pill.assistant.fixture()`);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('${MORE} > .u-dock-n') && /routine failed/.test(document.querySelector(${J(MORE)}).getAttribute('aria-label'))`, 20_000);
    const sig = await app.run(`(() => {
      const m = document.querySelector(${J(MORE)}), n = m.querySelector('.u-dock-n'), d = m.querySelector('.u-dock-dot');
      const r = (e) => { const b = e.getBoundingClientRect(); return [b.left, b.right]; };
      const cs = getComputedStyle(n), probe = document.createElement('i');
      probe.style.color = 'var(--u-fault, var(--fault))';
      m.append(probe);
      const fault = getComputedStyle(probe).color;
      probe.remove();
      return { name: m.getAttribute('aria-label'), count: n.textContent.trim(), hidden: n.getAttribute('aria-hidden'), btn: r(m), n: r(n), dot: d ? r(d) : null, bad: n.classList.contains('bad'), fill: cs.backgroundColor, fault };
    })()`);
    const sa = J(sig);
    assert.match(sig.name, /^More, Assistant \d+ waiting for approval, 1 routine failed, \S/, `More's name says each, then Health's fault: ${sa}`);
    assert.ok(Number(sig.count) >= 2 && sig.hidden === "true", `one summed count, its words in the name: ${sa}`);
    // One mark on More while Health is not well: the count takes the fault's colour, never a dot over the same icon.
    assert.equal(sig.dot, null, `no Health dot beside the count: ${sa}`);
    assert.ok(sig.bad && sig.fill === sig.fault, `the count in the fault's colour: ${sa}`);
    assert.ok(sig.n[0] >= sig.btn[0] && sig.n[1] <= sig.btn[1], `the count inside More: ${sa}`);
    await openMore(app);
    const signalRows = await app.run(`Object.fromEntries([...document.querySelectorAll('.u-more .u-more-l:not(.u-more-foot) .u-more-b')].map((b) => { const g = b.querySelector('.u-more-sig'); return [b.querySelector(':scope > span:not(.u-more-sig)').textContent.trim(), { name: b.getAttribute('aria-label'), sig: g ? g.textContent.trim() : null, hidden: g ? g.getAttribute('aria-hidden') : null, fault: !!g?.querySelector('svg > use[href="#i-fault"]') }]; }))`);
    const ra2 = J(signalRows);
    assert.match(signalRows.Assistant.name ?? "", /^Assistant, \d+ waiting for approval$/, ra2);
    assert.ok(/^\d+$/.test(signalRows.Assistant.sig ?? "") && signalRows.Assistant.hidden === "true", ra2);
    assert.deepEqual(signalRows.Routines, { name: "Routines, 1 failed", sig: "1 failed", hidden: "true", fault: true }, ra2);
    for (const l of ["Overview", "Files", "Usage", "Views", "Settings"]) assert.equal(signalRows[l].sig, null, `${l} says nothing: ${ra2}`);
    await escape(app);
    await app.until(moreGone, 3_000);
    await app.run(`__pill.assistant.clear()`);
  } finally {
    await app.close();
  }
});
