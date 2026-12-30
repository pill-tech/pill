// An Agent-Managed server's pill short of room (design/exec-location.css, thread/ExecBadge.tsx): the integration's name
// steps out whole, then the server's label is cut short with an ellipsis, and the "Agent Managed" chip is never cut.
// Beside "Running 1 min" on an iPad held upright it had read "Hetzner Cloud  analytics-…  Agent Ma".
//
// Against a real hub: a thread on `web-prod-1` and one on a 43-letter server, at rest and running, in the thread's
// header at 1440, 834, 700 (the sidebar open) and 390, as the window narrows, as the sidebar opens and closes and beside
// a second pane; then a sub-agent's run, a task's row (hovered and open too) and a task's panel, over its widths. Beside
// a turn's time ("1 min", "3 h 24 min") the time steps out before the label is under 48px. Every measure is of the page
// as drawn. The composer's pill keeps its three parts.
//
// Pictures for the visual audit, Ink and Paper (and forced colors), when a folder is given:
//   EXEC_FIT_SHOTS=<dir> node --test test/exec-location-fit.test.mjs
// EXEC_FIT_DIST=<dir>: another build than `dist/` (one before the change fails here).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { attach, cmd, idIn, rows } from "./agent-managed-seed.mjs";
import { PHONE_MAX, openAppWithRoom } from "./browser.mjs";
import { HUB } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const SHOTS = process.env.EXEC_FIT_SHOTS ? resolve(process.env.EXEC_FIT_SHOTS) : "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const LONG = "analytics-warehouse-production-eu-central-1";
const SERVERS = {
  short: { integration: "hetzner-cloud", label: "web-prod-1", purpose: "Serve the storefront", host: "203.0.113.7", external: "4712", persistent: true, machine: "cx32", os: "Ubuntu 24.04" },
  long: { integration: "hetzner-cloud", label: LONG, purpose: "Hold the sales warehouse", host: "203.0.113.9", external: "4714", persistent: true, machine: "cx52", os: "Ubuntu 24.04" },
};
const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "narrow", width: 700, height: 1024, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const RUN = "run_fit1";
// A turn's time, minutes in and hours in; and the least of its label a line may show while the time stands beside it.
const TIMES = ["1 min", "3 h 24 min"];
const LEAST = 48;
// What fits is the same in either mode: both only for the pictures.
const MODES = SHOTS ? ["ink", "paper"] : ["ink"];

/** The page at a size, a pointer and a mode, the sidebar open (off the phone), waited on until it is up. */
async function view(app, v, mode, { forced = false } = {}) {
  if ((app.touch ?? false) !== v.finger) {
    await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    app.touch = v.finger;
  }
  await app.send("Emulation.setEmulatedMedia", {
    features: [
      ...["hover", "any-hover"].map((name) => ({ name, value: v.finger ? "none" : "hover" })),
      ...["pointer", "any-pointer"].map((name) => ({ name, value: v.finger ? "coarse" : "fine" })),
      { name: "prefers-color-scheme", value: mode === "ink" ? "dark" : "light" },
      { name: "forced-colors", value: forced ? "active" : "none" },
    ],
  });
  await size(app, v.width, v.height);
  await app.run(`(localStorage.setItem("pill.sidebar.collapsed.v1", "0"), true)`).catch(() => {});
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`document.fonts.ready.then(() => true)`);
}
const size = (app, width, height) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= PHONE_MAX });
const go = (app, project, screen) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
/** The sidebar folded or brought back as its shortcut does it (Ctrl+\\), out of the composer first. */
async function toggleSidebar(app) {
  await app.run(`(document.activeElement?.blur?.(), true)`);
  const key = { key: "\\", code: "Backslash", windowsVirtualKeyCode: 220, modifiers: 2 };
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...key });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...key });
}
const HEAD = `document.querySelector('.app .th:not([data-split-role=secondary]) > .thh')`;
async function openThread(app, project, thread, { running, run } = {}) {
  await go(app, project, { kind: "thread", id: thread.id, ...(run ? { run } : {}) });
  await app.until(run ? `!!document.querySelector('.thh.th-run #th-run-title')` : `document.querySelector('#th-title')?.textContent.includes(${J(thread.title)})`, 20_000);
  await app.until(`${HEAD}?.querySelector('.exw .exl-t')?.textContent === ${J(thread.label)}`, 20_000);
  if (running) await app.until(`/^\\d+ min$/.test(${HEAD}?.querySelector('.th-el')?.textContent.trim() ?? '')`, 90_000);
  await wait(250);
}

