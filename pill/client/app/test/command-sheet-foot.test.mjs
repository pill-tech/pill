// The command sheet (thread/JobSheet.tsx) says how its command ended, why, and offers Copy as it opens, however much was
// printed: the output gives way to them inside the sheet (design/thread-unified.css, `.job-sheet`), never the other way
// round. In a real browser against a real hub, at a computer's 1440x900 with a mouse, an iPad's 834x1194 and a phone's
// 390x844 with a finger: a long output, done and failed; a command of several lines over it; one far longer than its
// well, and one so long it is cut to "Show all"; one line of output, which stays snug, and none; a small phone; High
// Contrast; an output growing under the reader; and a window with no height to share.
// The stand-in node prints a job's lines for `stand-in:stream <parts>` (crates/sync/examples/stand_in_node.rs), and ends
// it done: a failure is that job's row said failed on the page (as mac-layer.mjs stands a machine in), its output real.
// `SHOTS_DIR=<folder>`: each state's picture is saved there, Dark and Light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { cmd, openAppWithRoom, rows } from "./browser.mjs";
import { forcedColors } from "./ring.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const SHOTS = process.env.SHOTS_DIR ? resolve(process.env.SHOTS_DIR) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** What the hub says of a command its machine cut short (`job_stopped_reason`, crates/proto/src/wire.rs), long enough to wrap. */
const WHY = "The machine stopped while the command was running: restarting to finish an update to version 1.0.4, which could not wait any longer for the commands still running on it to end";
/** 49 lines, in 3 s. */
const LONG = "stand-in:stream 12";
const LINES = [LONG, "--workspace --release", "--exclude pill-desktop", "--features voice,vaults", "--test-threads 8", "--no-fail-fast"];
/** A command of `n` lines. */
const long = (n) => [LONG, ...Array.from({ length: n - 1 }, (_, i) => `--exclude pill-crate-${i + 1}`)].join(" \\\n  ");
const STATES = [
  { name: "long-done", command: LONG },
  { name: "long-failed", command: LONG, why: WHY },
  { name: "wrapped-failed", command: LINES.join(" \\\n  "), why: WHY },
  { name: "short-done", command: "stand-in:stream 1" },
  { name: "huge-command-failed", command: long(20), why: WHY, past: true },
  { name: "cut-command-failed", command: long(40), why: WHY, past: true, cut: true },
  { name: "empty-done", command: "stand-in:stream 0" },
];
/** Phones of less height than the one above: the command gives the output room. */
const SMALL = [{ width: 375, height: 667 }, { width: 360, height: 640 }];
/** Long enough to be opened while it is short, and to outgrow the sheet as it is watched. */
const GROWING = "stand-in:stream 30";

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];

/** The window as it stands, saved under `name` where pictures are asked for. */
async function picture(app, name) {
  if (!SHOTS) return;
  const g = await app.send("Page.captureScreenshot", { format: "webp", quality: 90 });
  writeFileSync(join(SHOTS, `${name}.webp`), Buffer.from(g.data, "base64"));
}

/** The Studio server takes a Cobalt thread's commands unasked. */
function allow(app, project) {
  const { studio } = app.world.remote;
  cmd(app.hub, "node.remote_commands_configure", { node: studio, enabled: true });
  cmd(app.hub, "rule.add", { scope: { kind: "project", project }, text: "Run remote commands on Studio server without asking", kind: { kind: "standing", standing: { gate: `job.remote:${studio}:${project}` } } });
}

/** `command` run in a folder of the Studio server from the seat of a thread of its own, on the Home server; its thread and job. */
async function start(app, project, title, command) {
  const { studio, home } = app.world.remote;
  const place = rows(app.hub, "place").find((p) => p.node === home)?.id;
  assert.ok(place, "the Home server's place");
  cmd(app.hub, "thread.create", { project, title, harness: "claude-code", place });
  let thread, job;
  for (let i = 0; i < 100 && !thread; i++) (thread = rows(app.hub, "thread").find((r) => r.project === project && r.title === title)?.id) || (await sleep(200));
  assert.ok(thread, `${title}: its thread`);
  const ran = execFileSync(HUB, ["cmd", "job.start", J({ thread, command, node: studio, folder: "~/code/cobalt" }), "--as-thread-id", thread, "--data", app.hub]).toString();
  for (let i = 0; i < 100 && !job; i++) (job = rows(app.hub, "job").find((r) => r.thread === thread)?.id) || (await sleep(200));
  assert.ok(job, `${title}: its command: ${ran.slice(0, 300)}`);
  return { thread, job };
}
async function ended(app, job) {
  for (let i = 0; i < 150; i++) {
    if (rows(app.hub, "job").find((r) => r.id === job)?.state === "done") return;
    await sleep(200);
  }
  assert.fail(`${job} did not end`);
}

