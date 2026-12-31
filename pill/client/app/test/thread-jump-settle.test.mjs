// A jump to a turn far away in a long thread, from the Turn outline, read picture by picture in a real Chromium: the
// first picture that is not where the reader stood already has the turn in its place, and it holds there. No stretch of
// the thread on the way is seen, and nothing shifts about until it settles (#79591). Turns of very unlike heights, most
// of them never measured before the jump, on a computer, an upright tablet and a phone. And a second jump straight after
// one, to the turn just above: it stays where it landed as a reply on screen with it grows, the first jump's turn no
// longer holding the screen.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { newThread } from "./deliverables-inline-seed.mjs";
import { rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const MSGS = `document.querySelector('.th .msgs')`;
const ROWS = `[...document.querySelectorAll('.th > .te-ol .te-row')]`;
const TURNS = 48;
/** How far the turn may stand from where it settles, in any picture of it (px). */
const NEAR = 2;

const words = (n, i) => Array.from({ length: n }, (_, k) => ["gateway", "trusts", "what", "the", "edge", "passes", "on", "and", "logs"][(i * 5 + k * 7) % 9]).join(" ");
/** Rounds answered in one line, so a prompt and the next are on screen together: the two jumps go to the last of them, then the one before. */
const SHORT = [19, 20, 21];
/** What turn `i` answers: a line, long prose, code, a table or a list, each of its own length. */
const answer = (i) =>
  [
    () => words(12, i),
    () => Array.from({ length: 3 + (i % 4) }, (_, k) => words(60 + ((i * 13 + k * 29) % 70), k)).join("\n\n"),
    () => `\`\`\`ts\n${Array.from({ length: 6 + ((i * 7) % 34) }, (_, k) => `const row${k} = read("${words(3, k)}");`).join("\n")}\n\`\`\``,
    () => `| Request | Before | Now |\n|---|---|---|\n${Array.from({ length: 4 + (i % 13) }, (_, k) => `| /r${k} | ${words(2, k)} | ${words(3, k)} |`).join("\n")}`,
    () => Array.from({ length: 3 + (i % 11) }, (_, k) => `- ${words(7 + (k % 12), k)}`).join("\n"),
  ][(i * 3 + (i >> 2)) % 5]();

/** `__settle(press, ms)`: every picture painted from the press on, as the tops of the turns on screen, and the turn landed on. */
const PROBE = `(() => {
  const s = ${MSGS};
  window.__settle = (press, ms) => new Promise((done) => {
    const frames = []; let landed = null, pressed = false, t0 = performance.now();
    const seen = new MutationObserver((l) => { for (const m of l) if (pressed && m.target.hasAttribute('data-te-landed')) landed ??= m.target.closest('[data-k]')?.dataset.k ?? null; });
    seen.observe(s, { subtree: true, attributes: true, attributeFilter: ['data-te-landed'] });
    // Read in a task of its own after the frame, so after every look and observer that frame ran: what was painted. The
    // first task after it (top priority): a plain one waits behind an answer of the hub's that came meanwhile, and reads
    // a card that answer made taller, which no frame has shown yet.
    const painted = () => {
      const b = s.getBoundingClientRect(); const y = {};
      for (const a of s.querySelectorAll(':scope > [data-k]')) { const r = a.getBoundingClientRect(); if (r.bottom > b.top && r.top < b.bottom) y[a.dataset.k] = Math.round((r.top - b.top) * 10) / 10; }
      frames.push({ t: Math.round(performance.now() - t0), y });
    };
    const f = () => {
      scheduler.postTask(painted, { priority: 'user-blocking' });
      if (frames.length === 2 && !pressed) { pressed = true; setTimeout(() => { t0 = performance.now(); press(); }, 0); }
      if (!pressed || performance.now() - t0 < ms) return void requestAnimationFrame(f);
      seen.disconnect(); done({ frames: frames.slice(1), landed });
    };
    requestAnimationFrame(f);
  });
  return true;
})()`;

/**
 * `__pair(first, second)`: two jumps, the second pressed as soon as the first has landed; as soon as that has too, the
 * reply under its turn grows by 300 px. Where the turn landed on stood before and stands after, and how long after the
 * first landing it grew.
 */
const PAIR = `(() => {
  const s = ${MSGS};
  const top = (k) => { const a = s.querySelector(':scope > [data-k="' + CSS.escape(k) + '"]'); return a ? a.getBoundingClientRect().top - s.getBoundingClientRect().top : null; };
  const landing = (press) => new Promise((done) => {
    const over = setTimeout(() => { seen.disconnect(); done(null); }, 5_000);
    const seen = new MutationObserver((l) => {
      const at = l.find((m) => m.target.hasAttribute('data-te-landed'))?.target.closest('[data-k]')?.dataset.k;
      if (at) { clearTimeout(over); seen.disconnect(); done(at); }
    });
    seen.observe(s, { subtree: true, attributes: true, attributeFilter: ['data-te-landed'] });
    press();
  });
  window.__pair = async (first, second) => {
    const a = await landing(first);
    const t0 = performance.now();
    const b = a && await landing(second);
    if (!b) return { a, b };
    const reply = s.querySelector(':scope > [data-k="' + CSS.escape(b) + '"]').nextElementSibling;
    const before = top(b), under = top(a), late = Math.round(performance.now() - t0);
    const more = document.createElement('div');
    more.style.height = '300px';
    reply.append(more);
    await new Promise((r) => setTimeout(r, 600));
    const out = { a, b, grew: reply.dataset.k, late, before, after: top(b), first: under, pane: s.clientHeight, pushed: top(a) };
    more.remove();
    return out;
  };
  return true;
})()`;

/** What the pictures of a jump show: when it first moved, when it settled, and how far off its turn stood between. */
function read({ frames, landed }) {
  const fin = frames.at(-1).y[landed];
  const same = (a, b) => { const keys = Object.keys(b).filter((k) => k in a); return keys.length > 0 && keys.every((k) => Math.abs(a[k] - b[k]) <= 1); };
  const from = frames.findIndex((f, i) => i > 0 && !same(frames[i - 1].y, f.y));
  const after = from < 0 ? [] : frames.slice(from);
  const off = after.map((f) => (landed in f.y && fin !== undefined ? Math.round(Math.abs(f.y[landed] - fin)) : null));
  let set = off.length;
  while (set > 0 && off[set - 1] !== null && off[set - 1] <= NEAR) set--;
  return { landed, fin, moved: from >= 0, first: after[0]?.t, settled: after[set]?.t ?? null, wrong: set, off: off.slice(0, set + 1) };
}

async function openOutline(app) {
  if (await app.run(`!!document.querySelector('.th > .te-ol')`)) return;
  if (await app.run(`!!document.querySelector('.th > .te-rail .te-trg')`)) await app.run(`(document.querySelector('.th > .te-rail .te-trg').click(), true)`);
  else {
    await app.run(`(document.querySelector('.thh [aria-label=More]').click(), true)`);
    await app.until(`!!document.querySelector('[data-slot=menu-content]:popover-open')`, 5_000);
    await app.run(`([...document.querySelectorAll('[data-slot=menu-content]:popover-open [role=menuitem]')].find((m) => m.textContent.includes('Turn outline')).click(), true)`);
  }
  await app.until(`${ROWS}.length > 2`, 8_000);
  await sleep(400);
}

test("a jump to a far turn: its first picture has the turn in its place, and it holds there; so does a second straight after it (computer, tablet, phone)", { timeout: 900_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, scale: 1, signal: t.signal });
  try {
    await app.until("typeof __pill !== 'undefined' && !!__pill.the().status.member", 30_000);
    const member = await app.run("__pill.the().status.member");
    const project = app.world.projects[0];
    const id = await newThread(app.hub, project, "Turns of every height");
    for (let i = 0; i < TURNS; i++) {
      const entries = [{ kind: "message", from: { kind: "member", member }, text: `Round ${i + 1}: ${words(i % 7 === 0 ? 60 : 8, i)}` }, { kind: "text", text: SHORT.includes(i) ? words(12, i) : `${answer(i)}\n\n${answer(i + 3)}` }];
      const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread: id, entries, every_ms: 1, chunk: 4000 }) }).then((r) => r.json());
      assert.ok(said.ok, `turn ${i + 1} told: ${J(said)}`);
    }
    const end = Date.now() + 180_000;
    for (let still = 0; still < 4; ) {
      const row = rows(app.hub, "thread").find((x) => x.id === id);
      still = row && !row.turn && row.state !== "running" && Number(row.last_seq ?? 0) >= TURNS * 2 ? still + 1 : 0;
      assert.ok(Date.now() < end, `the thread told in time: ${J({ state: row?.state, last_seq: row?.last_seq })}`);
      await sleep(400);
    }
    const bad = [];
    const pushed = [];
    for (const [name, width, height, finger] of [["computer", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: finger, ...(finger ? { maxTouchPoints: 5 } : {}) });
      await app.send("Emulation.setEmulatedMedia", { features: finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
      // Loaded afresh, so no turn away from the end has ever been measured at this width.
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } }), true)`);
      await app.until(`${MSGS} && ${MSGS}.querySelectorAll(':scope > [data-k]').length > 0`, 30_000);
      await sleep(1_500);
      await openOutline(app);
      for (let i = 0; i < 60; i++) {
        if (await app.run(`(() => { const b = document.querySelector('.th > .te-ol .te-earlier'); if (b && b.getAttribute('aria-disabled') !== 'true') b.click(); return !b; })()`)) break;
        await sleep(250);
      }
      await sleep(1_000);
      await app.run(PROBE);
      for (const at of [0.5, 0.1, 0.9, 0.3]) {
        await openOutline(app);
        const n = await app.run(`${ROWS}.length`);
        assert.ok(n >= TURNS, `${name}: every turn in the outline (${n})`);
        const seen = await app.run(`__settle(() => ${ROWS}[${Math.round((n - 1) * at)}].click(), 2_000)`);
        assert.ok(seen.landed, `${name}, ${at} of the way: landed`);
        const r = read(seen);
        console.log(`jump ${name} ${at}: ${J(r)}`);
        assert.ok(r.moved && r.fin !== undefined, `${name}, ${at} of the way: the pane moved, the turn on screen at the end (${J(r)})`);
        if (r.wrong > 0) bad.push({ name, at, ...r });
        await sleep(800);
      }
      await app.run(PAIR);
      await openOutline(app);
      // The second by its row where the outline stays open, by the keys (Ctrl+↑) where it closed over the first.
      const row = (i) => `${ROWS}.find((r) => r.textContent.includes('Round ${i + 1}:'))`;
      const pair = await app.run(`__pair(() => ${row(SHORT[2])}.click(), () => {
        const r = ${row(SHORT[1])};
        if (r) r.click();
        else document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', ctrlKey: true, bubbles: true, cancelable: true }));
      })`);
      console.log(`pair ${name}: ${J(pair)}`);
      assert.ok(pair.a && pair.b && pair.a !== pair.b, `${name}: both jumps landed, each on its own turn (${J(pair)})`);
      assert.ok(pair.first < pair.pane && pair.pushed - pair.first > 200, `${name}: the first jump's turn on screen with the second's, and pushed down by what grew between them (${J(pair)})`);
      if (Math.abs(pair.after - pair.before) > NEAR) pushed.push({ name, ...pair });
      await sleep(800);
    }
    assert.deepEqual(pushed, [], `the turn a second jump landed on stays within ${NEAR}px as the reply under it grows: ${J(pushed)}`);
    assert.deepEqual(bad, [], `every jump's first picture has its turn within ${NEAR}px of where it stays: ${J(bad)}`);
  } finally {
    await app.close();
  }
});