/**
 * A pill as drawn. `line`: the element whose width it may take up (its own parent's content), less what stands beside
 * it. `chip`: how far the chip's box runs past each box that clips it, up to the page (0 or less is whole). `name`:
 * whether the integration's name is seen, and whether any of it is cut or only part of it is seen.
 */
const FIT = (pill) => `(() => {
  const p = ${pill};
  if (!p) return null;
  const R = (e) => e.getBoundingClientRect(), r = (n) => Math.round(n * 100) / 100;
  const [ic, i, t, b] = ['.ic', '.exl-i', '.exl-t', '.exl-b'].map((s) => p.querySelector(s));
  let past = -Infinity;
  for (let e = b.parentElement; e && e !== document.body; e = e.parentElement) {
    if (getComputedStyle(e).overflowX === 'visible' || getComputedStyle(e).display === 'contents') continue;
    const c = R(e), x = R(b);
    past = Math.max(past, x.right - c.right, c.left - x.left, x.bottom - c.bottom, c.top - x.top);
  }
  past = Math.max(past, R(b).right - innerWidth, -R(b).left);
  const drawn = getComputedStyle(i).display !== 'none';
  const seen = drawn && R(i).top < R(p).bottom - 0.5 && R(i).bottom > R(p).top + 0.5;
  // The room it could have: from where it starts to the end of the line it stands on.
  const line = p.closest('.th-q, .v2, .ax, .tkcut'), box = p.closest('.exw') ?? p;
  const cap = parseFloat(getComputedStyle(p).maxWidth);
  const end = R(line).right;
  return {
    words: [i.textContent.trim(), t.textContent.trim(), b.textContent.trim()], label: p.getAttribute('aria-label'), title: p.getAttribute('title'),
    chip: { past: r(past), cut: b.scrollWidth > b.clientWidth, w: r(R(b).width), h: r(R(b).height), right: r(R(b).right), radius: parseFloat(getComputedStyle(b).borderTopLeftRadius) },
    name: { drawn, seen, w: r(R(i).width), cut: drawn && i.scrollWidth > i.clientWidth },
    server: { w: r(R(t).width), cut: t.scrollWidth > t.clientWidth, needs: t.scrollWidth, end: getComputedStyle(t).textOverflow },
    gaps: seen ? [r(R(i).left - R(ic).right), r(R(t).left - R(i).right), r(R(b).left - R(t).right)] : [r(R(t).left - R(ic).right), r(R(b).left - R(t).right)],
    room: r(end - R(box).left), cap: Number.isFinite(cap) && !/%/.test(getComputedStyle(p).maxWidth) ? cap : null, pill: { w: r(R(p).width), h: r(R(p).height) },
    level: r(Math.abs((R(ic).top + R(ic).bottom) / 2 - (R(b).top + R(b).bottom) / 2)),
    spill: document.documentElement.scrollWidth - innerWidth,
  };
})()`;
/** The composer's pill, where one is drawn: its parts and where each stands in it. */
const CHIP = `(() => {
  const c = [...document.querySelectorAll('.exl-chip')].find((e) => e.getClientRects().length);
  if (!c) return null;
  const parts = ['.ic', '.exl-i', '.exl-t', '.exl-b'].map((s) => c.querySelector(s)), at = c.getBoundingClientRect();
  const s = getComputedStyle(c);
  return { wrap: s.flexWrap, clip: s.overflowX, words: parts.slice(1).map((e) => e.textContent.trim()), w: at.width, h: at.height, parts: parts.map((e) => { const r = e.getBoundingClientRect(); return [r.left - at.left, r.top - at.top, r.width, r.height].map((n) => Math.round(n * 100) / 100); }) };
})()`;
const IN_HEAD = `${HEAD}?.querySelector('.exw .exl-am')`;