/** From now on, on this page, each job of `why` failed for its reason. */
const failing = (app, why) =>
  app.run(`(() => {
    const p = __pill.the(), why = ${J(why)}, row0 = p.row.bind(p), watch0 = p.watchRow.bind(p);
    const said = (kind, key, r) => (kind === 'job' && r && why[key] ? { ...r, state: 'failed', exit_code: null, log: why[key] } : r);
    p.row = (kind, key) => said(kind, key, row0(kind, key));
    p.watchRow = (kind, key, fn) => watch0(kind, key, (r, ...rest) => fn(said(kind, key, r), ...rest));
    return true;
  })()`);

async function load(app, d, mode, why) {
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && __pill.whole !== false && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
  await screen(app, d);
  if (d.finger) assert.equal(await app.run(`matchMedia('(any-hover: none) and (pointer: coarse)').matches`), true, "a touch screen");
  await failing(app, why);
}
async function screen(app, d, { width = d.width, height = d.height } = {}) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: d.width <= 600 });
  if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
}

/** The job's sheet, opened from its line in the thread or in Lineage, as it stands once it is in place. */
async function openSheet(app, project, { thread, job }, { empty = false } = {}) {
  await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } }), true)`);
  await app.until(
    `(() => {
      const b = document.querySelector('.th .msgs .bgl[data-k*="${job}"] .act-b') || document.querySelector('li.lnr[data-key="job:${job}"] .lnr-b');
      if (b) { b.click(); return true; }
      const l = document.querySelector('button.lnc');
      if (l && l.getAttribute('aria-pressed') !== 'true') l.click();
      return false;
    })()`,
    20_000,
  );
  await app.until(`!!document.querySelector('.job-sheet .jos .jst')?.textContent.trim() && !!document.querySelector(${J(empty ? ".job-sheet .jos:first-child" : ".job-sheet .jop + .jos .joa > .ib")})`, 15_000);
  await settled(app);
}
const settled = (app) => app.until(`document.querySelector('.job-sheet').getAnimations().every((a) => a.playState !== 'running')`, 5_000).then(() => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`));
async function close(app) {
  await app.run(`(document.querySelector('.job-sheet .u-sheet-x').click(), true)`);
  await app.until(`!document.querySelector('.job-sheet')`, 10_000);
}

/** Where the sheet's parts stand, and whether a press on Copy, the state or the reason lands on it. */
const measure = (app) =>
  app.run(`(() => {
    const q = (s) => document.querySelector('.job-sheet ' + s), box = (e) => { const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, h: r.height }; };
    const hit = (e) => { if (!e) return null; const r = (e.firstChild?.nodeType === 3 ? (() => { const g = document.createRange(); g.selectNodeContents(e); return g; })() : e).getClientRects(); return [r[0], r[r.length - 1]].every((r) => { const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return !!at && (e === at || e.contains(at)); }); };
    const b = q('.u-sheet-b'), out = q('.jop'), code = q('.u-code-b'), foot = q('.jos'), why = q('.jos > .q');
    return {
      sheet: box(document.querySelector('.job-sheet')), body: box(b), scrolled: b.scrollTop, over: b.scrollHeight - b.clientHeight, pad: parseFloat(getComputedStyle(b).paddingBottom),
      out: out && { ...box(out), over: out.scrollHeight - out.clientHeight, gap: out.scrollHeight - out.clientHeight - out.scrollTop }, foot: box(foot),
      command: { ...box(code), over: code.scrollHeight - code.clientHeight, lines: (code.clientHeight - parseFloat(getComputedStyle(code).paddingTop)) / parseFloat(getComputedStyle(code.querySelector('pre')).lineHeight) },
      state: q('.jst').textContent.trim(), why: why && why.textContent, lines: why ? Math.round((why.getBoundingClientRect().height - 7) / parseFloat(getComputedStyle(why).lineHeight)) : 0,
      hits: { state: hit(q('.jst')), why: hit(why), copy: hit(q('.joa > .ib')) }, wide: b.scrollWidth - b.clientWidth,
    };
  })()`);

