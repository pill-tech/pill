// What a finger presses under a command's output (Copy, Stop), in a reply's command block: 44px on an iPad as on a phone,
// the rows no taller than that, what is painted still 32 (design/canvas.css). The command sheet's Copy is the same press,
// in a foot that keeps its room and stays level with it (design/thread-unified.css). A mouse keeps its compact 32.
// Stop never moves as the first words come (jobs/Output.tsx), and why a command failed wraps whole beside a Copy that
// stays in reach, in a reply and in the sheet.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { cmd, openAppWithRoom, ownThread, rows } from "./browser.mjs";
import { forcedColors } from "./ring.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const near = (a, b) => Math.abs(a - b) < 0.75;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * A thread whose reply has two command blocks, both run: the first done, the second still printing (the stand-in node's
 * `stand-in:stream`, its first words 250ms in).
 */
async function open(app) {
  await app.until(`!!__pill.the().status?.member`, 30_000);
  const member = { kind: "member", member: await app.run(`__pill.the().status.member`) };
  const { id } = await ownThread(app, "Canvas");
  const text = ["npm run check", "stand-in:stream 600"].map((c) => `\`\`\`sh\n${c}\n\`\`\``).join("\n\nThen:\n\n");
  const entries = [{ kind: "message", from: member, text: "How is it checked?" }, { kind: "text", text }];
  const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", headers: { "content-type": "application/json" }, body: J({ thread: id, entries, every_ms: 3, chunk: 400 }) }).then((r) => r.json());
  assert.ok(said.ok, `say: ${J(said)}`);
  await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
  await app.until(`document.querySelectorAll('.th .msgs .cbk .cbp').length === 2`, 40_000);
  const [done, running] = [0, 1].map((i) => `document.querySelectorAll('.th .msgs .cbk')[${i}]`);
  await app.run(`${done}.querySelector('.cbp').click()`);
  // Ended, not only printed: its last words can be drawn before its end is, and until then it has a Stop of its own.
  await app.until(`!!${done}.querySelector('.jo[data-state=done] .joa>.ib') && !${done}.querySelector('.joa>.btn')`, 20_000);
  // Before it prints, Stop has a disabled Copy after it: measured the moment it is drawn so, as the first words come 250ms in.
  await app.run(`(() => {
    const look = () => {
      const stop = ${running}.querySelector('.jo[data-state=running] .joa>.btn:has(+.ib:disabled)');
      if (stop) (window.__quiet = stop.closest('.jos').getBoundingClientRect().right - stop.getBoundingClientRect().right), seen.disconnect();
    };
    const seen = new MutationObserver(look);
    seen.observe(${running}, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-state'] });
    return true;
  })()`);
  await app.run(`${running}.querySelector('.cbp').click()`);
  await app.until(`!!${running}.querySelector('.jo[data-state=running] .joa>.btn+.ib:enabled')`, 20_000);
}

/** Every control under the two outputs: its press, and what it paints (an icon's disc, a word's pill). */
const measure = (app) =>
  app.run(`(() => {
    const own = (e) => {
      const r = e.getBoundingClientRect(), s = getComputedStyle(e), px = (k) => parseFloat(s[k]) || 0;
      const clip = s.backgroundClip, edge = (a) => (clip === 'border-box' ? 0 : px('border' + a + 'Width')) + (clip === 'content-box' ? px('padding' + a) : 0);
      return { name: e.getAttribute('aria-label') || e.textContent.trim() || e.tagName, w: r.width, h: r.height, painted: r.height - edge('Top') - edge('Bottom') };
    };
    const copy = document.querySelector('.cbk .jo[data-state=running] .joa>.ib'), c = getComputedStyle(copy);
    const ends = copy.closest('.jos').getBoundingClientRect().right - copy.getBoundingClientRect().right + (c.backgroundClip === 'content-box' ? parseFloat(c.paddingRight) : 0);
    const stop = copy.closest('.jos').getBoundingClientRect().right - copy.previousElementSibling.getBoundingClientRect().right;
    return { ends, stop, quiet: window.__quiet ?? null, controls: [...document.querySelectorAll('.cbk .jos button')].map(own), feet: [...document.querySelectorAll('.cbk .jos')].map((e) => e.getBoundingClientRect().height), wide: document.documentElement.scrollWidth - innerWidth };
  })()`);

/**
 * The command sheet, open on a command that is a thread's own: Lineage never lists the member's. It is run from the seat
 * of a thread with no message yet, on the Studio server (the machine that answers here), under a standing approval.
 */