/**
 * A header's pill beside a turn's time reading `time`: the words put in its place and taken out again in one go, for what
 * fits is the stylesheet's to say. `time.whole`: none of it cut, nor under the pill. `pane`: the pane's width marks.
 */
const TIMED = (pill, time) => `(() => {
  const p = ${pill}, q = p?.closest('.th-q'), el = q?.querySelector('.th-el');
  if (!el) return null;
  const words = el.firstChild, was = words.data;
  words.data = ${J(time)};
  try {
    const f = ${FIT(pill)}, e = el.getBoundingClientRect(), l = q.getBoundingClientRect(), drawn = getComputedStyle(el).display !== 'none';
    const th = q.closest('.th');
    return { ...f, time: { drawn, whole: !drawn || (e.width > 0 && el.scrollWidth <= Math.ceil(e.width) && e.left >= l.left && e.right <= p.getBoundingClientRect().left) }, word: q.querySelector('.th-word').textContent.trim(), pane: th.getAttribute('data-pw'), paneW: Math.round(th.getBoundingClientRect().width * 100) / 100 };
  } finally {
    words.data = was;
  }
})()`;
/** The time whole or out; while it stands, the label whole or readable. `least`: readable whether it stands or not. */
function timed(f, at, thread, { drawn, least = true } = {}) {
  whole(f, at, thread);
  assert.equal(f.word, "Running", at);
  assert.ok(f.time.whole, `${at}: the time is whole or out: ${J(f)}`);
  if (least || f.time.drawn) assert.ok(!f.server.cut || f.server.w >= LEAST, `${at}: the label is readable: ${J(f)}`);
  if (drawn !== undefined) assert.equal(f.time.drawn, drawn, `${at}: the time ${drawn ? "stands" : "is out"}: ${J(f)}`);
}
/** What follows the pill in a task's panel: no comma, no hole after the chip, the time a gap on or on its own line. */
const BESIDE = (pill) => `(() => {
  const p = ${pill}, r = (n) => Math.round(n * 100) / 100;
  if (!p) return null;
  const b = p.querySelector('.exl-b').getBoundingClientRect(), cut = p.closest('.tkcut'), line = cut.parentElement, comma = cut.querySelector('.tk-cm');
  const g = document.createRange();
  g.selectNodeContents(line.querySelector(':scope > .tkkeep'));
  const t = g.getBoundingClientRect(), m = line.closest('.main').getBoundingClientRect();
  return { comma: comma ? comma.getClientRects().length > 0 : null, one: t.top < b.bottom && t.bottom > b.top, gap: r(t.left - b.right), start: r(t.left - line.getBoundingClientRect().left), hole: r(p.getBoundingClientRect().right - b.right), end: r(line.getBoundingClientRect().right - t.right), main: r(m.width) };
})()`;
function beside(b, at) {
  assert.ok(b, `${at}: the pill is drawn`);
  assert.equal(b.comma, false, `${at}: no comma after the chip: ${J(b)}`);
  assert.ok(Math.abs(b.hole) <= 1, `${at}: nothing empty after the chip: ${J(b)}`);
  assert.ok(b.one ? Math.abs(b.gap - 6) <= 1 : Math.abs(b.start) <= 1, `${at}: the time a gap from the chip, or at the start of its own line: ${J(b)}`);
  assert.ok(b.end >= -0.5, `${at}: the time is whole: ${J(b)}`);
}
/** The colour an element is seen on, its own fill over those behind it: [r, g, b]. */
const TONE = (el) => `(() => {
  const c = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true });
  const up = [];
  for (let e = ${el}; e; e = e.parentElement) up.unshift(e);
  for (const e of up) { c.fillStyle = getComputedStyle(e).backgroundColor; c.fillRect(0, 0, 1, 1); }
  return [...c.getImageData(0, 0, 1, 1).data].slice(0, 3);
})()`;

