// A web page's view in full screen while its host's own note box is open (#49944, itm_01MAEZ0KWG): the bar's Note is
// held (PageReview `busy`), so it is drawn held, in a real browser on the ask's own screen: faded to the kit's dim, no
// pointer, no hover's lift, the same pill, no ring, its tone and its ink each let through as much as the dim says, read off
// the screen beside Note free. The bar's pills stand apart from each other at every width, its two lines too (a phone's,
// and an iPad's Split View under a finger). The rule's own words are pinned by page-kind-render.test.mjs. Needs `target/release/pill-hub` and a Chrome. Pictures (desktop, iPad and phone, Dark and
// Light) go to `NOTE_HELD_SHOTS` (default: a scratch folder), for the visual audit.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { contrast, pixels } from "./forced-colors-pixels.mjs";
import { ENDS, ROUND } from "./pill-ends.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);

/** A small page an agent hands over for sign-off, on the app's paper and ink. */
const PAGE = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Pricing page</title>
<style>
  * { box-sizing: border-box; }
  :root { --ground: #f4f4f1; --card: #ffffff; --text: #121311; --muted: #5a5c54; color-scheme: light; }
  html[data-mode="dark"] { --ground: #121311; --card: #1d1e1b; --text: #f4f4f1; --muted: #9fa197; color-scheme: dark; }
  body { margin: 0; padding: 24px; font: 15px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; background: var(--ground); color: var(--text); }
  h1 { margin: 0 0 4px; font-size: 22px; }
  p { margin: 0 0 20px; color: var(--muted); }
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 16px; }
  .card { padding: 16px; border-radius: 12px; background: var(--card); }
  .card b { display: block; font-size: 28px; margin: 6px 0; }
</style>
</head>
<body>
  <h1>Pricing</h1>
  <p>Three plans, one page.</p>
  <div class="grid">
    <div class="card">Solo<b>$0</b>One machine</div>
    <div class="card">Team<b>$12</b>Per seat</div>
    <div class="card">Studio<b>$40</b>Unlimited</div>
  </div>
</body>
</html>`;

let fingerNow = false;
const touchOn = async (app, on) => {
  fingerNow = on;
  await app.send("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: on ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
  await app.send("Emulation.setScrollbarsHidden", { hidden: on });
};

/** A finger's device draws no scrollbar at rest in a view's frame either (its own process): told so before each picture. */
async function framesHideBars(app, sessions) {
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  for (const t of targetInfos.filter((x) => x.type === "iframe" && x.url.includes("/sandbox/frame"))) {
    try {
      let session = sessions.get(t.targetId);
      if (!session) {
        ({ sessionId: session } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true }));
        sessions.set(t.targetId, session);
      }
      await app.cdp("Runtime.evaluate", { expression: `(document.documentElement.style.scrollbarWidth = ${J(fingerNow ? "none" : "")}, true)`, returnByValue: true }, session);
    } catch {
      // A frame gone since it was listed.
    }
  }
}
const snap = async (app, sessions, file) => {
  await framesHideBars(app, sessions);
  await sleep(150);
  await app.shot(file);
};

const ERRORS = (app) => app.said.filter((s) => (s.level === "error" && !/favicon|ERR_|net::|^\[network\]/i.test(s.text)) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));

/** Full screen's Note, as it is drawn: whether it is held, and its paint. */
const NOTE_AT = `(() => {
  const b = document.querySelector('.vhv.vfull .vh .vta .lk'), s = getComputedStyle(b), r = b.getBoundingClientRect();
  return { disabled: b.disabled, word: b.textContent.trim(), opacity: s.opacity, cursor: s.cursor, color: s.color, ring: s.boxShadow, border: s.borderTopColor, ends: ${ENDS}(b), x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) };
})()`;

/** The kit's dim (`--u-dim`), and how far off it a share read from 8-bit pixels may be: the tones are a few levels apart. */
const DIM = 0.45;
const OFF = 0.12;
/** Note as the screen has it: the bar just before it, its pill (in the room before its glyph), and its word's ink. */
const paintOf = async (app) => {
  const note = "document.querySelector('.vhv.vfull .vh .vta .lk')";
  const beside = (dx) => `(() => { const r = ${note}.getBoundingClientRect(); return [r.left + ${dx}, r.top + r.height / 2]; })()`;
  const { at, words } = await pixels(app, { at: { bar: beside(-3), pill: beside(6) }, words: { note } });
  return { bar: at.bar, pill: at.pill, ink: words.note.ink };
};
/** How much of what `free` paints over the bar `held` still does, 0 to 1: what the eye is given, whatever style gives it. */
const share = (held, free, part) => {
  const over = (p) => p[part].reduce((sum, v, i) => sum + Math.abs(v - p.bar[i]), 0);
  return over(held) / over(free);
};

/** The least room between any two of the bar's pills as they are painted (their faces, less the room a target keeps),
 * and how far `down` from Done the tools start: over 0 only where they have a line of their own. */
const ROOM = `(() => {
  const pad = (e) => { const s = getComputedStyle(e); return [parseFloat(s.borderTopWidth), parseFloat(s.borderBottomWidth)]; };
  const face = (e) => {
    const r = e.getBoundingClientRect(), track = e.classList.contains('vsg') ? getComputedStyle(e, '::before') : null;
    const [t, b] = track ? [parseFloat(track.top), parseFloat(track.bottom)] : pad(e);
    return { what: e.classList.contains('vsg') ? 'track' : e.textContent.trim(), l: r.left, r: r.right, t: r.top + t, b: r.bottom - b };
  };
  const f = [...document.querySelectorAll('.vhv.vfull>.vh :is(.vsg,.lk,.vhv-close)')].map(face);
  let least = { room: Infinity };
  f.forEach((a, i) => f.slice(i + 1).forEach((b) => {
    const room = Math.max(Math.max(a.l, b.l) - Math.min(a.r, b.r), Math.max(a.t, b.t) - Math.min(a.b, b.b));
    if (room < least.room) least = { room, between: [a.what, b.what] };
  }));
  const done = f.find((a) => a.what === 'Done');
  return { pills: f.length, ...least, down: done && Math.min(...f.filter((a) => a !== done).map((a) => a.t)) - done.b };
})()`;

test("full screen's Note, held while the page's own note box is open, is drawn held", { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 300_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const shots = process.env.NOTE_HELD_SHOTS || mkdtempSync(join(tmpdir(), "note-held-shots-"));
  mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  const sessions = new Map();
  try {
    const project = app.world.projects[0];
    const routines = rows(app.hub, "routine");
    const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
    const ran = J(cmd(app.hub, "thread.create", { project, title: "Routine run, pricing page", origin: { kind: "routine", routine: routine.id } })).match(/"(thr_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    assert.ok(ran, "the run");
    const page = J(cmd(app.hub, "page.create", { project, title: "Pricing page", kind: "html", content: PAGE })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    assert.ok(page, "the page");
    const TITLE = "Sign off the pricing page";
    cmd(app.hub, "ask.raise", { thread: ran, title: TITLE, context: "The pricing page.", blocks: [{ kind: "page", page }], parts: [{ kind: "sign_off", what: "The pricing page", proofs: [{ what: "The page", version: "v1" }] }] });
    const ask = rows(app.hub, "ask").find((a) => a.title === TITLE && a.state === "open");
    assert.ok(ask, "raised");

    const board = `[...document.querySelectorAll('section.pgr')].find((s) => s.querySelector('.pgr-t span')?.textContent.trim() === "Pricing page")`;
    const note = `${board}.querySelector('.pgr-a .pgr-note')`;
    const open = async (mode, width, height) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask.id)} } })`);
      await app.until(`!!${board}?.querySelector('.pgr-c.is-html iframe.vfr') && !!${board}.querySelector('.pgr-full') && !!${note}`, 30_000);
      await sleep(300);
    };
    const enterFull = async () => {
      await app.run(`${board}.querySelector('.pgr-full').click()`);
      await app.until(`!!document.querySelector('.vhv.vfull iframe.vfr') && !!document.querySelector('.vhv.vfull .vh .vta .lk')`, 10_000);
      await sleep(400);
    };
    const leaveFull = async () => {
      await app.run(`document.querySelector('.vhv.vfull .vhv-close').click()`);
      await app.until(`!document.querySelector('.vhv.vfull')`, 10_000);
    };
    /** The page's own box (a note on the whole deliverable), opened as a person opens it: Note, then Whole deliverable. */
    const openWholeNote = async () => {
      await app.run(`${note}.click()`);
      await app.until(`${note}.getAttribute('aria-pressed') === 'true' && !!${board}.querySelector('.vhv .vph .vph-b')`, 5_000);
      await app.run(`${board}.querySelector('.vph-b').click()`);
      await app.until(`!!${board}.querySelector('.pgr-cb textarea') && ${note}.getAttribute('aria-pressed') === 'false' && ${note}.disabled === true`, 10_000);
    };
    const apart = async (name, width) => {
      const room = await app.run(ROOM);
      console.log(`${name} room ${J(room)}`);
      assert.equal(room.pills, 4, `${name}: two tracks, Note and Done: ${J(room)}`);
      assert.ok(room.room >= 5.5, `${name}: the bar's pills stand apart, no two touch: ${J(room)}`);
      if (width <= 700) assert.ok(room.down >= 5.5, `${name}: the tools have a line of their own, clear of Done's: ${J(room)}`);
    };
    const hover = async (at) => {
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
      await sleep(150);
    };

    step("desktop, Dark: full screen's Note free, its rest and its hover (the reference)");
    await touchOn(app, false);
    await open("ink", 1440, 900);
    assert.equal(await app.run(`matchMedia('(any-hover: hover)').matches`), true, "a mouse that hovers");
    await enterFull();
    const free = await app.run(NOTE_AT);
    assert.equal(free.disabled, false, `Note free with no box open: ${J(free)}`);
    await hover(free);
    const freeHover = await app.run(NOTE_AT);
    console.log(`free ${J(free)} hovered ${J(freeHover)}`);
    assert.notEqual(freeHover.color, free.color, "free, Note lifts under the pointer (the measure holds)");
    assert.equal(free.cursor, "pointer");
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 450 });
    await snap(app, sessions, join(shots, "desktop-dark-full-note-free.png"));
    await leaveFull();

    for (const [name, mode, w, h, finger, picture] of [
      ["phone-dark", "ink", 390, 844, true, true],
      ["phone-light", "paper", 390, 844, true, true],
      ["narrow window, a mouse", "ink", 640, 900, false, false],
      ["split-view-dark", "ink", 678, 1024, true, true],
      ["split-view-light", "paper", 678, 1024, true, true],
    ]) {
      step(`${name}: full screen's Note free, its bar on two lines, no two pills touching`);
      await touchOn(app, finger);
      await open(mode, w, h);
      await enterFull();
      await apart(`${name} free`, w);
      if (picture) await snap(app, sessions, join(shots, `${name}-full-note-free.png`));
      await leaveFull();
    }

    for (const [name, mode, w, h, finger] of [
      ["desktop-dark", "ink", 1440, 900, false],
      ["desktop-light", "paper", 1440, 900, false],
      ["ipad-dark", "ink", 834, 1194, true],
      ["ipad-light", "paper", 834, 1194, true],
      ["phone-dark", "ink", 390, 844, true],
      ["phone-light", "paper", 390, 844, true],
      ["split-view-dark", "ink", 678, 1024, true],
      ["split-view-light", "paper", 678, 1024, true],
    ]) {
      step(`${name}: the page's box open, then full screen: Note held, drawn held`);
      await touchOn(app, finger);
      await open(mode, w, h);
      assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), finger, `${name}: ${finger ? "a finger" : "a mouse"}`);
      await enterFull();
      const freePaint = await paintOf(app);
      await leaveFull();
      await openWholeNote();
      await enterFull();
      const held = await app.run(NOTE_AT);
      const heldPaint = await paintOf(app);
      const shown = { pill: share(heldPaint, freePaint, "pill"), ink: share(heldPaint, freePaint, "ink") };
      console.log(`${name} held ${J(held)}`);
      console.log(`${name} painted ${J({ free: freePaint, held: heldPaint, shown })}`);
      await apart(`${name} held`, w);
      assert.equal(held.disabled, true, `${name}: Note held while the page's box waits under full screen: ${J(held)}`);
      assert.equal(held.word, "Note", `${name}: it keeps its word`);
      assert.equal(Number(held.opacity), DIM, `${name}: faded to the kit's dim: ${J(held)}`);
      for (const part of ["pill", "ink"]) assert.ok(Math.abs(shown[part] - DIM) <= OFF, `${name}: its ${part} is painted at the dim's share of Note free's: ${J({ shown, freePaint, heldPaint })}`);
      assert.ok(contrast(heldPaint.ink, heldPaint.pill) < contrast(freePaint.ink, freePaint.pill), `${name}: its word stands out less than Note free's: ${J({ freePaint, heldPaint })}`);
      assert.equal(held.cursor, "default", `${name}: no pointer over a press that does nothing: ${J(held)}`);
      assert.ok(held.ends.off <= ROUND, `${name}: still a pill: ${J(held)}`);
      assert.equal(held.ring, "none", `${name}: no ring, no shadow: ${J(held)}`);
      assert.ok(/^rgba\(.*,\s*0\)$|transparent/.test(held.border), `${name}: no edge drawn round it: ${J(held)}`);
      if (!finger) {
        await hover(held);
        const heldHover = await app.run(NOTE_AT);
        assert.equal(heldHover.color, held.color, `${name}: held, Note never lifts under the pointer: ${J([held, heldHover])}`);
        await app.run(`document.querySelector('.vhv.vfull .vh .vta .lk').click()`);
        await sleep(200);
        assert.equal(await app.run(`document.querySelector('.vhv.vfull .vh .vta .lk').getAttribute('aria-pressed')`), "false", `${name}: a press does nothing`);
      }
      // The pointer resting on Note in the picture, on a mouse: what a person sees reaching for it.
      await snap(app, sessions, join(shots, `${name}-full-note-held.png`));
      await leaveFull();
      assert.equal(await app.run(`${note}.disabled && !!${board}.querySelector('.pgr-cb textarea')`), true, `${name}: the page's box is still open, its Note still held`);
    }
    assert.deepEqual(ERRORS(app), [], "no errors on the console");
    console.log(`shots: ${shots}`);
  } finally {
    await app.close();
  }
});