/** The foot whole inside what the sheet's body shows, its words and Copy there to be read and pressed. It comes up 1px over the output, so no seam shows between them. */
function footShows(m, what) {
  const said = `${what}: ${J(m)}`;
  assert.ok(m.foot.top >= m.body.top && m.foot.bottom <= m.body.bottom + 0.5, `its foot is in sight, ${said}`);
  assert.ok(m.hits.state && m.hits.copy && m.hits.why !== false, `its state, its reason and Copy are what is there, ${said}`);
  assert.ok(Math.abs(m.out.bottom - m.foot.top - 1) < 0.1, `it stands on the output, ${said}`);
  assert.ok(m.out.gap <= 1, `the output is at its end, ${said}`);
  assert.ok(m.wide <= 0, `nothing runs past the side, ${said}`);
}

/** A command past its well ends on half a line, so it reads as going on. */
const halfLine = (m, what) => assert.ok(m.command.over > 0 && Math.abs((m.command.lines % 1) - 0.5) < 0.05, `the command is cut at half a line, ${what}: ${J(m)}`);
const nothingToScroll = (m, what) => assert.ok(m.scrolled === 0 && m.over <= 0, `the sheet itself has nothing to scroll, ${what}: ${J(m)}`);
const scrollToEnd = (app) => app.run(`(() => { const b = document.querySelector('.job-sheet .u-sheet-b'); b.scrollTop = b.scrollHeight; return true; })()`);

/** A press on "Show all" opens the command whole, the sheet scrolls to its foot, and "Show less" puts it all back. */
async function showAll(app, before, shot) {
  const press = (to) => app.run(`(document.querySelector('.job-sheet .u-code-more [aria-expanded="${!to}"]').click(), true)`).then(() => app.until(`!!document.querySelector('.job-sheet .u-code-more [aria-expanded="${to}"]')`, 5_000)).then(() => settled(app));
  await press(true);
  await picture(app, `${shot}-shown-all`);
  const all = await measure(app);
  assert.ok(all.command.over <= 0 && all.command.lines >= 40, `Show all: every line is on show: ${J(all)}`);
  assert.ok(all.over > 0 && all.out.h >= 76, `Show all: the body scrolls, the output is not crushed: ${J(all)}`);
  await scrollToEnd(app);
  footShows(await measure(app), "Show all, scrolled down");
  await press(false);
  const less = await measure(app);
  footShows(less, "Show less");
  nothingToScroll(less, "Show less");
  assert.ok(Math.abs(less.command.h - before.command.h) < 0.5 && Math.abs(less.out.h - before.out.h) < 0.5, `Show less: as it was: ${J([before, less])}`);
}