/** What holds wherever the pill stands, whatever its room. */
function whole(f, at, thread) {
  assert.ok(f, `${at}: the pill is drawn`);
  assert.deepEqual(f.words, ["Hetzner Cloud", thread.label, "Agent Managed"], at);
  for (const said of [f.label, f.title]) for (const w of f.words) assert.ok(said.includes(w), `${at}: its name and title say ${w}: ${said}`);
  assert.ok(f.chip.past <= 0.5 && !f.chip.cut, `${at}: the chip is whole: ${J(f)}`);
  assert.ok(f.chip.radius >= f.chip.h / 2, `${at}: the chip is a capsule: ${J(f.chip)}`);
  assert.ok(!f.name.seen || !f.name.cut, `${at}: the integration's name is whole or out: ${J(f)}`);
  assert.ok(!(f.name.seen && f.server.cut), `${at}: the name steps out before the label is cut: ${J(f)}`);
  assert.equal(f.server.end, "ellipsis", at);
  for (const g of f.gaps) assert.ok(Math.abs(g - 6) <= 0.5, `${at}: one gap between the parts, none doubled: ${J(f)}`);
  assert.ok(f.level <= 0.5, `${at}: the mark and the chip are level: ${J(f)}`);
  assert.ok(f.spill <= 1, `${at}: nothing past the screen: ${J(f)}`);
}
/** In a header, the name stands exactly where all of it fits (`nameW`: its width when seen), and never on a phone. */
function stands(f, at, nameW, width) {
  const all = 14 + 6 + nameW + 6 + f.server.needs + 6 + f.chip.w;
  // Within a pixel of just fitting, either is right.
  if (width > PHONE_MAX && Math.abs(all - f.room) <= 1) return;
  assert.equal(f.name.seen, width > PHONE_MAX && all < f.room, `${at}: the name where it fits (${all} in ${f.room}): ${J(f)}`);
  if (!f.name.seen) assert.equal(f.server.cut, all - nameW - 6 > f.room + 1, `${at}: the label whole where it fits: ${J(f)}`);
}

