// The thread's foot (design/thread-reading.css): the way back to the latest in a wide pane's gutter, and the fade the
// words pass under, in the real app in a headless Chrome on its seeded long thread, Dark and Light:
//
//   - a wide pane (1920x1080, and 1440x900 beside the sidebar), scrolled up: the band is the button alone, past the
//     composer's end, with no fill and none of the laid-over band's width (`.desk-band.over`), so no strip is drawn
//     across the words;
//   - a pane with no gutter (1100x900 beside the sidebar), scrolled up: the button alone, floating over the words, which
//     fade out under it: no fill behind it, so no strip there either, and neither fade drawn over its face;
//   - a Terminal open in either: no fade, and the band, a row again, under the Terminal and never on it;
//   - a turn running on a tablet: its band ("cargo build") is a row in the Desk, the fade wholly above it.
//
// "Never covered" is read from pixels: the same clip drawn with the fades (the Desk's own, and the taller one of a band
// that floats its button) and without them is the same picture. A fade forced on top is told apart by the same reading, so
// the reading is known to see one. PILL_SHOTS keeps each state.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { PALS, onHub } from "./desk-band-foot.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub], { maxBuffer: 64 << 20 }).toString()).result.map((r) => r.row);
const MSGS = `document.querySelector('.th .msgs')`;
const GAP = `(${MSGS}.scrollHeight - ${MSGS}.scrollTop - ${MSGS}.clientHeight)`;

const FOOT = `(() => {
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left, y: r.top, r: r.right, b: r.bottom, w: r.width, h: r.height }; };
  const desk = document.querySelector('.th>.desk'), band = desk.querySelector(':scope>.desk-band'), fade = getComputedStyle(desk, '::before');
  const drawn = fade.content !== 'none' && fade.display !== 'none', d = box(desk);
  // The band's own fade, by where it is on the page.
  const own = band ? getComputedStyle(band, '::before') : null, b = band ? band.getBoundingClientRect() : null, foot = own && own.content !== 'none' ? b.bottom - parseFloat(own.bottom) : null;
  return {
    wide: desk.hasAttribute('data-wide'), state: desk.dataset.desk, desk: d, band: box(band), over: !!band?.classList.contains('over'),
    fill: band ? getComputedStyle(band).backgroundColor : null, says: band?.querySelector('.desk-st')?.textContent ?? null,
    jump: box(desk.querySelector('.desk-dn')), comp: box(document.querySelector('.th form.comp')), term: box(document.querySelector('.th>.term')),
    fade: drawn ? { y: d.b - parseFloat(fade.bottom) - parseFloat(fade.height), b: d.b - parseFloat(fade.bottom) } : null,
    under: foot === null ? null : { y: foot - parseFloat(own.height), b: foot, x: b.left + parseFloat(own.left), r: b.right - parseFloat(own.right) },
  };
})()`;

const FADES = ".th>.desk::before,.th>.desk>.desk-band::before";
/** The square inside a round button's drawn circle: its corners show the words that fade under it. */
const face = (b) => {
  const i = Math.ceil((b.w * (1 - Math.SQRT1_2)) / 2) + 1;
  return { x: b.x + i, y: b.y + i, w: b.w - 2 * i, h: b.h - 2 * i };
};