async function openSheet(app, command = "npm run lint") {
  const project = app.world.projects[0];
  const { studio, home } = app.world.remote;
  const place = rows(app.hub, "place").find((p) => p.node === home)?.id;
  assert.ok(place, "the Home server's place");
  cmd(app.hub, "node.remote_commands_configure", { node: studio, enabled: true });
  cmd(app.hub, "rule.add", { scope: { kind: "project", project }, text: "Run remote commands on Studio server without asking", kind: { kind: "standing", standing: { gate: `job.remote:${studio}:${project}` } } });
  cmd(app.hub, "thread.create", { project, title: "Lint", harness: "claude-code", place });
  const ends = command.startsWith("stand-in:fail") ? "failed" : "done";
  let thread, job;
  for (let i = 0; i < 100 && !thread; i++) (thread = rows(app.hub, "thread").find((r) => r.project === project && r.title === "Lint")?.id) || (await sleep(200));
  assert.ok(thread, "its thread");
  const ran = execFileSync(HUB, ["cmd", "job.start", J({ thread, command, node: studio }), "--as-thread-id", thread, "--data", app.hub]).toString();
  for (let i = 0; i < 100 && !job; i++) (job = rows(app.hub, "job").find((r) => r.thread === thread && r.state === ends)?.id) || (await sleep(200));
  assert.ok(job, `its command, ${ends}: ${ran.slice(0, 300)}`);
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
  await app.until(`!!document.querySelector('.job-sheet .jop+.jos>.joa>.ib')`, 15_000);
  return app.run(`(() => {
    const f = document.querySelector('.job-sheet .jos'), b = f.querySelector('.joa>.ib'), r = b.getBoundingClientRect(), s = getComputedStyle(f), c = getComputedStyle(b);
    const middle = (e) => { const r = e.getBoundingClientRect(); return r.top + r.height / 2; };
    return { name: b.getAttribute('aria-label'), w: r.width, h: r.height, painted: c.backgroundClip === 'content-box' ? r.height - parseFloat(c.paddingTop) - parseFloat(c.paddingBottom) : r.height, room: [s.paddingTop, s.paddingBottom].map(parseFloat), word: f.querySelector('.jst').textContent, off: middle(f.querySelector('.jst')) - middle(b) };
  })()`);
}

/** Copy's disc ends `end` from the foot's edge, and Stop stands where it stood before anything was printed. */
const stopHolds = (m, end) => assert.ok(near(m.ends, end) && m.quiet !== null && near(m.quiet, m.stop), `Stop stays put as the first words come: ${J({ before: m.quiet, after: m.stop, copy: m.ends })}`);

/** Its foot: the state's words level with the copy button's middle, whatever its size, and room above and below them. */
function footHolds(sheet, press) {
  assert.ok(sheet.name === "Copy output" && near(sheet.w, press) && near(sheet.h, press) && near(sheet.painted, 32), J(sheet));
  assert.ok(sheet.word === "Exit 0" && near(sheet.off, 0), `its words are level with its copy button: ${J(sheet)}`);
  assert.ok(sheet.room.every((p) => p >= 4), `it keeps its room: ${J(sheet)}`);
}

/** A reply's one command block, run until it failed and, if it `printed`, its words are drawn: they are read apart from its end, so can come after it. */
async function openFailed(app, command, printed) {
  await app.until(`!!__pill.the().status?.member`, 30_000);
  const member = { kind: "member", member: await app.run(`__pill.the().status.member`) };
  const { id } = await ownThread(app, "Failed");
  const entries = [{ kind: "message", from: member, text: "Build it" }, { kind: "text", text: `\`\`\`sh\n${command}\n\`\`\`` }];
  const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", headers: { "content-type": "application/json" }, body: J({ thread: id, entries, every_ms: 3, chunk: 400 }) }).then((r) => r.json());
  assert.ok(said.ok, `say: ${J(said)}`);
  await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
  await app.until(`!!document.querySelector('.th .msgs .cbk .cbp')`, 40_000);
  await app.run(`document.querySelector('.th .msgs .cbk .cbp').click()`);
  await app.until(`!!document.querySelector('.th .msgs .cbk .jo[data-state=failed] ${printed ? ".jop+" : ""}.jos>.q')`, 20_000);
}