test("the Agent Managed chip is never cut: the integration's name steps out, then the server's label is cut short", { timeout: 900_000 }, async (t) => {
  const app = await openAppWithRoom({ hover: true, signal: t.signal, ...(process.env.EXEC_FIT_DIST ? { dist: resolve(process.env.EXEC_FIT_DIST) } : {}) });
  const kids = [];
  const measured = {};
  const step = (what) => console.log(`# ${what}`);
  const shoot = async (name) => {
    if (!SHOTS) return;
    await wait(300);
    await app.shot(join(SHOTS, `${name}.png`));
  };
  const must = (what, o) => (assert.notEqual(o?.ok, false, `${what}: ${J(o).slice(0, 600)}`), o);
  try {
    step("the seed: two servers, a thread on each, a task each has claimed and one that must run on the long one");
    const project = idIn(must("project", cmd(app.hub, "project.create", { name: "Storefront" })), "prj");
    const asker = idIn(must("asker", cmd(app.hub, "thread.create", { title: "Provision the servers", project, harness: "claude-code" })), "thr");
    must("connect", cmd(app.hub, "integration.connect", { integration_id: "hetzner-cloud" }));
    must("profile", cmd(app.hub, "integration.profile_add", { integration_id: "hetzner-cloud", name: "Work" }));
    assert.deepEqual(signInSeeded(HUB, app.hub).refused, []);
    const outcome = idIn(must("outcome", cmd(app.hub, "outcome.create", { project, title: "The storefront is live" })), "out");
    const threads = {};
    for (const [k, s] of Object.entries(SERVERS)) {
      const node = await attach(app, kids, asker, s);
      const title = k === "short" ? "Ship the storefront" : "Load the warehouse";
      const id = idIn(must(title, cmd(app.hub, "thread.create", { title, project, harness: "claude-code" })), "thr");
      must(`${title} runs there`, cmd(app.hub, "thread.set_target", { thread: id, target: `node:${node}` }, id));
      const task = `${title} by Friday`;
      const item = idIn(must(task, cmd(app.hub, "item.file", { project, outcome, title: task, closes_on: { kind: "manual" } })), "itm");
      must(`${task} claimed`, cmd(app.hub, "item.claim", { item, lease: 7_200_000 }, id));
      threads[k] = { id, title, node, label: s.label, kid: kids.at(-1), item, task };
    }
    // The name's width whole, as the pages draw it: read once, where everything fits.
    await view(app, VIEWS[0], "ink");
    await openThread(app, project, threads.short);
    const nameW = (await app.run(FIT(IN_HEAD))).name.w;
    assert.ok(nameW > 60 && nameW < 110, `the name's width: ${nameW}`);

    const heads = async (running) => {
      const state = running ? "running" : "rest";
      for (const v of VIEWS)
        for (const mode of MODES) {
          await view(app, v, mode);
          for (const [k, th] of Object.entries(threads)) {
            const at = `${v.name} ${mode} ${k} ${state}`;
            await openThread(app, project, th, { running });
            if (v.width > PHONE_MAX) assert.ok(await app.run(`document.querySelector('.app > .col').getBoundingClientRect().width > 150`), `${at}: the sidebar is open`);
            const f = await app.run(FIT(IN_HEAD));
            measured[at] = f;
            whole(f, at, th);
            stands(f, at, nameW, v.width);
            // The short name's line keeps all three on a desktop, and at rest on an upright iPad; there "Running 1 min"
            // takes the room the name had, and it steps out, the label whole.
            if (k === "short" && running && v.width === 834) assert.ok(!f.name.seen && !f.server.cut, `${at}: the name alone is out: ${J(f)}`);
            else if (k === "short" && v.width >= 834) assert.ok(f.name.seen && !f.server.cut, `${at}: all three whole: ${J(f)}`);
            // Beside the words at rest there may be room for the label; running, on an upright iPad, there is none for the name.
            if (k === "long" && v.width <= 834) assert.ok(!f.name.seen, `${at}: the name is out: ${J(f)}`);
            // On a phone the chip ends on the page's gutter, as the composer under it does.
            if (v.width <= PHONE_MAX) assert.ok(f.chip.right <= v.width - 16 + 0.5, `${at}: the chip keeps the gutter: ${J(f.chip)}`);
            if (running) for (const time of TIMES) {
              const g = await app.run(TIMED(IN_HEAD, time));
              measured[`${at}, ${time}`] = g;
              timed(g, `${at}, ${time}`, th, { drawn: v.name !== "narrow" });
            }
            const chip = await app.run(CHIP);
            measured[`composer ${at}`] = chip;
            if (chip) assert.deepEqual([chip.wrap, chip.clip, chip.words], ["nowrap", "visible", f.words], `${at}: the composer's pill keeps its three parts on one line`);
            await shoot(`${v.name}-${mode}-${k}-${state}`);
          }
        }
      if (running) {
        step("beside a turn's time, on an iPad mini's and an iPad's width and down the phones");
        for (const [width, height, drawn] of [[768, 1024, false], [744, 1133, false], [375, 812, true], [360, 780, true], [320, 568, false]]) {
          await view(app, { width, height, finger: true }, "ink");
          for (const th of Object.values(threads)) {
            await openThread(app, project, th, { running });
            for (const time of TIMES) {
              const g = await app.run(TIMED(IN_HEAD, time));
              const at = `${th.label} at ${width}, ${time}`;
              measured[at] = g;
              timed(g, at, th, { drawn });
            }
          }
        }
      }
      // One page, never loaded again: the window narrowed a step at a time, then the sidebar folded and brought back.
      step(`${state}: the window narrows, the sidebar opens and closes, a second pane opens`);
      await view(app, VIEWS[0], "ink");
      for (const th of Object.values(threads)) {
        await openThread(app, project, th, { running });
        const saw = new Set();
        for (let width = 1440; width >= 320; width -= width > 900 ? 60 : 13) {
          await size(app, width, 900);
          await wait(120);
          const f = await app.run(FIT(IN_HEAD));
          const at = `${th.label} ${state} at ${width}`;
          whole(f, at, th);
          stands(f, at, nameW, width);
          saw.add(f.name.seen ? "whole" : f.server.cut ? "cut" : "out");
          // Narrower than any thread is read at beside the sidebar, the label may be under 48px: with the time out first.
          if (running) for (const time of TIMES) timed(await app.run(TIMED(IN_HEAD, time)), `${at}, ${time}`, th, { least: false });
        }
        assert.ok(saw.has("whole") || th === threads.long, `${th.label}: ${J([...saw])}`);
        assert.ok(saw.has("out") || saw.has("cut"), `${th.label}: ${J([...saw])}`);
        // The sidebar folded away and brought back, live: the same line in the same window, more room and then less.
        await size(app, 834, 1194);
        const col = `(document.querySelector('.app > .col')?.getBoundingClientRect().width ?? 0)`;
        const rooms = [];
        for (const open of [true, false, true]) {
          if ((await app.run(`${col} > 150`)) !== open) await toggleSidebar(app);
          await app.until(`(${col} > 150) === ${open}`, 5_000);
          await wait(400);
          const f = await app.run(FIT(IN_HEAD));
          const at = `${th.label} ${state}, the sidebar ${open ? "open" : "folded"}`;
          whole(f, at, th);
          stands(f, at, nameW, 834);
          rooms.push(f.room);
        }
        assert.ok(rooms[1] > rooms[0] + 100 && Math.abs(rooms[2] - rooms[0]) <= 1, `the sidebar gives the line its room: ${J(rooms)}`);
        await size(app, 1440, 900);
      }
      await openThread(app, project, threads.long, { running });
      await app.until(`!!window.__pill?.split`, 5_000);
      await app.run(`(__pill.split.open(${J(threads.short.id)}, ${J(project)}), true)`);
      const second = `document.querySelector('.th.pane[data-split-role=secondary] > .thh .exw .exl-am')`;
      await app.until(`!!${second}`, 20_000);
      for (const width of [1440, 1280, 1200, 1120, 1060]) {
        await size(app, width, 900);
        await wait(300);
        for (const [th, pill] of [[threads.long, IN_HEAD], [threads.short, second]]) {
          const f = await app.run(FIT(pill));
          whole(f, `split ${width} ${state} ${th.label}`, th);
          stands(f, `split ${width} ${state} ${th.label}`, nameW, width);
          if (running) for (const time of TIMES) {
            const at = `split ${width} ${th.label}, ${time}`;
            measured[at] = await app.run(TIMED(pill, time));
            timed(measured[at], at, th, { drawn: width >= 1200 });
          }
        }
        if (width === 1200) await shoot(`split-ink-${state}`);
      }
      await app.run(`(__pill.split.close(), true)`);
      await size(app, 1440, 900);
    };

    step("the header at rest");
    await heads(false);

    step("both at work: a turn each, held open, a sub-agent's run in it");
    for (const th of Object.values(threads)) {
      must("sent", cmd(app.hub, "thread.send", { thread: th.id, text: "Carry on with it" }));
      const spawned = { kind: "unknown", name: "Agent", input: { description: "Check the tables", prompt: "Check every table.", subagent_type: "Explore" } };
      const steps = [
        { block: "s1", wait_ms: 50, entry: { kind: "text", text: "Checking the tables first." } },
        { block: "s2", wait_ms: 50, entry: { kind: "action", label: "Agent: Check the tables", state: "running", category: "agent", tool_id: "Agent", subagent: { id: RUN, task: "Check the tables", steps: 1, failed: 0, last: "Read schema.sql", state: "running" } }, detail: { tool: "unknown", input: spawned } },
      ];
      for (let i = 0; i < 150 && rows(app.hub, "thread").find((x) => x.id === th.id)?.state !== "running"; i++) await wait(200);
      th.kid.stdin.write(`${J({ id: 1, op: "play", thread: th.id, steps, hold_ms: 1_800_000 })}\n`);
    }
    step("a task's row and its panel");
    const panel = `document.querySelector('.main .itm.tkd')`;
    for (const v of VIEWS)
      for (const mode of MODES) {
        await view(app, v, mode);
        for (const th of Object.values(threads)) {
          const at = `${v.name} ${mode} ${th.label}`;
          await go(app, project, { kind: "outcome", id: outcome });
          const row = `[...document.querySelectorAll('.al li')].find((li) => li.querySelector('.l1')?.textContent.includes(${J(th.task)}))?.querySelector('.exl-c')`;
          await app.until(`${row}?.querySelector('.exl-t')?.textContent === ${J(th.label)}`, 25_000);
          await wait(200);
          const r = await app.run(FIT(row));
          measured[`row ${at}`] = r;
          whole(r, `row ${at}`, th);
          if (th === threads.long) await shoot(`task-row-${v.name}-${mode}`);
          await go(app, project, { kind: "outcome", id: outcome, item: th.item });
          const who = `${panel}?.querySelector('.tkwo .tkcut > .exl-am')`;
          await app.until(`${who}?.querySelector('.exl-t')?.textContent === ${J(th.label)}`, 25_000);
          await wait(200);
          const w = await app.run(FIT(who));
          measured[`panel ${at}`] = w;
          whole(w, `panel ${at}`, th);
          assert.ok(!w.name.seen, `panel ${at}: the integration's name is left out: ${J(w)}`);
          const b = await app.run(BESIDE(who));
          measured[`after ${at}`] = b;
          beside(b, `panel ${at}`);
          // However narrow the panel, the label still says which server: the time beside it takes its own line first.
          assert.ok(!w.server.cut || w.server.w >= LEAST, `panel ${at}: the label is readable: ${J(w)}`);
          await shoot(`task-panel-${v.name}-${mode}-${th === threads.long ? "long" : "short"}`);
          // The value of a field of its own ("Runs on", a task no thread has claimed). No task can be sent to such a
          // server before a thread takes it (it has no place), so the pill just drawn is stood in a field of this panel.
          await app.run(`(() => {
            const field = [...${panel}.querySelectorAll('.tkfd')].find((f) => f.querySelector('.fv > .v2'));
            const copy = field.cloneNode(true);
            copy.querySelector('dt').textContent = 'Runs on';
            copy.querySelector('.v2').replaceChildren(${who}.cloneNode(true));
            copy.dataset.copy = '';
            field.after(copy);
            return true;
          })()`);
          const f = await app.run(FIT(`${panel}?.querySelector('[data-copy] .v2 > .exl-am')`));
          measured[`field ${at}`] = f;
          whole(f, `field ${at}`, th);
        }
      }

    step("the panel over its widths: no comma, no hole");
    await view(app, VIEWS[0], "ink");
    const pillIn = `${panel}?.querySelector('.tkwo .tkcut > .exl-am')`;
    for (const th of Object.values(threads)) {
      await go(app, project, { kind: "outcome", id: outcome, item: th.item });
      await app.until(`${pillIn}?.querySelector('.exl-t')?.textContent === ${J(th.label)}`, 25_000);
      const seen = [];
      for (let width = 1700; width >= 610; width -= width > 1200 ? 50 : 15) {
        await size(app, width, 900);
        await wait(100);
        const at = `panel of ${th.label} at ${width}`;
        const f = await app.run(FIT(pillIn));
        whole(f, at, th);
        assert.ok(!f.server.cut || f.server.w >= LEAST, `${at}: the label is readable: ${J(f)}`);
        const b = await app.run(BESIDE(pillIn));
        beside(b, at);
        seen.push(b);
      }
      measured[`panel widths ${th.label}`] = seen;
      assert.ok(seen.at(-1).main <= 340 && seen[0].main >= 1280, `the panes measured: ${seen[0].main} to ${seen.at(-1).main}`);
      assert.ok(seen.some((b) => b.one), `${th.label}: the time beside the chip somewhere`);
      // Any other place keeps its comma: the same line, its pill an ordinary one.
      const comma = await app.run(`(() => {
        const line = ${pillIn}.closest('.tks'), copy = line.cloneNode(true);
        copy.querySelector('.exl-am').classList.remove('exl-am');
        line.after(copy);
        const c = copy.querySelector('.tk-cm'), said = { words: c.textContent, drawn: c.getClientRects().length > 0 };
        copy.remove();
        return said;
      })()`);
      assert.ok(comma.drawn && comma.words.trim() === ",", `another place's comma: ${J(comma)}`);
    }

    step("a task's row hovered and open, and who works on it hovered: the chip told from the row");
    const hover = async (el) => {
      const p = await app.run(`(() => { const r = ${el}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...p });
      await wait(350);
    };
    const away = () => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
    for (const mode of ["ink", "paper"]) {
      await view(app, VIEWS[0], mode);
      await go(app, project, { kind: "outcome", id: outcome });
      const row = (th) => `[...document.querySelectorAll('.al li')].find((li) => li.querySelector('.l1')?.textContent.includes(${J(th.task)}))?.querySelector('.ar.ot')`;
      const told = async (what, el) => {
        const [under, chip] = [await app.run(TONE(el)), await app.run(TONE(`${el}.querySelector('.exl-b')`))];
        const page = await app.run(TONE(`${el}.closest('.main')`));
        measured[`${what} ${mode}`] = { page, row: under, chip };
        assert.ok(under.some((c, i) => c !== page[i]), `${what} ${mode}: the row is filled: ${J({ page, under })}`);
        assert.ok(under.some((c, i) => Math.abs(c - chip[i]) >= 6), `${what} ${mode}: the chip steps past the row: ${J({ under, chip })}`);
      };
      await app.until(`${row(threads.long)}?.querySelector('.exl-b')?.getClientRects().length > 0`, 25_000);
      await hover(row(threads.long));
      await told("row hovered", row(threads.long));
      await shoot(`task-row-hovered-${mode}`);
      await away();
      await go(app, project, { kind: "outcome", id: outcome, item: threads.long.item });
      await app.until(`${row(threads.long)}?.getAttribute('aria-current') === 'true' && ${row(threads.long)}.getClientRects().length > 0`, 25_000);
      await app.until(`${pillIn}?.querySelector('.exl-t')?.textContent === ${J(threads.long.label)}`, 25_000);
      await wait(350);
      await told("row open", row(threads.long));
      await shoot(`task-row-open-${mode}`);
      const works = `${pillIn}.closest('.u-row')`;
      await hover(works);
      await told("who works on it, hovered", works);
      await away();
    }

    await view(app, VIEWS[0], "ink");
    await openThread(app, project, threads.long, { running: true });
    await heads(true);

    step("a sub-agent's run: the same line under its own title");
    for (const v of VIEWS)
      for (const mode of MODES) {
        await view(app, v, mode);
        for (const [k, th] of Object.entries(threads)) {
          await go(app, project, { kind: "thread", id: th.id });
          await app.until(`!!document.querySelector('.th .mc[data-kind=subagent]')`, 20_000);
          await openThread(app, project, th, { run: RUN });
          const f = await app.run(FIT(IN_HEAD));
          measured[`run ${v.name} ${mode} ${k}`] = f;
          whole(f, `run ${v.name} ${mode} ${k}`, th);
          stands(f, `run ${v.name} ${mode} ${k}`, nameW, v.width);
          if (k === "long") await shoot(`run-${v.name}-${mode}`);
        }
      }

    step("forced colors: the chip still whole, its edge a line inside it");
    for (const mode of ["ink", "paper"]) {
      await view(app, VIEWS[1], mode, { forced: true });
      await openThread(app, project, threads.long, { running: true });
      whole(await app.run(FIT(IN_HEAD)), `forced ${mode}`, threads.long);
      const edge = await app.run(`(() => { const s = getComputedStyle(${IN_HEAD}.querySelector('.exl-b')); return [s.outlineStyle, s.outlineWidth, s.outlineOffset]; })()`);
      assert.deepEqual(edge, ["solid", "1px", "-1px"], `forced ${mode}: the chip has an edge`);
      await shoot(`contrast-tablet-${mode}-long-running`);
    }
  } catch (e) {
    await shoot("failed").catch(() => {});
    throw e;
  } finally {
    if (SHOTS) writeFileSync(join(SHOTS, "measured.json"), J(measured, null, 1));
    for (const k of kids) k.kill("SIGTERM");
    await app.close();
  }
});