for (const d of DEVICES) {
  test(`a command's sheet shows how it ended, why and Copy as it opens (${d.name} ${d.width}x${d.height})`, { timeout: 600_000 }, async (t) => {
    const app = await openAppWithRoom({ width: d.width, height: d.height, hover: !d.finger, remoteCommands: true, signal: t.signal });
    try {
      const project = app.world.remote.cobalt;
      allow(app, project);
      const jobs = {};
      for (const s of STATES) jobs[s.name] = await start(app, project, `Sheet ${s.name}`, s.command);
      for (const s of STATES) await ended(app, jobs[s.name].job);
      const why = Object.fromEntries(STATES.filter((s) => s.why).map((s) => [jobs[s.name].job, s.why]));

      for (const mode of SHOTS ? ["paper", "ink"] : ["ink"]) {
        await load(app, d, mode, why);
        for (const s of STATES) {
          const empty = s.name === "empty-done", shot = `${d.name}-${mode === "ink" ? "dark" : "light"}-${s.name}`;
          await openSheet(app, project, jobs[s.name], { empty });
          await picture(app, shot);
          const m = await measure(app);
          console.log(`${d.name} ${mode} ${s.name}: ${J(m)}`);
          nothingToScroll(m, s.name);
          if (empty) {
            assert.ok(!m.out && m.hits.state && m.foot.bottom <= m.body.bottom + 0.5 && Math.abs(m.body.bottom - m.foot.bottom - m.pad) < 1, `no output: its foot alone, snug: ${J(m)}`);
            await close(app);
            continue;
          }
          footShows(m, s.name);
          assert.equal(m.state, s.why ? "Failed" : "Exit 0");
          assert.equal(m.why, s.why ?? null);
          if (s.why) assert.ok(m.lines >= 2, `the reason wraps: ${J(m)}`);
          if (s.name === "short-done") {
            // One line, its 14px of room, and nothing under the foot but the body's own.
            assert.ok(m.out.over <= 0 && m.out.h <= 40, `one line of output is as tall as it is: ${J(m)}`);
            assert.ok(Math.abs(m.body.bottom - m.foot.bottom - m.pad) < 1, `no empty room under it: ${J(m)}`);
          } else {
            assert.ok(m.out.over > 100, `a long output scrolls in its own box, ${s.name}: ${J(m)}`);
            assert.ok(m.out.h >= 76, `and keeps room to be read, ${s.name}: ${J(m)}`);
          }
          assert.equal(m.command.over > 0, !!s.past, `only a command past its well scrolls in it, ${s.name}: ${J(m)}`);
          if (s.past) halfLine(m, s.name);
          if (s.cut) await showAll(app, m, shot);
          await close(app);
        }
        for (const small of d.name === "phone" ? SMALL : []) {
          const what = `${small.width}x${small.height}`;
          await screen(app, d, small);
          await openSheet(app, project, jobs["wrapped-failed"]);
          await picture(app, `${d.name}-${what}-${mode === "ink" ? "dark" : "light"}-wrapped-failed`);
          const m = await measure(app);
          console.log(`${what} ${mode}: ${J(m)}`);
          footShows(m, what);
          nothingToScroll(m, what);
          halfLine(m, what);
          assert.ok(m.lines >= 3 && m.out.over > 100 && m.out.h >= 76, `the output keeps room to be read, ${what}: ${J(m)}`);
          await close(app);
        }
        await screen(app, d);
      }

      // High Contrast: one edge round the output and its foot, a line between them, whole at the scrollbar's corner, and
      // the same while the output has the keyboard (Tab puts it there, as a reader's would).
      await openSheet(app, project, jobs["long-failed"]);
      await forcedColors(app, true);
      // Its borders take a few pixels of the output's: held at its end again in the next frame.
      await settled(app);
      const edges = () => app.run(`['.jop', '.jos'].map((s) => { const c = getComputedStyle(document.querySelector('.job-sheet ' + s)); return ['Top', 'Right', 'Bottom', 'Left'].map((k) => c['border' + k + 'Width']).join(' ') + (s === '.jop' ? [' outline', c.outlineStyle, c.outlineWidth, c.outlineOffset, c.clipPath.startsWith('inset(0px round ')].join(' ') : ''); })`);
      const whole = ["1px 1px 0px 1px outline solid 1px -1px true", "1px 1px 1px 1px"];
      footShows(await measure(app), "High Contrast");
      await picture(app, `${d.name}-high-contrast-long-failed`);
      assert.deepEqual(await edges(), whole);
      const focused = `document.activeElement?.matches('.job-sheet .jop:focus-visible')`;
      for (let i = 0; i < 12 && !(await app.run(focused)); i++) for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
      assert.equal(await app.run(focused), true, "Tab reaches the output");
      await picture(app, `${d.name}-high-contrast-focused-long-failed`);
      assert.deepEqual(await edges(), whole, "with the keyboard on it");
      await forcedColors(app, false);

      // No height to share (a phone on its side, a window pulled short): the output keeps a few lines and the body scrolls
      // to its foot, whole, with the room it has under it.
      const low = d.name === "phone" ? { width: 844, height: 390 } : { width: d.width, height: 400 };
      await screen(app, d, low);
      await sleep(300);
      await settled(app);
      const m = await measure(app);
      assert.ok(m.out.h >= 76 && m.over > 0, `a short window: the output is not crushed, the body scrolls: ${J(m)}`);
      await scrollToEnd(app);
      const end = await measure(app);
      await picture(app, `${d.name}-short-window-scrolled`);
      footShows(end, "a short window, scrolled down");
      assert.ok(Math.abs(end.body.bottom - end.foot.bottom - end.pad) < 1, `with the body's room under it: ${J(end)}`);
      await screen(app, d);
      await close(app);

      // Opened while it runs: its foot in sight and its end followed throughout, as ever more of it is there to scroll (its
      // height says nothing: on a slow machine it may fill the sheet before the first look).
      const running = await start(app, project, "Sheet growing", GROWING);
      await openSheet(app, project, running);
      const seen = [];
      for (const until = Date.now() + 30_000; Date.now() < until; ) {
        const drawn = () => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`).then(() => measure(app));
        let now = await drawn();
        // A piece that came between the frame and the look is put at the end in the next one: only one that stays is off.
        if (now.out.gap > 2) now = await drawn();
        seen.push(now);
        if (now.state === "Exit 0") break;
        await sleep(150);
      }
      const off = seen.filter((s) => s.foot.bottom > s.body.bottom + 0.5 || s.over > 0 || s.out.gap > 2);
      assert.deepEqual(off.slice(0, 3), [], `${off.length} of ${seen.length} looks off as it grows`);
      assert.ok(seen.length > 5 && seen.at(-1).state === "Exit 0" && seen.at(-1).out.over > seen[0].out.over + 100, `it grew past the sheet: ${J([seen[0], seen.at(-1)])}`);
    } finally {
      await app.close();
    }
  });
}