/** Why it failed, in the foot under `at`: whole, in lines, 8px or more from the well's sides and 6px or more from its end; and Copy, if any, inside. The sheet's `.jo` draws no box: its foot is the well's end there. */
async function reasonHolds(app, at, copy) {
  const m = await app.run(`(() => {
    const f = document.querySelector(${J(`${at} .jos`)}), q = f.querySelector('.q'), well = (f.closest('.job-sheet') ? f : f.closest('.jo')).getBoundingClientRect(), b = f.querySelector('.ib')?.getBoundingClientRect() ?? null;
    const g = document.createRange(); g.selectNodeContents(q);
    const w = g.getBoundingClientRect();
    return { lines: Math.round(w.height / 18), cut: q.scrollWidth > q.clientWidth + 1, start: w.left - well.left, end: well.right - q.getBoundingClientRect().right, below: well.bottom - w.bottom, copy: b && { inside: b.right <= well.right + 0.5 && b.left >= well.left, beside: b.top < w.top + 18 && b.left >= w.right }, wide: document.documentElement.scrollWidth - innerWidth };
  })()`);
  assert.ok(m.lines >= 2 && !m.cut, `it wraps, whole: ${J(m)}`);
  assert.ok(m.start >= 8 && m.end >= 8 && m.below >= 6, `it keeps its room: ${J(m)}`);
  assert.equal(!!m.copy, copy, J(m));
  if (copy) assert.ok(m.copy.inside && m.copy.beside, `Copy is in reach, beside its first line: ${J(m)}`);
  assert.ok(m.wide <= 0, "nothing wider than the screen");
}

async function finger(app, width, height) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  assert.equal(await app.run(`matchMedia('(any-hover: none) and (pointer: coarse)').matches`), true, "the page is a touch screen");
}

const NAMES = ["Copy output", "Stop", "Copy output"];

for (const [what, width, height, phone] of [
  ["an iPad", 834, 1194, false],
  ["a phone", 390, 844, true],
]) {
  test(`${what} by touch: an output's controls are 44px, painted 32, in rows no taller than they are`, async (t) => {
    const app = await openAppWithRoom({ width, height, remoteCommands: true, signal: t.signal });
    try {
      await finger(app, width, height);
      await open(app);
      assert.equal(await app.run(`document.querySelector('.app.r27').classList.contains('phn')`), phone);
      const m = await measure(app);
      assert.deepEqual(m.controls.map((c) => c.name), NAMES);
      for (const c of m.controls) {
        assert.ok(c.h >= 44 && c.w >= 44, `${c.name}: ${J(c)}`);
        assert.ok(near(c.painted, 32), `${c.name} is painted 32: ${J(c)}`);
      }
      assert.ok(m.feet.length === 2 && m.feet.every((h) => near(h, 44)), J(m));
      stopHolds(m, 10);
      assert.ok(m.wide <= 0, "nothing wider than the screen");
      // A clear edge is never a border on an icon's button: High Contrast draws one.
      await forcedColors(app, true);
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.jos .ib')].map((e) => getComputedStyle(e).borderTopWidth).filter((w) => w !== '0px')`), []);
      await forcedColors(app, false);

      // The same output in the command sheet.
      footHolds(await openSheet(app), 44);
    } finally {
      await app.close();
    }
  });
}

test("a desktop with a mouse: the same controls keep their compact 32px", async (t) => {
  const app = await openAppWithRoom({ width: 1440, height: 900, hover: true, remoteCommands: true, signal: t.signal });
  try {
    assert.equal(await app.run(`matchMedia('(any-hover: hover) and (pointer: fine)').matches`), true, "a mouse");
    await open(app);
    const m = await measure(app);
    assert.deepEqual(m.controls.map((c) => c.name), NAMES);
    for (const c of m.controls) assert.ok(near(c.h, 32) && near(c.painted, 32), `${c.name}: ${J(c)}`);
    assert.ok(m.feet.length === 2 && m.feet.every((h) => near(h, 40)), J(m));
    stopHolds(m, 4);

    footHolds(await openSheet(app), 32);
  } finally {
    await app.close();
  }
});

for (const width of [390, 320]) {
  test(`a phone ${width} wide: why a command failed wraps whole, clear of the edge, and Copy stays in reach`, async (t) => {
    const app = await openAppWithRoom({ width, height: 844, remoteCommands: true, signal: t.signal });
    try {
      await finger(app, width, 844);
      await openFailed(app, "stand-in:fail", true);
      await reasonHolds(app, ".th .msgs .cbk", true);
      await openFailed(app, "stand-in:fail silent", false);
      await reasonHolds(app, ".th .msgs .cbk", false);
      await openSheet(app, "stand-in:fail");
      await reasonHolds(app, ".job-sheet", true);
    } finally {
      await app.close();
    }
  });
}