test("the thread's foot: the jump button alone, in a wide gutter or over the words, and a fade that never covers it, a band's words or a Terminal", { timeout: 600_000 }, async (t) => {
  // A thread's own terminal is there only where the hub has no Terminal of its own (`terminal/offered.ts`).
  const app = await onHub(`${PALS},-terminal`, () => openApp({ long: 1, entries: 600, width: 1440, height: 900, signal: t.signal }));
  const clip = async (b) => (await app.send("Page.captureScreenshot", { format: "png", clip: { x: b.x, y: b.y, width: b.w, height: b.h, scale: 1 } })).data;
  const styled = async (css) => {
    await app.run(`(() => { let s = document.querySelector('#foot-probe'); if (!s) { s = document.createElement('style'); s.id = 'foot-probe'; document.head.append(s); } s.textContent = ${J(css)}; return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))); })()`);
  };
  /** The clip is the same picture with the fade and without it; `control`: a fade forced on top is seen by this reading. */
  const uncovered = async (b, at, control = false) => {
    await styled("");
    const shown = await clip(b);
    await styled(`${FADES}{display:none!important}`);
    const without = await clip(b);
    if (control) {
      await styled(`${FADES}{z-index:9!important;background:red!important}`);
      assert.notEqual(await clip(b), without, `${at}: a fade on top would be seen`);
    }
    await styled("");
    assert.equal(shown, without, `${at}: nothing of the fade is drawn over it`);
  };
  const shot = async (name) => {
    if (SHOTS) writeFileSync(join(SHOTS, `${name}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
  };
  const open = async (id, mode, width, height) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
    await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
    await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
    await app.until(`!!${MSGS} && !!document.querySelector('.th>.desk')`, 30_000);
  };
  const up = async () => {
    const p = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height * 0.3) }; })()`);
    for (let i = 0; i < 5; i++) {
      await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: p.x, y: p.y, deltaX: 0, deltaY: -600 });
      await sleep(60);
    }
    // A pane that took no wheel (a short thread, a stalled renderer) is scrolled up by script.
    await app.until(`!!document.querySelector('.th .desk-dn')`, 5_000).catch(async () => {
      await app.run(`(${MSGS}.scrollTop = 0, ${MSGS}.dispatchEvent(new Event('scroll')), true)`);
      await app.until(`!!document.querySelector('.th .desk-dn')`, 5_000);
    });
    await sleep(1_500);
  };
  try {
    const long = app.world.long[0];
    for (let i = 0; ; i++) {
      const row = rows(app.hub, "thread").find((x) => x.id === long);
      if (row && Number(row.last_seq ?? 0) > 300 && !row.turn && row.state !== "running") break;
      if (i > 400) throw new Error("the long history was not told in time");
      await sleep(500);
    }
    for (const mode of ["ink", "paper"]) {
      for (const [width, height, wide] of [[1920, 1080, true], [1440, 900, true], [1100, 900, false]]) {
        const at = `${mode} ${width}x${height}`;
        step(`${at}: scrolled up`);
        await open(long, mode, width, height);
        await app.until(`${MSGS}.querySelectorAll(':scope > [data-k]').length > 0 && ${GAP} <= 2 && document.querySelector('.th>.desk').dataset.desk === 'rest'`, 30_000);
        await sleep(1_000);
        await up();
        const f = await app.run(FOOT);
        console.log(`measured: ${at}: ${J(f)}`);
        await shot(`foot-${mode}-${width}-away`);
        assert.equal(f.wide, wide, `${at}: ${wide ? "a gutter beside the composer" : "no gutter"}: ${J(f)}`);
        assert.ok(f.over && f.jump, `${at}: laid over, with Jump to latest: ${J(f)}`);
        assert.ok(f.fade && Math.abs(f.fade.b - f.desk.y) <= 1, `${at}: the fade ends where the Desk starts: ${J(f)}`);
        assert.equal(f.fill, "rgba(0, 0, 0, 0)", `${at}: no fill behind the button: ${J(f)}`);
        if (wide) {
          assert.ok(f.band.x >= f.comp.r && f.band.w <= f.jump.w + 1, `${at}: the button alone, past the composer's end: ${J(f)}`);
        }
        // Over the words, they fade out behind it, down to the Desk; in the gutter nothing of it is over them.
        if (wide) assert.equal(f.under, null, `${at}: no fade of the band's in the gutter: ${J(f)}`);
        else assert.ok(f.under && Math.abs(f.under.b - f.desk.y) <= 1 && f.under.y <= f.jump.y - 8 && f.under.x <= f.comp.x && f.under.r >= f.comp.r, `${at}: the words fade out from above the button to the Desk, across the thread: ${J(f)}`);
        await uncovered(wide ? f.jump : face(f.jump), `${at}: Jump to latest`, !wide);

        step(`${at}: a Terminal open`);
        await app.run(`(document.querySelector('.app.r27>.th>.thh [aria-label=More]').click(), true)`);
        const item = `[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].find((m) => m.textContent.trim() === 'Terminal')`;
        await app.until(`!!${item}`, 8_000);
        await app.run(`(${item}.click(), true)`);
        await app.until(`!!document.querySelector('.th>.term .tri input')`, 8_000);
        await sleep(700);
        await app.run(`(document.activeElement?.blur(), true)`);
        const o = await app.run(FOOT);
        console.log(`measured: ${at}, Terminal: ${J(o)}`);
        await shot(`foot-${mode}-${width}-terminal`);
        assert.equal(o.fade, null, `${at}: no fade by a Terminal: ${J(o)}`);
        assert.ok(!o.band || (!o.over && o.band.y >= o.term.b - 1), `${at}: the band under the Terminal, never on it: ${J(o)}`);
        await uncovered(o.term, `${at}: the Terminal`);
        await app.run(`(document.querySelector('.term button[aria-label="Close the terminal"]').click(), true)`);
        await app.until(`!document.querySelector('.th>.term')`, 8_000);
      }
    }

    step("a tablet's turn running: its band a row in the Desk");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1112, deviceScaleFactor: 0, mobile: false });
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Foot", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, J(made));
    const id = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${J(id)})`);
    await open(id, "ink", 834, 1112);
    const send = async (text) => {
      const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(text)} }).answer`);
      assert.equal(sent.ok, true, J(sent));
    };
    // Earlier turns first, so the thread has somewhere to scroll up to.
    for (let i = 1; i <= 3; i++) {
      const seq = Number(rows(app.hub, "thread").find((x) => x.id === id)?.last_seq ?? 0);
      await send(`Check the gateway logs, pass ${i}`);
      for (let k = 0; ; k++) {
        const row = rows(app.hub, "thread").find((x) => x.id === id);
        if (row && Number(row.last_seq ?? 0) > seq + 1 && !row.turn && row.state !== "running") break;
        if (k > 200) throw new Error(`turn ${i} never ended: ${J(row)}`);
        await sleep(300);
      }
    }
    await send("show me live work");
    // Held open by its subagent (demo/seed.mjs `liveWork`): the group's waiting line stands from here to the turn's end.
    await app.until(`document.querySelector('.th>.desk')?.dataset.desk === 'tool' && !!document.querySelector('.th>.desk>.desk-band') && !!document.querySelector('.th .th-foot .tray[data-waiting] .tray-h')`, 30_000);
    await up();
    const r = await app.run(FOOT);
    console.log(`measured: running at 834: ${J(r)}`);
    await shot("foot-ink-834-running");
    assert.ok(r.band && !r.over && r.says && r.jump, `a band that says what runs, in its row, with Jump to latest: ${J(r)}`);
    assert.ok(r.fade && r.fade.b <= r.band.y + 1, `the fade is wholly above the band's words and its button: ${J(r)}`);
  } finally {
    await app.close();
  }
});
