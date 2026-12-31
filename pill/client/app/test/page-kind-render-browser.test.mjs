// A page an ask brings, drawn as what it is written in, in a real browser on the ask's own screen (waves/active #38839,
// itm_01MAAMD3G6; the unit and source checks are page-kind-render.test.mjs): a web page (`kind: "html"`) in its own
// sandboxed frame, its own script run and its own styles drawn there, none of its source on the ask; plain text as
// written, never a list or heading made of it; Markdown as before. A note on the whole web page is kept on the page.
// Follow-up (waves/active #41301): a view starts at Mobile in a room 560px wide or less (an iPad upright's ask column)
// and Desktop in a wider one (full screen there) until a width is picked; a note on an element the hub refuses in
// flight opens its box again with its words, or waits its turn with a toast (M1); and a web page opened in the
// Deliverable Surface runs its own script in Preview, its source a press away (M5).
// Needs `target/release/pill-hub` and a Chrome. Screenshots (desktop, iPad and phone, Dark and Light) go to
// `PAGE_KIND_SHOTS` (default: a scratch folder), for the visual audit.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { ENDS, ROUND } from "./pill-ends.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);

// ---- In a browser, on the ask's own screen ----

/**
 * A web page as an agent hands one over for sign-off: a small design board, three sections each with a sketch of its
 * layout, read in Light or Dark (`html[data-mode]`) on the app's own paper and ink (design/unified.css), so its ground
 * is the surface's it is shown on; one column on a phone. Its own script counts what has been reviewed (the tally says
 * so once it has run) and a section's button marks it, so a press is seen to be heard.
 */
const HTML_PAGE = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Design board</title>
<style>
  * { box-sizing: border-box; }
  :root { --ground: #f4f4f1; --card: #ffffff; --line: #dcdcd6; --text: #121311; --muted: #5a5c54; --wire: #eeeeea; --ink: #d6d6d0; --accent: #121311; --on-accent: #f4f4f1; color-scheme: light; }
  html[data-mode="dark"] { --ground: #121311; --card: #1d1e1b; --line: #2a2b27; --text: #f4f4f1; --muted: #9fa197; --wire: #262723; --ink: #3b3c37; --accent: #f4f4f1; --on-accent: #121311; color-scheme: dark; }
  body { margin: 0; padding: 24px; font: 15px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif; background: var(--ground); color: var(--text); }
  .top { display: flex; align-items: flex-end; justify-content: space-between; gap: 16px; margin: 0 0 20px; }
  h1 { margin: 0 0 2px; font-size: 22px; line-height: 1.25; letter-spacing: -0.01em; }
  .lede { margin: 0; color: var(--muted); }
  #out { flex: none; margin: 0; padding: 3px 10px; border: 1px solid var(--line); border-radius: 999px; background: var(--card); color: var(--muted); font-size: 13px; font-variant-numeric: tabular-nums; white-space: nowrap; }
  .grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 16px; }
  .card { display: flex; flex-direction: column; border: 1px solid var(--line); border-radius: 12px; padding: 16px; background: var(--card); }
  .card h2 { margin: 0 0 4px; font-size: 15px; line-height: 1.35; }
  .card p { margin: 0 0 16px; color: var(--muted); font-size: 14px; }
  .sketch { display: grid; gap: 8px; aspect-ratio: 16 / 9; margin: 0 0 14px; padding: 14px; border-radius: 8px; background: var(--wire); }
  .sketch i { display: block; border-radius: 4px; background: var(--ink); }
  .sketch .on { background: var(--accent); }
  .hero { grid-template-columns: 1.1fr 0.9fr; align-items: center; }
  .hero span { display: grid; gap: 7px; }
  .hero span i { height: 8px; }
  .hero span i:nth-child(2) { width: 70%; height: 6px; }
  .hero span .on { width: 46%; height: 14px; margin-top: 4px; border-radius: 999px; }
  .hero > i { height: 100%; border-radius: 6px; }
  .tiers { grid-template-columns: repeat(3, 1fr); align-items: end; }
  .tiers i { height: 72%; }
  .tiers .on { height: 100%; background: var(--ink); box-shadow: inset 0 0 0 2px var(--accent); }
  .get { align-content: center; justify-items: center; }
  .get i { width: 44%; height: 8px; }
  .get span { display: flex; gap: 6px; margin-top: 6px; }
  .get span i { width: 40px; height: 14px; border-radius: 999px; }
  .mark { align-self: flex-start; margin-top: auto; height: 32px; padding: 0 12px; border: 1px solid var(--line); border-radius: 8px; background: transparent; color: var(--text); font: inherit; font-size: 13px; font-weight: 600; cursor: pointer; }
  .mark[aria-pressed="true"] { border-color: transparent; background: var(--accent); color: var(--on-accent); }
  @media (max-width: 640px) { body { padding: 16px; } .top { align-items: flex-start; } .grid { grid-template-columns: 1fr; gap: 12px; } }
</style>
</head>
<body>
<main id="board">
  <header class="top">
    <div>
      <h1>Design board</h1>
      <p class="lede">Hero, pricing and download, for sign-off.</p>
    </div>
    <p id="out">3 sections</p>
  </header>
  <div class="grid">
    <article class="card">
      <div class="sketch hero"><span><i></i><i></i><i class="on"></i></span><i></i></div>
      <h2>Hero</h2>
      <p>One line, one action, the product shown working.</p>
      <button id="tap" class="mark" type="button" aria-pressed="false">Mark reviewed</button>
    </article>
    <article class="card">
      <div class="sketch tiers"><i></i><i class="on"></i><i></i></div>
      <h2>Pricing</h2>
      <p>Three tiers, the middle one marked.</p>
      <button class="mark" type="button" aria-pressed="false">Mark reviewed</button>
    </article>
    <article class="card">
      <div class="sketch get"><i></i><span><i class="on"></i><i></i><i></i></span></div>
      <h2>Download</h2>
      <p>Mac, Windows and Linux, the right one first.</p>
      <button class="mark" type="button" aria-pressed="false">Mark reviewed</button>
    </article>
  </div>
</main>
<script>
  const out = document.getElementById('out');
  const marks = [...document.querySelectorAll('.mark')];
  const tally = () => { out.textContent = marks.filter((m) => m.getAttribute('aria-pressed') === 'true').length + ' of ' + marks.length + ' reviewed'; };
  for (const m of marks) m.addEventListener('click', () => { const on = m.getAttribute('aria-pressed') !== 'true'; m.setAttribute('aria-pressed', String(on)); m.textContent = on ? 'Reviewed' : 'Mark reviewed'; tally(); });
  tally();
</script>
</body>
</html>`;
/** What its tally says once its own script has run, and once its first section's button has been pressed. */
const RAN = "0 of 3 reviewed";
const TAPPED = "1 of 3 reviewed";
const TEXT_PAGE = "Release notes\n\n    indented: { not code }\n* not a bullet\n1. not a list\n# not a heading";
const MD_PAGE = "# Launch plan\n\nWe ship in the spring, with the whole team.";
/** What only Markdown would make of a web page's source, or what of its source would show at all. */
const LEAKS = ["box-sizing", "getElementById", "<style", "font: 15px", "addEventListener"];

/**
 * A finger on a tablet or a phone (a coarse pointer, no hover), as the other shot helpers emulate it; a mouse on a
 * desktop. A finger's device draws no scrollbar at rest (iPadOS, iOS and Android show one only while a finger moves the
 * page), so none is drawn here either: what is measured and pictured is what the device shows.
 */
/** Whether a finger is what is emulated now (`touchOn`). */
let fingerNow = false;
const touchOn = async (app, on) => {
  fingerNow = on;
  await app.send("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: on ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
  await app.send("Emulation.setScrollbarsHidden", { hidden: on });
};
/** A routine's run in the first project, to raise asks in. */
const routineRun = async (app, title) => {
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const project = app.world.projects[0];
  const routines = rows(app.hub, "routine");
  const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
  const ran = J(cmd(app.hub, "thread.create", { project, title, origin: { kind: "routine", routine: routine.id } })).match(/"(thr_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
  assert.ok(ran, "the run");
  return { project, ran };
};
const madePage = (cmd, hub, project, title, kind, content) => J(cmd(hub, "page.create", { project, title, kind, content })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const press = (scope, sel, text) => `[...${scope}.querySelectorAll(${J(sel)})].find((b) => b.textContent.trim() === ${J(text)}).click()`;
const ERRORS = (app) => app.said.filter((s) => (s.level === "error" && !/favicon|ERR_|net::|^\[network\]/i.test(s.text)) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));

/** How long a view's frame has to answer before it counts as gone. */
const FRAME_ANSWERS_MS = 10_000;

/**
 * Evaluated in every view's frame (each a process of its own): what each said. A frame drawn again (Light, Mobile) is a
 * new process, and Chrome now and then never answers what the old one was asked as it went: given up on after
 * `FRAME_ANSWERS_MS` and attached anew when next asked, or the one lost answer held the test until its own timeout.
 */
async function inViewFrames(app, expression, sessions) {
  const out = [];
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  for (const t of targetInfos.filter((x) => x.type === "iframe" && x.url.includes("/sandbox/frame"))) {
    const asked = (async () => {
      let session = sessions.get(t.targetId);
      if (!session) {
        ({ sessionId: session } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true }));
        sessions.set(t.targetId, session);
      }
      const r = await app.cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true }, session);
      return { said: r.result?.value };
    })();
    let timer;
    try {
      const answer = await Promise.race([asked, new Promise((r) => (timer = setTimeout(r, FRAME_ANSWERS_MS, null)))]);
      if (answer) out.push(answer.said);
      else {
        sessions.delete(t.targetId);
        console.log(`a view's frame did not answer in ${FRAME_ANSWERS_MS} ms, taken as gone: ${expression.slice(0, 80)}`);
      }
    } catch {
      // A frame gone since it was listed.
    } finally {
      clearTimeout(timer);
    }
  }
  return out;
}

/**
 * A picture of the window as the device shows it: a finger's device draws no scrollbar at rest in a view's frame
 * either. The frame is a process of its own, which the page's own emulation does not reach, and a new document each
 * time the view is drawn again: its page is told so itself, just before each picture.
 */
const snap = async (app, sessions, file) => {
  await inViewFrames(app, `(document.documentElement.style.scrollbarWidth = ${J(fingerNow ? "none" : "")}, true)`, sessions);
  await sleep(120);
  await app.shot(file);
};

/**
 * Where a page's header and its frame stand on the ask (page code, of `section`): its name, its version, its tools and
 * the frame under them, to hold the block to its two edges. A row is told by its middle (within 6px of another's).
 */
const blockAt = (section) => `(() => {
  const h = ${section};
  const b = (el) => { if (!el) return null; const r = el.getBoundingClientRect(); return { l: Math.round(r.left * 10) / 10, r: Math.round(r.right * 10) / 10, t: Math.round(r.top * 10) / 10, b: Math.round(r.bottom * 10) / 10, m: Math.round((r.top + r.bottom) / 2) }; };
  const acts = [...h.querySelectorAll('.pgr-a > *')].filter((e) => e.getBoundingClientRect().width > 0);
  return {
    head: b(h.querySelector('.pgr-h')), glyph: b(h.querySelector('.pgr-t > .ic')), name: b(h.querySelector('.pgr-t > span')), version: b(h.querySelector('.pgr-b')),
    acts: acts.map(b), tracks: b(h.querySelector('.pgr-v')), note: b(h.querySelector('.pgr-note')), full: b(h.querySelector('.pgr-full')), fullWord: (h.querySelector('.pgr-full-w')?.getBoundingClientRect().width ?? 0) > 0,
    frame: b(h.querySelector('.pgr-c.is-html .vhv > .vpw') ?? h.querySelector('.pgr-c')),
    rows: [...new Set([h.querySelector('.pgr-t'), ...acts].map((e) => { const r = e.getBoundingClientRect(); return Math.round((r.top + r.bottom) / 2 / 6); }))].length,
    own: h.querySelectorAll('.pgr-c.is-html :is(.vh, .vtb, .vpk)').length,
  };
})()`;

test("an ask with a web page, a text page and a Markdown page, each drawn as what it is", { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 300_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const shots = process.env.PAGE_KIND_SHOTS || mkdtempSync(join(tmpdir(), "page-kind-shots-"));
  mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  const sessions = new Map();
  try {
    const project = app.world.projects[0];
    const routines = rows(app.hub, "routine");
    const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
    const ran = J(cmd(app.hub, "thread.create", { project, title: "Routine run, page kinds", origin: { kind: "routine", routine: routine.id } })).match(/"(thr_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    assert.ok(ran, "the run");
    const made = (title, kind, content) => J(cmd(app.hub, "page.create", { project, title, kind, content })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    const html = made("Design board", "html", HTML_PAGE);
    const text = made("Release notes", "text", TEXT_PAGE);
    const md = made("Launch plan", "markdown", MD_PAGE);
    assert.ok(html && text && md, "the pages");
    const TITLE = "Sign off the design board";
    cmd(app.hub, "ask.raise", { thread: ran, title: TITLE, context: "The board, the notes and the plan.", blocks: [{ kind: "page", page: html }, { kind: "page", page: text }, { kind: "page", page: md }], parts: [{ kind: "sign_off", what: "The design board", proofs: [{ what: "The board", version: "v1" }] }] });
    const ask = rows(app.hub, "ask").find((a) => a.title === TITLE && a.state === "open");
    assert.ok(ask, "raised");

    const section = (name) => `[...document.querySelectorAll('section.pgr')].find((s) => s.querySelector('.pgr-t span')?.textContent.trim() === ${J(name)})`;
    const board = section("Design board");
    const touch = (on) => touchOn(app, on);
    const open = async (mode, width, height) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask.id)} } })`);
      await app.until(`!!${section("Design board")}?.querySelector('.pgr-c.is-html iframe.vfr') && !!${section("Release notes")}?.querySelector('pre.pgr-txt') && !!${section("Launch plan")}?.querySelector('.pgc h1')`, 30_000);
      // Its tools stand in its header once its view says how it is drawn.
      await app.until(`!!${board}.querySelector('.pgr-a .pgr-v') && !!${board}.querySelector('.pgr-full')`, 10_000);
    };
    /** The page's own tally, as its frame says it now (each frame a target of its own). */
    const tallyIs = async (words, why) => {
      let said = [];
      for (let i = 0; i < 60 && !said.includes(words); i++) {
        said = await inViewFrames(app, `document.getElementById('out')?.textContent ?? null`, sessions);
        if (!said.includes(words)) await sleep(250);
      }
      assert.ok(said.includes(words), `${why}: ${J(said)}`);
    };
    /**
     * The block holds its two edges: its glyph starts on the frame's left edge and its last tool ends on the frame's
     * right one, on one line where the header has the room, on two (the name, then the tools the block's whole width)
     * where it has not; never a bar of the view's own over the page, nor one under it.
     */
    const aligned = async (name) => {
      const at = await app.run(blockAt(board));
      console.log(`${name} block ${J(at)}`);
      assert.equal(at.own, 0, `${name}: no bar and no foot of the view's own: its tools are the header's`);
      assert.ok(Math.abs(at.glyph.l - at.frame.l) <= 1.5, `${name}: the header starts on the frame's left edge: ${J([at.glyph, at.frame])}`);
      const last = at.acts[at.acts.length - 1];
      assert.ok(Math.abs(last.r - at.frame.r) <= 1.5, `${name}: the header ends on the frame's right edge: ${J([last, at.frame])}`);
      assert.ok(Math.abs(at.version.l - at.name.r) <= 12, `${name}: the version stands beside the name: ${J([at.name, at.version])}`);
      assert.ok(at.rows === 1 || at.rows === 2, `${name}: one line, or the name's and the tools': ${J(at)}`);
      if (at.rows === 1) {
        assert.ok(Math.abs(at.name.m - at.tracks.m) <= 1 && Math.abs(at.tracks.m - at.full.m) <= 1, `${name}: one line, its parts on one middle: ${J(at)}`);
        assert.equal(at.fullWord, true, `${name}: Full screen says its word where the line has room`);
      } else {
        assert.ok(Math.abs(at.tracks.l - at.frame.l) <= 1.5, `${name}: the tools' line starts on the left edge too: ${J([at.tracks, at.frame])}`);
        assert.ok(at.tracks.t >= at.name.b - 8, `${name}: under the name: ${J([at.name, at.tracks])}`);
        assert.ok(Math.abs(at.tracks.m - at.full.m) <= 1, `${name}: the tools on one middle: ${J(at)}`);
        assert.equal(at.fullWord, false, `${name}: Full screen is its glyph where the line is narrow`);
      }
      // The three pages of the ask read as one kind of thing: each frame on the same two edges.
      const edges = await app.run(`[${section("Design board")}, ${section("Release notes")}, ${section("Launch plan")}].map((s) => { const r = (s.querySelector('.pgr-c.is-html .vhv > .vpw') ?? s.querySelector('.pgr-c')).getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right)]; })`);
      assert.ok(edges.every(([l, r]) => Math.abs(l - edges[0][0]) <= 1 && Math.abs(r - edges[0][1]) <= 1), `${name}: every page's frame on the same two edges: ${J(edges)}`);
      // Soft and flat: every control of the header is a pill with no ring, and each page lies in a tray a tone step
      // from the ask with no edge drawn round it, the web page's sheet set into its tray with corners of its own.
      const soft = await app.run(`(() => {
        const h = ${board}, cs = (el) => getComputedStyle(el);
        const pill = (el) => ${ENDS}(el).off <= ${ROUND};
        const parts = [...h.querySelectorAll('.pgr-v [data-slot=segmented-control-item]')], acts = [...h.querySelectorAll('.pgr-a > button')];
        const tray = h.querySelector('.pgr-c.is-html .vhv > .vpw'), ts = cs(tray), tr = tray.getBoundingClientRect(), sheet = tray.querySelector('iframe.vfr').getBoundingClientRect();
        const others = [${section("Release notes")}, ${section("Launch plan")}].map((x) => cs(x.querySelector('.pgr-c')));
        const clear = (c) => c === 'transparent' || /^rgba\\(.*,\\s*0\\)$/.test(c) || /\\/\\s*0\\)$/.test(c);
        const drawn = (x) => parseFloat(x.borderTopWidth) > 0 && parseFloat(x.borderTopWidth) < 2 && !clear(x.borderTopColor);
        return {
          pills: [...parts, ...acts, h.querySelector('.pgr-b')].every(pill),
          tracks: [...h.querySelectorAll('.pgr-v .vsg')].every((t) => parseFloat(getComputedStyle(t, '::before').borderTopLeftRadius) >= 16),
          rings: [...parts, ...acts, tray, tray.querySelector('iframe.vfr')].map((el) => cs(el).boxShadow).filter((x) => x !== 'none'),
          hairlines: [ts, ...others].filter(drawn).length, radii: [ts.borderTopLeftRadius, ...others.map((x) => x.borderTopLeftRadius)],
          staged: tray.hasAttribute('data-staged'), mat: [Math.round(sheet.left - tr.left), Math.round(tr.right - sheet.right), Math.round(sheet.top - tr.top)],
          phone: !!h.closest('.phn') || document.documentElement.dataset.uAt === 'phone',
        };
      })()`);
      console.log(`${name} soft ${J(soft)}`);
      assert.ok(soft.pills && soft.tracks, `${name}: every control of the header a pill: ${J(soft)}`);
      assert.deepEqual(soft.rings, [], `${name}: no ring on a control, a tray or a page`);
      assert.equal(soft.hairlines, 0, `${name}: no hairline round a page`);
      assert.deepEqual(soft.radii, ["12px", "12px", "12px"], `${name}: three soft trays, one corner`);
      if (!soft.staged) assert.deepEqual(soft.mat, Array(3).fill(soft.phone ? 4 : 8), `${name}: the sheet set into its tray, the same mat round it: ${J(soft)}`);
      return at;
    };

    step("desktop, Dark: each page as what it is");
    await open("ink", 1440, 900);
    const seen = await app.run(`(() => {
      const h = ${section("Design board")}, t = ${section("Release notes")}, m = ${section("Launch plan")};
      const f = h.querySelector('.pgr-c.is-html iframe.vfr');
      const c = h.querySelector('.pgr-c.is-html'), cs = getComputedStyle(c);
      return {
        sandbox: f.getAttribute('sandbox'), referrer: f.getAttribute('referrerpolicy'),
        htmlWords: !!h.querySelector('.pgc, .rvpg'), htmlText: h.innerText,
        htmlButtons: [...h.querySelectorAll('.pgr-a button')].map((b) => b.textContent.trim() || b.getAttribute('aria-label')),
        tips: [...h.querySelectorAll('.pgr-v [data-slot=segmented-control-item]')].map((b) => b.getAttribute('title')),
        glyphs: [...h.querySelectorAll('.pgr-v [data-slot=segmented-control-item]')].every((b) => { const r = b.querySelector('svg.ic')?.getBoundingClientRect(); return !!r && r.width >= 14 && !!b.querySelector('svg.ic > use'); }),
        pick: h.querySelector('.pgr-a .pgr-note')?.textContent.trim() ?? null,
        inlineTitle: !!h.querySelector('.pgr-c.is-html .vzt'), frameTitle: f.getAttribute('title'), viewLabel: h.querySelector('.vhv').getAttribute('aria-label'),
        textPad: getComputedStyle(t.querySelector('.pgr-c.is-text')).paddingLeft,
        box: { pad: cs.paddingLeft, border: cs.borderTopWidth, max: cs.maxHeight },
        text: t.querySelector('pre.pgr-txt').textContent, textLists: t.querySelectorAll('.pgr-c ol, .pgr-c ul, .pgr-c h1, .pgr-c code').length,
        textButtons: [...t.querySelectorAll('.pgr-a button')].map((b) => b.textContent.trim()),
        md: m.querySelector('.pgc h1').textContent.trim(), mdButtons: [...m.querySelectorAll('.pgr-a button')].map((b) => b.textContent.trim()),
      };
    })()`);
    console.log(`seen ${J(seen)}`);
    assert.equal(seen.sandbox, "allow-scripts");
    assert.equal(seen.referrer, "no-referrer");
    assert.equal(seen.htmlWords, false, "never the Markdown reader");
    for (const leak of LEAKS) assert.ok(!seen.htmlText.includes(leak), `none of the page's source on the ask: ${leak}`);
    assert.deepEqual(seen.htmlButtons, ["Desktop", "Mobile", "Light", "Dark", "Note", "Full screen"], "one line of tools in the page's header: how it is seen, Note, Full screen (no Add notes, no Expand)");
    assert.deepEqual(seen.tips, ["Desktop", "Mobile", "Light", "Dark"], "each part of a track named by its tip");
    assert.equal(seen.glyphs, true, "each part of a track draws its glyph");
    assert.equal(seen.pick, "Note");
    assert.equal(seen.inlineTitle, false, "named once, by the page's own header: no second title in the view");
    assert.equal(seen.htmlText.split("Design board").length - 1, 1, `the title once: ${J(seen.htmlText)}`);
    assert.equal(seen.frameTitle, "Design board", "the frame is still named");
    assert.equal(seen.viewLabel, "Design board", "and the view");
    assert.equal(seen.textPad, "12px", "plain text: no marks gutter");
    assert.deepEqual(seen.box, { pad: "0px", border: "0px", max: "none" });
    assert.equal(seen.text, TEXT_PAGE, "plain text, as written");
    assert.equal(seen.textLists, 0, "no list, heading or code made of it");
    assert.deepEqual(seen.textButtons, ["Note on the whole deliverable", "Expand"]);
    assert.equal(seen.md, "Launch plan");
    assert.deepEqual(seen.mdButtons, ["Add notes", "Expand"], "Markdown: as before");
    const wide = await aligned("desktop-dark");
    assert.equal(wide.rows, 1, `a desktop's header is one line: ${J(wide)}`);

    step("the web page's own script ran in its frame");
    await tallyIs(RAN, "its script ran");
    const styled = await inViewFrames(app, `(() => { const c = document.querySelector('.card'); return c ? getComputedStyle(c).borderRadius : null; })()`, sessions);
    assert.ok(styled.includes("12px"), `its own styles: ${J(styled)}`);
    await snap(app, sessions, join(shots, "desktop-dark.png"));

    step("Note: the page says what to pick, offers the whole deliverable and the way out; a note on it is kept on the page");
    const note = `${board}.querySelector('.pgr-a .pgr-note')`;
    const before = await app.run(blockAt(board));
    const atRest = await app.run(`getComputedStyle(${note}).backgroundColor`);
    await app.run(`${note}.click()`);
    await app.until(`${note}.getAttribute('aria-pressed') === 'true' && !!${board}.querySelector('.vhv .vph .vph-b')`, 5_000);
    const pressedNote = await app.run(`(() => { const s = getComputedStyle(${note}); return { tone: s.backgroundColor, ring: s.boxShadow }; })()`);
    assert.ok(pressedNote.ring === "none" && pressedNote.tone !== atRest, `pressed, Note is a tone step deeper, never ringed: ${J([atRest, pressedNote])}`);
    const picking = await app.run(`(() => { const h = ${board}; const p = h.querySelector('.vph-i').getBoundingClientRect(), s = h.querySelector('.vhv > .vpw').getBoundingClientRect(); return { words: h.querySelector('.vph-w').textContent.trim(), whole: h.querySelector('.vph-b').textContent.trim(), out: h.querySelector('.vph-x').getAttribute('aria-label'), note: h.querySelector('.pgr-note').textContent.trim(), centred: Math.abs((p.left - s.left) - (s.right - p.right)) < 3, inside: p.top >= s.top && p.bottom <= s.bottom, held: h.querySelector('.vph').getBoundingClientRect().height }; })()`);
    console.log(`picking ${J(picking)}`);
    assert.deepEqual([picking.words, picking.whole, picking.out, picking.note], ["Pick an element", "Whole deliverable", "Cancel", "Note"], "Note keeps its word; the page says what to do");
    assert.ok(picking.centred && picking.inside && picking.held === 0, `said over the page's top, centred, holding no height of its own: ${J(picking)}`);
    const during = await app.run(blockAt(board));
    assert.deepEqual([during.tracks, during.note, during.full, during.frame], [before.tracks, before.note, before.full, before.frame], "nothing moves as Note is pressed: not the tools beside it, nor the page under the pointer");
    await snap(app, sessions, join(shots, "desktop-dark-picking.png"));
    // The way out, said where the eye is: the pick ends, the hint goes, Note is free again.
    await app.run(`${board}.querySelector('.vph-x').click()`);
    await app.until(`${note}.getAttribute('aria-pressed') === 'false' && !${board}.querySelector('.vph')`, 5_000);
    await app.run(`${note}.click()`);
    await app.until(`${note}.getAttribute('aria-pressed') === 'true' && !!${board}.querySelector('.vhv .vph .vph-b')`, 5_000);
    await app.run(`${board}.querySelector('.vph-b').click()`);
    await app.until(`!!${board}.querySelector('.pgr-cb textarea') && ${note}.getAttribute('aria-pressed') === 'false' && !${board}.querySelector('.vph')`, 10_000);
    assert.equal(await app.run(`${board}.querySelector('.pgr-cb .cmw').textContent.trim()`), "The whole deliverable");
    assert.equal(await app.run(`${note}.disabled`), true, "one note at a time: Note waits while this one is written");
    await app.run(typeInto(`${board}.querySelector('.pgr-cb textarea')`, "Tighten the header spacing."));
    await app.run(press(`${board}.querySelector('.pgr-cb')`, "button", "Add note"));
    await app.until(`[...${board}.querySelectorAll('.pgn .pgn-x')].some((p) => p.textContent.includes('Tighten the header spacing.'))`, 15_000);
    const end = Date.now() + 15_000;
    let kept = null;
    while (!kept && Date.now() < end) {
      kept = rows(app.hub, "note").find((n) => J(n).includes("Tighten the header spacing.") && J(n).includes(html)) ?? null;
      if (!kept) await sleep(250);
    }
    assert.ok(kept, "kept on the page by the hub");

    step("a note on an element of the web page, picked in its frame, kept on the page (note.add)");
    await app.until(`!${board}.querySelector('.pgr-cb') && ${note}.disabled === false`, 10_000);
    await app.run(`${note}.click()`);
    await app.until(`${note}.getAttribute('aria-pressed') === 'true'`, 5_000);
    await sleep(300);
    // The heading picked in the page's own frame (a target of its own): only the frame picking answers.
    await inViewFrames(app, `(() => { const h = document.querySelector('h1'); if (h) h.click(); return !!h; })()`, sessions);
    await app.until(`!!${board}.querySelector('.vhv .cmb textarea')`, 10_000);
    assert.equal(await app.run(`!!${board}.querySelector('.vph') || ${note}.getAttribute('aria-pressed') === 'true'`), false, "picked: the hint goes and Note is Note again");
    await app.run(typeInto(`${board}.querySelector('.vhv .cmb textarea')`, "Make the heading bigger."));
    await app.run(press(`${board}.querySelector('.vhv .cmb')`, "button", "Add note"));
    await app.until(`[...${board}.querySelectorAll('.pgn .pgn-x')].some((p) => p.textContent.includes('Make the heading bigger.'))`, 15_000);
    await app.until(`!${board}.querySelector('.vhv .cmb')`, 15_000);
    /** The note's anchor, wherever the row keeps it, read as the object it was sent as. */
    const anchorOf = (row) => {
      const walk = (v) => {
        if (!v || typeof v !== "object") return null;
        if ("anchor" in v) return typeof v.anchor === "string" ? (v.anchor ? JSON.parse(v.anchor) : null) : v.anchor;
        for (const x of Object.values(v)) {
          const a = walk(x);
          if (a) return a;
        }
        return null;
      };
      return walk(row);
    };
    let picked = null;
    for (const stop = Date.now() + 15_000; !picked && Date.now() < stop; ) {
      picked = rows(app.hub, "note").find((n) => J(n).includes("Make the heading bigger.")) ?? null;
      if (!picked) await sleep(250);
    }
    assert.ok(picked, "kept by the hub");
    console.log(`element note ${J(picked).slice(0, 1200)}`);
    assert.ok(J(picked).includes('"highlight"'), "a highlight: a note on an element");
    const anchor = anchorOf(picked);
    assert.equal(anchor?.on, "element", J(anchor));
    assert.equal(anchor?.page, html, "on the html page");
    assert.equal(anchor?.version, 1, "on its version");
    assert.match(anchor?.selector ?? "", /h1/, "on the heading picked");
    assert.equal(await app.run(`${board}.querySelector('.ask-err') ? ${board}.querySelector('.ask-err').textContent : ''`), "", "nothing refused");
    await snap(app, sessions, join(shots, "desktop-dark-noted.png"));

    step("full screen still names the page; Done gives the keyboard back to the header's Full screen");
    await app.run(`${board}.querySelector('.pgr-full').click()`);
    await app.until(`!!document.querySelector('.vhv.vfull iframe')`, 10_000);
    assert.equal(await app.run(`document.querySelector('.vhv.vfull .vh .vzt')?.textContent.trim() ?? null`), "Design board");
    const fs = await app.run(`[...document.querySelectorAll('.vhv.vfull .vh [data-slot=segmented-control-item], .vhv.vfull .vh button')].map((x) => x.textContent.trim() || x.getAttribute('aria-label'))`);
    assert.deepEqual(fs, ["Desktop", "Mobile", "Light", "Dark", "Note", "Done"], `full screen keeps its whole bar, the same tools: ${J(fs)}`);
    await sleep(400);
    await snap(app, sessions, join(shots, "desktop-dark-full.png"));
    await app.run(`document.querySelector('.vhv.vfull .vhv-close').click()`);
    await app.until(`!document.querySelector('.vhv.vfull') && document.activeElement === ${board}.querySelector('.pgr-full')`, 10_000);

    for (const [name, mode, w, h, finger] of [
      ["desktop-light", "paper", 1440, 900, false],
      ["ipad-dark", "ink", 834, 1194, true],
      ["ipad-light", "paper", 834, 1194, true],
      ["phone-dark", "ink", 390, 844, true],
      ["phone-light", "paper", 390, 844, true],
    ]) {
      step(`${name}: each page as what it is`);
      await touch(finger);
      await open(mode, w, h);
      const box = await app.run(`(() => { const h = ${section("Design board")}; const f = h.querySelector('iframe.vfr').getBoundingClientRect(), c = h.getBoundingClientRect(), v = h.querySelector('.vhv'), vs = getComputedStyle(v), w = getComputedStyle(h.querySelector('.vhv > .vpw')); return { frameW: Math.round(f.width), sectionW: Math.round(c.width), text: h.innerText, coarse: matchMedia('(pointer: coarse)').matches, margin: vs.marginTop, border: vs.borderTopColor, maxH: w.maxHeight, overflowY: w.overflowY }; })()`);
      console.log(`${name} ${J({ ...box, text: undefined })}`);
      assert.equal(box.coarse, finger, `${name}: ${finger ? "a finger" : "a mouse"}`);
      assert.equal(box.margin, "0px", `${name}: no gap of the figure's own`);
      if (w <= 700) assert.ok(box.maxH !== "none" && box.overflowY === "auto", `${name}: a tall page scrolls in its own height: ${J(box)}`);
      for (const leak of LEAKS) assert.ok(!box.text.includes(leak), `${name}: none of the page's source: ${leak}`);
      assert.ok(box.frameW > 0 && box.frameW <= box.sectionW + 1, `${name}: the frame fits its place: ${J(box)}`);
      // Its width at first, from its room (560px or less: Mobile, drawn 1:1), never the window's.
      const view = `${section("Design board")}.querySelector('.vhv')`;
      const tools = `${section("Design board")}.querySelector('.pgr-v')`;
      const at = () => app.run(`(() => { const v = ${view}; const f = v.querySelector('iframe.vfr'); const s = v.querySelector(':scope > .vpw'); return { narrow: f.hasAttribute('data-narrow'), scale: Number(f.dataset.scale ?? 1), styleW: f.style.width, frameW: Math.round(f.getBoundingClientRect().width), stage: s.clientWidth, staged: s.hasAttribute('data-staged'), pressed: [...${tools}.querySelectorAll('[data-slot=segmented-control-item][aria-checked=true]')].map((b) => b.textContent.trim()) }; })()`);
      await app.until(`${view}.querySelector(':scope > .vpw').clientWidth > 0`, 10_000);
      await sleep(300);
      const first = await at();
      console.log(`${name} width ${J(first)}`);
      assert.equal(first.narrow, first.stage <= 560, `${name}: Mobile at first only in a room 560px wide or less: ${J(first)}`);
      assert.deepEqual(first.pressed, [first.narrow ? "Mobile" : "Desktop", mode === "ink" ? "Dark" : "Light"], `${name}: the header's tracks say how it is drawn: ${J(first)}`);
      if (w === 1440) assert.equal(first.narrow, false, `${name}: Desktop on a desktop: ${J(first)}`);
      if (w <= 834) {
        assert.equal(first.narrow, true, `${name}: Mobile at first on an iPad upright and a phone: ${J(first)}`);
        assert.equal(first.scale, 1, `${name}: drawn 1:1, never a desktop's drawn smaller: ${J(first)}`);
        // A phone on a stage only with a wing to spare each side (48px); else the room's own width, edge to edge.
        assert.ok(first.stage >= 486 ? first.styleW === "390px" && first.staged : Math.abs(first.frameW - first.stage) < 2 && !first.staged, `${name}: a phone on its stage, or the room's whole width: ${J(first)}`);
      }
      const here = await aligned(name);
      if (w === 1440) assert.equal(here.rows, 1, `${name}: one line: ${J(here)}`);
      if (w <= 834) {
        assert.equal(here.rows, 2, `${name}: the name, then its tools: ${J(here)}`);
        // Under a finger every tool is 44px to press, the tracks' parts too.
        const press44 = await app.run(`[...${section("Design board")}.querySelectorAll('.pgr-a [data-slot=segmented-control-item], .pgr-a > button')].map((b) => { const r = b.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; })`);
        assert.ok(press44.every(([bw, bh]) => bw >= 44 && bh >= 44), `${name}: 44px to press: ${J(press44)}`);
      }
      await app.run(`${section("Design board")}.scrollIntoView({ block: 'start' })`);
      await sleep(600);
      await snap(app, sessions, join(shots, `${name}.png`));
      if (w === 1440) {
        step(`${name}: Mobile picked on a desktop: a phone on a stage, centred, an edge of its own`);
        await app.run(press(tools, "[data-slot=segmented-control-item]", "Mobile"));
        await app.until(`${view}.querySelector('iframe.vfr').hasAttribute('data-narrow') && ${view}.querySelector(':scope > .vpw').hasAttribute('data-staged')`, 10_000);
        await sleep(400);
        const stage = await app.run(`(() => { const s = ${view}.querySelector(':scope > .vpw').getBoundingClientRect(), f = ${view}.querySelector('iframe.vfr'), r = f.getBoundingClientRect(); return { w: f.style.width, centred: Math.abs((r.left - s.left) - (s.right - r.right)) < 2, above: Math.round(r.top - s.top), below: Math.round(s.bottom - r.bottom), wing: Math.round(r.left - s.left), radius: getComputedStyle(f).borderTopLeftRadius }; })()`);
        console.log(`${name} stage ${J(stage)}`);
        assert.ok(stage.w === "390px" && stage.centred && stage.wing >= 48, `a phone's width, centred, a wing each side: ${J(stage)}`);
        assert.ok(stage.above === stage.below && stage.above >= 12 && stage.radius !== "0px", `the same room above and below it, corners of its own: ${J(stage)}`);
        await aligned(`${name} at Mobile`);
        await snap(app, sessions, join(shots, `${name}-mobile.png`));
        await app.run(press(tools, "[data-slot=segmented-control-item]", "Desktop"));
        await app.until(`!${view}.querySelector('iframe.vfr').hasAttribute('data-narrow')`, 10_000);
      }
      if (w === 834) {
        const full = `document.querySelector('.vhv-scrim > .vhv.vfull')`;
        const fullAt = () => app.run(`(() => { const s = ${full}.querySelector(':scope > .vpw'), f = s.querySelector('iframe.vfr'), r = f.getBoundingClientRect(), b = s.getBoundingClientRect(); return { narrow: f.hasAttribute('data-narrow'), scale: Number(f.dataset.scale ?? 1), stage: s.clientWidth, gutter: Math.round(b.width) - s.clientWidth, left: Math.round(r.left - b.left), right: Math.round(b.right - r.right), foot: Math.round(b.bottom - r.bottom), scrolls: s.scrollHeight > s.clientHeight + 1 }; })()`);
        const enter = async () => {
          await app.run(`${section("Design board")}.querySelector('.pgr-full').click()`);
          await app.until(`!!${full}?.querySelector('iframe.vfr') && ${full}.querySelector(':scope > .vpw').clientWidth > 0`, 10_000);
          await sleep(400);
        };
        const leave = async () => {
          await app.run(`${full}.querySelector('.vhv-close').click()`);
          await app.until(`!document.querySelector('.vhv.vfull') && !!${view}?.querySelector('iframe.vfr')`, 10_000);
          await sleep(300);
        };
        step(`${name}: full screen, a wider room, opens at Desktop; back inline, Mobile again`);
        await enter();
        const wider = await fullAt();
        console.log(`${name} full ${J(wider)}`);
        assert.ok(wider.stage > 560 && !wider.narrow, `full screen on an iPad upright starts at Desktop: ${J(wider)}`);
        // A desktop's page drawn smaller is its stage's own size, to both edges and to its foot: the stage keeps no bar's
        // room beside it and never scrolls (the page scrolls in its own frame).
        assert.ok(wider.scale < 1 && wider.gutter === 0 && Math.abs(wider.left) <= 1 && Math.abs(wider.right) <= 1 && Math.abs(wider.foot) <= 1 && !wider.scrolls, `drawn smaller, the page is its stage edge to edge: ${J(wider)}`);
        await snap(app, sessions, join(shots, `${name}-full.png`));
        await leave();
        assert.equal((await at()).narrow, true, "inline again: Mobile, as its room says");
        step(`${name}: Desktop picked holds inline and full screen; Mobile picked holds full screen too`);
        await app.run(press(tools, "[data-slot=segmented-control-item]", "Desktop"));
        await app.until(`!${view}.querySelector('iframe.vfr').hasAttribute('data-narrow') && !!${view}.querySelector('iframe.vfr').dataset.scale`, 10_000);
        const desk = await at();
        assert.ok(!desk.narrow && desk.scale < 1 && Math.abs(desk.frameW - desk.stage) < 2, `Desktop inline: a desktop's drawn smaller to the room: ${J(desk)}`);
        assert.deepEqual(desk.pressed[0], "Desktop", "the header's track says so");
        await snap(app, sessions, join(shots, `${name}-desktop.png`));
        await enter();
        assert.equal((await fullAt()).narrow, false, "Desktop picked: full screen at Desktop");
        await leave();
        assert.equal((await at()).narrow, false, "Desktop picked holds inline");
        await app.run(press(tools, "[data-slot=segmented-control-item]", "Mobile"));
        await app.until(`${view}.querySelector('iframe.vfr').hasAttribute('data-narrow')`, 10_000);
        await enter();
        assert.equal((await fullAt()).narrow, true, "Mobile picked: full screen at Mobile, never the room's Desktop");
        await leave();
      }
      if (name === "phone-dark") {
        step(`${name}: full screen on a phone, its tools on a line of their own under its name`);
        await app.run(`${section("Design board")}.querySelector('.pgr-full').click()`);
        await app.until(`!!document.querySelector('.vhv.vfull iframe.vfr')`, 10_000);
        await sleep(400);
        const flush = await app.run(`(() => { const v = document.querySelector('.vhv.vfull'), s = v.querySelector(':scope > .vpw').getBoundingClientRect(), f = v.querySelector('iframe.vfr').getBoundingClientRect(); return { window: [Math.round(v.getBoundingClientRect().left), Math.round(innerWidth - v.getBoundingClientRect().right)], sheet: [Math.round(f.left), Math.round(innerWidth - f.right), Math.round(innerHeight - f.bottom)], corner: getComputedStyle(v.querySelector(':scope > .vpw')).borderTopLeftRadius, stage: Math.round(s.width) }; })()`);
        assert.deepEqual([flush.window, flush.sheet, flush.corner], [[0, 0], [0, 0, 0], "0px"], `a phone's full screen is the screen: no window round the page, no mat: ${J(flush)}`);
        // With no sheet's edge to stand on, its bar stands on the phone's own gutter at both ends: its name 16px in,
        // Done's face and Note's ending 16px in, where the page's own words start and end.
        const ends = await app.run(`(() => { const v = document.querySelector('.vhv.vfull'), x = (sel) => v.querySelector(sel).getBoundingClientRect(); return [Math.round(x('.vh .vzt').left), Math.round(innerWidth - x('.vh .vhv-close').right), Math.round(innerWidth - x('.vh .vta .lk').right), Math.round(x('.vh .vsg').left)]; })()`);
        assert.deepEqual(ends, [16, 16, 16, 16], `full screen's bar on the phone's gutter at both ends: ${J(ends)}`);
        await snap(app, sessions, join(shots, `${name}-full.png`));
        // An iPhone's own insets (59px under the status bar, 34px over the home indicator), said by the device itself
        // (env()): full screen's bar starts under the one and its page ends over the other.
        const sent = await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: 59, topMax: 59, left: 0, leftMax: 0, right: 0, rightMax: 0, bottom: 34, bottomMax: 34 } }).then(() => true, () => false);
        const env = await app.run(`(() => { const p = document.createElement('div'); p.style.cssText = 'position:fixed;padding-top:env(safe-area-inset-top,0px);padding-bottom:env(safe-area-inset-bottom,0px)'; document.body.append(p); const s = getComputedStyle(p), got = [parseFloat(s.paddingTop), parseFloat(s.paddingBottom)]; p.remove(); return got; })()`);
        if (sent && env[0] === 59 && env[1] === 34) {
          await sleep(200);
          const safe = await app.run(`(() => { const v = document.querySelector('.vhv.vfull'), b = v.querySelector(':scope > .vh').getBoundingClientRect(), s = v.querySelector(':scope > .vpw').getBoundingClientRect(); return { bar: Math.round(b.top), foot: Math.round(innerHeight - s.bottom) }; })()`);
          console.log(`${name} full, an iPhone's insets ${J(safe)}`);
          assert.ok(safe.bar >= 59 && safe.foot >= 34, `full screen keeps clear of the status bar and the home indicator: ${J(safe)}`);
          await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: 0, topMax: 0, left: 0, leftMax: 0, right: 0, rightMax: 0, bottom: 0, bottomMax: 0 } });
        } else console.log(`${name} full: no safe-area insets in this browser (${J([sent, env])}); the rule is held by page-kind-render.test.mjs`);
        await app.run(`document.querySelector('.vhv.vfull .vhv-close').click()`);
        await app.until(`!document.querySelector('.vhv.vfull')`, 10_000);
      }
    }
    assert.deepEqual(ERRORS(app), [], "no errors on the console");
    console.log(`shots: ${shots}`);
  } finally {
    await app.close();
  }
});

// ---- M1: a note on an element refused in flight ----

const HERO = (v) => `<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Hero board</title>
<style>body { margin: 0; padding: 24px; font: 15px/1.5 system-ui, sans-serif; } h1 { margin: 0 0 12px; }</style></head>
<body><main><h1>Hero board ${v}</h1><p id="out">waiting</p></main>
<script>document.getElementById('out').textContent = 'script ran';</script></body></html>`;

/** The answers to `names` held back from the page until `window.__letGo()` (instant-asks.test.mjs). */
const HOLD = (names) => `(() => {
  const t = __pill.the();
  if (!t.__realSend) t.__realSend = t.send.bind(t);
  const o = t.__realSend;
  window.__held = [];
  t.send = (n, a, x) => {
    const s = o(n, a, x);
    if (!${J(names)}.includes(n)) return s;
    let go;
    const answer = new Promise((res, rej) => (go = () => s.answer.then(res, rej)));
    window.__held.push({ n, go });
    return { id: s.id, answer };
  };
  window.__letGo = () => { const h = window.__held.splice(0); for (const x of h) x.go(); return h.length; };
  return true;
})()`;
/** Commands named `name` naming `id` reach the hub naming one it does not have (`swap`): it refuses them. */
const MISROUTE = (name, id, swap) => `(() => {
  const real = Worker.prototype.postMessage;
  window.__unroute = () => (Worker.prototype.postMessage = real);
  Worker.prototype.postMessage = function (m, ...rest) {
    try { const j = JSON.stringify(m); if (j && j.includes(${J(`"${name}"`)}) && j.includes(${J(id)})) m = JSON.parse(j.split(${J(id)}).join(${J(swap)})); } catch {}
    return real.call(this, m, ...rest);
  };
  return true;
})()`;

test("a note on a web page's element refused in flight: its box again at once, or kept in turn with a toast and View (M1)", { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 240_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  const sessions = new Map();
  try {
    const { project, ran } = await routineRun(app, "Routine run, refused notes");
    const page = madePage(cmd, app.hub, project, "Hero board", "html", HERO("v1"));
    assert.ok(page, "the page");
    assert.ok(cmd(app.hub, "page.add_version", { page, content: HERO("v2") }).ok !== false, "version 2");
    const TITLE = "Sign off the hero board";
    cmd(app.hub, "ask.raise", { thread: ran, title: TITLE, context: "The hero, as drawn.", blocks: [{ kind: "page", page }], parts: [{ kind: "sign_off", what: "The hero board", proofs: [{ what: "The board", version: "v2" }] }] });
    const ask = rows(app.hub, "ask").find((a) => a.title === TITLE && a.state === "open");
    assert.ok(ask, "raised");
    const sec = `[...document.querySelectorAll('section.pgr')].find((s) => s.querySelector('.pgr-t span')?.textContent.trim() === 'Hero board')`;
    const box = `document.querySelector('section.pgr .vhv .cmb textarea')`;
    const why = `document.querySelector('section.pgr .vhv .ask-err')`;
    const notAdded = `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].filter((t) => t.querySelector('.u-toast-t')?.textContent.trim() === 'Note not added')`;
    const toastWith = (words) => `${notAdded}.find((t) => (t.querySelector('.u-toast-s')?.textContent ?? '').includes(${J(words)}))`;
    const version = (v) => `${sec}?.querySelector('.pgr-b')?.textContent.trim() === ${J(`v${v}`)} && !!${sec}.querySelector('.pgr-c.is-html iframe.vfr')`;
    const open = async () => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask.id)} } })`);
      await app.until(version(2), 30_000);
    };
    /** Its heading picked in the page's own frame (Note is the page's header's): only the frame picking answers. */
    const pickHeading = async () => {
      await app.until(`${sec}.querySelector('.pgr-note')?.disabled === false`, 10_000);
      await app.run(`${sec}.querySelector('.pgr-note').click()`);
      await app.until(`${sec}.querySelector('.pgr-note')?.getAttribute('aria-pressed') === 'true'`, 5_000);
      await sleep(300);
      await inViewFrames(app, `(() => { const h = document.querySelector('h1'); if (h) h.click(); return !!h; })()`, sessions);
      await app.until(`!!${box}`, 10_000);
    };
    /** A note on the heading, sent (its answer held): the box closes at once and the note is drawn ahead. */
    const noteOn = async (words) => {
      await pickHeading();
      await app.run(typeInto(box, words));
      await app.run(press(`document.querySelector('section.pgr .vhv .cmb')`, "button", "Add note"));
      await app.until(`!${box}`, 3_000);
      await app.until(`[...${sec}.querySelectorAll('.pgn .pgn-x')].some((p) => p.textContent.includes(${J(words)}))`, 5_000);
    };
    const cancel = () => app.run(press(`document.querySelector('section.pgr .vhv .cmb')`, "button", "Cancel"));

    await open();
    await app.run(HOLD(["note.add"]));
    await app.run(MISROUTE("note.add", page, "pag_00000000000000000000000000"));

    step("refused while the view is still free: its box again at once, its words and why");
    await noteOn("Bigger hero.");
    assert.equal(await app.run(`window.__held.length`), 1, "on its way");
    await app.run(`window.__letGo()`);
    await app.until(`${box}?.value === 'Bigger hero.' && !!${why}`, 15_000);
    assert.equal(await app.run(`${toastWith("Bigger hero.")} ? 1 : 0`), 0, "no toast: its box says it");
    assert.equal(await app.run(`[...${sec}.querySelectorAll('.pgn .pgn-x')].some((p) => p.textContent.includes('Bigger hero.'))`), false, "taken off the page");
    await cancel();
    await app.until(`!${box} && !${why}`, 5_000);

    step("two refused once an earlier version is on screen: kept, never opened there; back on the newest, in turn");
    await noteOn("First: tighten the title.");
    await noteOn("Second: darker button.");
    assert.equal(await app.run(`window.__held.length`), 2, "both on their way");
    await app.run(press(`${sec}.querySelector('.pgr-vs')`, "button", "Version 1"));
    await app.until(version(1), 15_000);
    await app.run(`window.__letGo()`);
    await app.until(`!!${toastWith("First: tighten the title.")} && !!${toastWith("Second: darker button.")}`, 15_000);
    await sleep(400);
    assert.equal(await app.run(`!!${box}`), false, "an earlier version never opens a note's box");
    assert.equal(await app.run(`!!${sec}.querySelector('.pgr-note, .vpk')`), false, "nor takes a note");
    assert.equal(await app.run(`!!${sec}.querySelector('.pgr-v') && !!${sec}.querySelector('.pgr-full')`), true, "it is still seen at a width, in a theme, and full screen");
    const offered = await app.run(`${notAdded}.map((t) => [...t.querySelectorAll('.u-toast-a')].some((b) => (b.querySelector('.u-toast-a-full')?.textContent ?? b.textContent).trim() === 'View'))`);
    assert.ok(offered.length >= 2 && offered.every(Boolean), `"Note not added" offers View back to the ask: ${J(offered)}`);
    await app.run(press(`${sec}.querySelector('.pgr-vs')`, "button", "Version 2"));
    await app.until(`${box}?.value === 'First: tighten the title.' && !!${why}`, 15_000);
    step("its box cancelled, why goes and the second opens with its own words");
    await cancel();
    await app.until(`${box}?.value === 'Second: darker button.' && !!${why}`, 10_000);
    await cancel();
    await sleep(400);
    assert.equal(await app.run(`!!${box} || !!${why}`), false, "nothing more kept, nothing more said");

    step("refused once the ask's screen has gone: View opens it with the note's box and words");
    await noteOn("Third: after leaving.");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!${sec}`, 10_000);
    await app.run(`window.__letGo()`);
    await app.until(`!!${toastWith("Third: after leaving.")}`, 15_000);
    await app.run(`[...${toastWith("Third: after leaving.")}.querySelectorAll('.u-toast-a')].find((b) => (b.querySelector('.u-toast-a-full')?.textContent ?? b.textContent).trim() === 'View').click()`);
    await app.until(`${box}?.value === 'Third: after leaving.' && !!${why}`, 20_000);
    await cancel();
    await app.until(`!${box} && !${why}`, 5_000);

    step("Review 1 P2: a kept note opened after the one before it is added keeps its words through Full screen and back");
    await noteOn("Fourth: keep me whole.");
    await noteOn("Fifth: and my words too.");
    assert.equal(await app.run(`window.__held.length`), 2, "both on their way");
    await app.run(press(`${sec}.querySelector('.pgr-vs')`, "button", "Version 1"));
    await app.until(version(1), 15_000);
    await app.run(`window.__letGo()`);
    await app.until(`!!${toastWith("Fourth: keep me whole.")} && !!${toastWith("Fifth: and my words too.")}`, 15_000);
    await app.run(press(`${sec}.querySelector('.pgr-vs')`, "button", "Version 2"));
    await app.until(`${box}?.value === 'Fourth: keep me whole.'`, 15_000);
    // The first one added (let through this time): its box goes, and the next kept opens with its own words.
    await app.run(`window.__unroute()`);
    await app.run(press(`document.querySelector('section.pgr .vhv .cmb')`, "button", "Add note"));
    await app.until(`${box}?.value === 'Fifth: and my words too.'`, 10_000);
    await sleep(300);
    const fullBox = `document.querySelector('.vhv.vfull .cmb textarea')`;
    await app.run(`${sec}.querySelector('.pgr-full').click()`);
    await app.until(`!!${fullBox}`, 10_000);
    assert.equal(await app.run(`${fullBox}.value`), "Fifth: and my words too.", "full screen opens with the kept note's words");
    await app.run(`document.querySelector('.vhv.vfull .vhv-close').click()`);
    await app.until(`!document.querySelector('.vhv.vfull') && !!${box}`, 10_000);
    assert.equal(await app.run(`${box}.value`), "Fifth: and my words too.", "and inline again");
    await app.run(`window.__letGo()`);
    await cancel();
    await app.until(`!${box}`, 5_000);
    await app.run(MISROUTE("note.add", page, "pag_00000000000000000000000000"));

    step("let through, a note is kept and its box stays closed");
    await app.run(`window.__unroute()`);
    await noteOn("Kept: fine as is.");
    await app.run(`window.__letGo()`);
    let kept = null;
    for (const stop = Date.now() + 15_000; !kept && Date.now() < stop; ) {
      kept = rows(app.hub, "note").find((n) => J(n).includes("Kept: fine as is.") && J(n).includes(page)) ?? null;
      if (!kept) await sleep(250);
    }
    assert.ok(kept, "kept by the hub");
    await sleep(300);
    assert.equal(await app.run(`!!${box} || !!${why}`), false, "no box, nothing refused");
    assert.deepEqual(ERRORS(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

// #46831 residuals: a web page's element note is kept for the ask it was written for (`viz/refusedPageNotes.ts`), as
// PageReview keeps its own. Refused once ask X's view of the page has gone, while ask Y's view of the same page is up and
// free, Y's view never opens it (no box, no why, no focus); the toast's View opens it on X. Refused while a view of X
// stays free, it opens there at once. The came-free half (#47591 optional note): refused while Y's view is busy (Pick
// on, or its own note's box open), Y's view never opens it then; once Y comes free (Pick off, its box cancelled) the
// first kept for the page opens there, whichever ask it was written for. Across the two boxes (#48259 N2): Whole
// deliverable pressed while an element note waits kept opens the whole-deliverable box alone, the kept one after it;
// a whole-deliverable note refused while an element's box is open waits until that box is done.
test("a web page's element note refused while another ask's view of the page is up and free: left kept there, opened on its own ask (#46831)", { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 240_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  const sessions = new Map();
  try {
    const { project, ran } = await routineRun(app, "Routine run, notes across asks");
    const page = madePage(cmd, app.hub, project, "Hero board", "html", HERO("v1"));
    assert.ok(page, "the page");
    assert.ok(cmd(app.hub, "page.add_version", { page, content: HERO("v2") }).ok !== false, "version 2");
    const raise = (title) => {
      cmd(app.hub, "ask.raise", { thread: ran, title, context: "The hero, as drawn.", blocks: [{ kind: "page", page }], parts: [{ kind: "sign_off", what: "The hero board", proofs: [{ what: "The board", version: "v2" }] }] });
      const a = rows(app.hub, "ask").find((r) => r.title === title && r.state === "open");
      assert.ok(a, `${title} raised`);
      return a.id;
    };
    const x = raise("Sign off the hero board (X)");
    const y = raise("Sign off the hero board (Y)");
    // On screen only: an ask just left stays drawn out of sight for a moment (`data-parked`, `AskPanes.tsx`), and a note
    // refused meanwhile is never opened again in it, where no one would see it.
    const sec = (ask) => `[...document.querySelectorAll(${J(`.main.akv[data-ask="${ask}"]:not([data-parked]) section.pgr`)})].find((s) => s.querySelector('.pgr-t span')?.textContent.trim() === 'Hero board')`;
    const box = (ask) => `${sec(ask)}?.querySelector('.vhv .cmb textarea')`;
    const why = (ask) => `${sec(ask)}?.querySelector('.vhv .ask-err')`;
    const notAdded = (words) => `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].filter((t) => t.querySelector('.u-toast-t')?.textContent.trim() === 'Note not added' && (t.querySelector('.u-toast-s')?.textContent ?? '').includes(${J(words)}))`;
    const open = async (ask) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
      await app.until(`${sec(ask)}?.querySelector('.pgr-b')?.textContent.trim() === 'v2' && !!${sec(ask)}.querySelector('.pgr-c.is-html iframe.vfr')`, 30_000);
    };
    /** A note on the heading in `ask`'s view, sent (its answer held): the box closes at once. */
    const noteOn = async (ask, words) => {
      await app.until(`${sec(ask)}.querySelector('.pgr-note')?.disabled === false`, 10_000);
      await app.run(`${sec(ask)}.querySelector('.pgr-note').click()`);
      await app.until(`${sec(ask)}.querySelector('.pgr-note')?.getAttribute('aria-pressed') === 'true'`, 5_000);
      await sleep(300);
      await inViewFrames(app, `(() => { const h = document.querySelector('h1'); if (h) h.click(); return !!h; })()`, sessions);
      await app.until(`!!${box(ask)}`, 10_000);
      await app.run(typeInto(box(ask), words));
      await app.run(press(`${sec(ask)}.querySelector('.vhv .cmb')`, "button", "Add note"));
      await app.until(`!${box(ask)}`, 3_000);
    };

    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await open(x);
    await app.run(HOLD(["note.add"]));
    await app.run(MISROUTE("note.add", page, "pag_00000000000000000000000000"));

    step("a note in X's view of the web page, its answer held; Y's view of the same page up and free as it is refused");
    await noteOn(x, "X: bigger hero.");
    assert.equal(await app.run(`window.__held.length`), 1, "on its way");
    await open(y);
    assert.equal(await app.run(`!!document.querySelector(${J(`.main.akv[data-ask="${x}"]:not([data-parked])`)})`), false, "X's view is gone");
    // Y's view is where notes go (its ask open), so it is free as the note is refused, not barred.
    assert.equal(await app.run(`${sec(y)}.querySelector('.pgr-note')?.disabled === false`), true, "Y's view offers Note");
    await sleep(400);
    await app.run(`window.__letGo()`);
    await app.until(`${notAdded("X: bigger hero.")}.length > 0`, 15_000);
    await sleep(400);
    assert.deepEqual(
      await app.run(`({ box: !!${box(y)}, why: !!${why(y)}, focus: !!document.activeElement?.closest?.('.cmb') })`),
      { box: false, why: false, focus: false },
      "Y's view never opens X's note, says nothing under its page, nor takes the focus",
    );

    step("View: X opens with the note's box, words and why");
    await app.run(`[...${notAdded("X: bigger hero.")}.at(-1).querySelectorAll('.u-toast-a')].find((b) => (b.querySelector('.u-toast-a-full')?.textContent ?? b.textContent).trim() === 'View').click()`);
    await app.until(`${box(x)}?.value === 'X: bigger hero.' && !!${why(x)}`, 20_000);
    await app.run(press(`${sec(x)}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await sleep(300);
    assert.equal(await app.run(`!!${box(x)}`), false, "nothing more kept");

    step("same ask: a note in X refused once X's view has gone, X drawn again and free: it opens there at once");
    await noteOn(x, "X: darker button.");
    await open(y);
    await open(x);
    await sleep(400);
    assert.equal(await app.run(`!!${box(x)}`), false, "nothing kept yet");
    await app.run(`window.__letGo()`);
    await app.until(`${box(x)}?.value === 'X: darker button.' && !!${why(x)}`, 15_000);
    await app.run(press(`${sec(x)}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`!${box(x)} && !${why(x)}`, 5_000);

    step("came free by Pick: refused while Y's view picks, never opened there; Pick off, it opens in Y with its words and why");
    await noteOn(x, "X: came free by Pick.");
    await open(y);
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.disabled === false`, 10_000);
    await app.run(`${sec(y)}.querySelector('.pgr-note').click()`);
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.getAttribute('aria-pressed') === 'true'`, 5_000);
    await app.run(`window.__letGo()`);
    await app.until(`${notAdded("X: came free by Pick.")}.length > 0`, 15_000);
    await sleep(400);
    assert.deepEqual(
      await app.run(`({ box: !!${box(y)}, why: !!${why(y)}, picking: ${sec(y)}.querySelector('.pgr-note')?.getAttribute('aria-pressed') })`),
      { box: false, why: false, picking: "true" },
      "Y's view, picking, is not free: X's note stays kept and Y keeps picking",
    );
    await app.run(`${sec(y)}.querySelector('.pgr-note').click()`);
    await app.until(`${box(y)}?.value === 'X: came free by Pick.' && !!${why(y)}`, 15_000);
    await app.run(press(`${sec(y)}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`!${box(y)} && !${why(y)}`, 5_000);

    step("came free by its box: refused while Y's own note's box is open, its words left alone; cancelled, X's opens in Y");
    await open(x);
    await noteOn(x, "X: came free by its box.");
    await open(y);
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.disabled === false`, 10_000);
    await app.run(`${sec(y)}.querySelector('.pgr-note').click()`);
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.getAttribute('aria-pressed') === 'true'`, 5_000);
    await sleep(300);
    await inViewFrames(app, `(() => { const h = document.querySelector('h1'); if (h) h.click(); return !!h; })()`, sessions);
    await app.until(`!!${box(y)}`, 10_000);
    await app.run(typeInto(box(y), "Y: my own words."));
    await app.run(`window.__letGo()`);
    await app.until(`${notAdded("X: came free by its box.")}.length > 0`, 15_000);
    await sleep(400);
    assert.deepEqual(
      await app.run(`({ value: ${box(y)}?.value, why: !!${why(y)} })`),
      { value: "Y: my own words.", why: false },
      "Y's own box keeps its words: X's note never takes it, nor says why there",
    );
    await app.run(press(`${sec(y)}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`${box(y)}?.value === 'X: came free by its box.' && !!${why(y)}`, 15_000);
    await app.run(press(`${sec(y)}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`!${box(y)} && !${why(y)}`, 5_000);

    /** The page's own box (a note on the whole deliverable), under the page: never the view's element box. */
    const whole = (ask) => `${sec(ask)}?.querySelector(':scope > .pgr-cb textarea')`;
    const wholeWhy = (ask) => `${sec(ask)}?.querySelector(':scope > .ask-err')`;
    step("#48259 N2: Whole deliverable pressed while an element note waits kept (Y picking): the page's box alone opens");
    await open(x);
    await noteOn(x, "X: kept while Y picks.");
    await open(y);
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.disabled === false`, 10_000);
    await app.run(`${sec(y)}.querySelector('.pgr-note').click()`);
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.getAttribute('aria-pressed') === 'true' && !!${sec(y)}.querySelector('.vhv .vph .vph-b')`, 5_000);
    await app.run(`window.__letGo()`);
    await app.until(`${notAdded("X: kept while Y picks.")}.length > 0`, 15_000);
    await sleep(400);
    assert.equal(await app.run(`!!${box(y)}`), false, "kept: Y is picking");
    await app.run(`${sec(y)}.querySelector('.vhv .vph .vph-b').click()`);
    await app.until(`!!${whole(y)} && ${sec(y)}.querySelector('.pgr-note')?.getAttribute('aria-pressed') === 'false'`, 10_000);
    await sleep(400);
    assert.deepEqual(
      await app.run(`({ whole: !!${whole(y)}, element: !!${box(y)}, why: !!${why(y)}, note: ${sec(y)}.querySelector('.pgr-note')?.disabled, where: ${sec(y)}.querySelector(':scope > .pgr-cb .cmw')?.textContent.trim() })`),
      { whole: true, element: false, why: false, note: true, where: "The whole deliverable" },
      "one box: the page's; the element note stays kept, and nothing more is picked meanwhile",
    );
    await app.run(press(`${sec(y)}.querySelector(':scope > .pgr-cb')`, "button", "Cancel"));
    await app.until(`!${whole(y)} && ${box(y)}?.value === 'X: kept while Y picks.' && !!${why(y)}`, 15_000);
    assert.equal(await app.run(`!!${whole(y)}`), false, "the page's box is done: the kept one opens after it, alone");
    await app.run(press(`${sec(y)}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`!${box(y)} && !${why(y)}`, 5_000);

    step("#48259 N2: a whole-deliverable note refused while an element's box is open waits; that box done, it opens");
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.disabled === false`, 10_000);
    await app.run(`${sec(y)}.querySelector('.pgr-note').click()`);
    await app.until(`!!${sec(y)}.querySelector('.vhv .vph .vph-b')`, 5_000);
    await app.run(`${sec(y)}.querySelector('.vhv .vph .vph-b').click()`);
    await app.until(`!!${whole(y)}`, 10_000);
    await app.run(typeInto(whole(y), "Y: the whole, refused."));
    await app.run(press(`${sec(y)}.querySelector(':scope > .pgr-cb')`, "button", "Add note"));
    await app.until(`!${whole(y)}`, 3_000);
    assert.equal(await app.run(`window.__held.length`), 1, "on its way");
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.disabled === false`, 10_000);
    await app.run(`${sec(y)}.querySelector('.pgr-note').click()`);
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.getAttribute('aria-pressed') === 'true'`, 5_000);
    await sleep(300);
    await inViewFrames(app, `(() => { const h = document.querySelector('h1'); if (h) h.click(); return !!h; })()`, sessions);
    await app.until(`!!${box(y)}`, 10_000);
    await app.run(typeInto(box(y), "Y: an element's words."));
    await app.run(`window.__letGo()`);
    await app.until(`${notAdded("Y: the whole, refused.")}.length > 0`, 15_000);
    await sleep(400);
    assert.deepEqual(
      await app.run(`({ whole: !!${whole(y)}, element: ${box(y)}?.value })`),
      { whole: false, element: "Y: an element's words." },
      "the element's box keeps its words, alone: the page's note waits kept",
    );
    await app.run(press(`${sec(y)}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`!${box(y)} && ${whole(y)}?.value === 'Y: the whole, refused.' && !!${wholeWhy(y)}`, 15_000);
    assert.equal(await app.run(`!!${box(y)}`), false, "the page's box alone");
    await app.run(press(`${sec(y)}.querySelector(':scope > .pgr-cb')`, "button", "Cancel"));
    await app.until(`!${whole(y)}`, 5_000);

    // Review 1 P2: the view's busy is read live, never relayed a step late. Both kept while A is open, A cancelled: the
    // view opens its own (B) and the page's (C) waits, never the two at once.
    step("#48259 N2: an element note and a whole-deliverable note both kept while an element's box is open: one box at a time");
    await noteOn(y, "Y: element B.");
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.disabled === false`, 10_000);
    await app.run(`${sec(y)}.querySelector('.pgr-note').click()`);
    await app.until(`!!${sec(y)}.querySelector('.vhv .vph .vph-b')`, 5_000);
    await app.run(`${sec(y)}.querySelector('.vhv .vph .vph-b').click()`);
    await app.until(`!!${whole(y)}`, 10_000);
    await app.run(typeInto(whole(y), "Y: whole C."));
    await app.run(press(`${sec(y)}.querySelector(':scope > .pgr-cb')`, "button", "Add note"));
    await app.until(`!${whole(y)}`, 3_000);
    assert.equal(await app.run(`window.__held.length`), 2, "B and C on their way");
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.disabled === false`, 10_000);
    await app.run(`${sec(y)}.querySelector('.pgr-note').click()`);
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.getAttribute('aria-pressed') === 'true'`, 5_000);
    await sleep(300);
    await inViewFrames(app, `(() => { const h = document.querySelector('h1'); if (h) h.click(); return !!h; })()`, sessions);
    await app.until(`!!${box(y)}`, 10_000);
    await app.run(typeInto(box(y), "Y: element A."));
    await app.run(`window.__letGo()`);
    await app.until(`${notAdded("Y: element B.")}.length > 0 && ${notAdded("Y: whole C.")}.length > 0`, 15_000);
    await sleep(400);
    assert.deepEqual(
      await app.run(`({ element: ${box(y)}?.value, whole: !!${whole(y)} })`),
      { element: "Y: element A.", whole: false },
      "A keeps its words, alone: B and C wait kept",
    );
    await app.run(press(`${sec(y)}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`${box(y)}?.value === 'Y: element B.' && !!${why(y)}`, 15_000);
    await sleep(400);
    assert.equal(await app.run(`!!${whole(y)}`), false, "B alone: the page's C never beside it");
    await app.run(press(`${sec(y)}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`!${box(y)} && ${whole(y)}?.value === 'Y: whole C.' && !!${wholeWhy(y)}`, 15_000);
    await sleep(400);
    assert.equal(await app.run(`!!${box(y)}`), false, "C alone: no element box beside it");
    await app.run(press(`${sec(y)}.querySelector(':scope > .pgr-cb')`, "button", "Cancel"));
    await app.until(`!${whole(y)}`, 5_000);

    // Review 1b P2: the flush the page is first drawn, before its view has settled, counts the view (never its status
    // told a step later): with both kept, the view's opens first and the page's waits, never the two at once.
    step("#48259 N2: both kept once Y's view has gone, Y drawn again by the toast's View: one box at a time");
    await noteOn(y, "Y: first-draw B.");
    await app.until(`${sec(y)}.querySelector('.pgr-note')?.disabled === false`, 10_000);
    await app.run(`${sec(y)}.querySelector('.pgr-note').click()`);
    await app.until(`!!${sec(y)}.querySelector('.vhv .vph .vph-b')`, 5_000);
    await app.run(`${sec(y)}.querySelector('.vhv .vph .vph-b').click()`);
    await app.until(`!!${whole(y)}`, 10_000);
    await app.run(typeInto(whole(y), "Y: first-draw C."));
    await app.run(press(`${sec(y)}.querySelector(':scope > .pgr-cb')`, "button", "Add note"));
    await app.until(`!${whole(y)}`, 3_000);
    assert.equal(await app.run(`window.__held.length`), 2, "B and C on their way");
    await open(x);
    await app.run(`window.__letGo()`);
    await app.until(`${notAdded("Y: first-draw B.")}.length > 0 && ${notAdded("Y: first-draw C.")}.length > 0`, 15_000);
    await sleep(400);
    assert.deepEqual(
      await app.run(`({ element: !!${box(x)}, whole: !!${whole(x)} })`),
      { element: false, whole: false },
      "X's view never opens Y's notes",
    );
    await app.run(`[...${notAdded("Y: first-draw B.")}.at(-1).querySelectorAll('.u-toast-a')].find((b) => (b.querySelector('.u-toast-a-full')?.textContent ?? b.textContent).trim() === 'View').click()`);
    await app.until(`${box(y)}?.value === 'Y: first-draw B.' && !!${why(y)}`, 20_000);
    await sleep(400);
    assert.equal(await app.run(`!!${whole(y)}`), false, "B alone as Y is drawn: the page's C never beside it");
    await app.run(press(`${sec(y)}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`!${box(y)} && ${whole(y)}?.value === 'Y: first-draw C.' && !!${wholeWhy(y)}`, 15_000);
    await sleep(400);
    assert.equal(await app.run(`!!${box(y)}`), false, "C alone: no element box beside it");
    await app.run(`window.__unroute()`);
    await app.run(press(`${sec(y)}.querySelector(':scope > .pgr-cb')`, "button", "Cancel"));
    await sleep(300);
    assert.equal(await app.run(`!!${box(y)} || !!${why(y)} || !!${whole(y)}`), false, "nothing more kept");
    assert.deepEqual(ERRORS(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

/**
 * A page's `version` read with no html (`   `), as an unreadable version reads (the hub keeps none blank, so it is made
 * so here, on the read): its view cannot draw it. `window.__unblank()` reads it as it is again.
 */
const BLANK = (page, version) => `(() => {
  const t = __pill.the();
  if (!t.__realPage) t.__realPage = t.page.bind(t);
  const o = t.__realPage;
  t.page = (p, v) => o(p, v).then((r) => (p === ${J(page)} && r?.version === ${J(version)} ? { ...r, content: "   " } : r));
  window.__unblank = () => (t.page = o);
  return true;
})()`;

// #49944: a page's view that takes no kept element note never holds the page's own kept note back. Both kept (an element
// note and a whole-deliverable note, refused while the view picks): the view closed for leaving its page, the page's
// whole-deliverable note opens at once (its element note stays kept, for a view drawn afresh); the page's newest version
// read with no html (drawn as words, no frame), the view takes no element note into a box never drawn (never busy for good),
// so the page's own opens; a version with html again, the element note opens in its view.
test("a view gone, or a page with no html, never holds the page's own kept note back, nor takes an element's into nothing (#49944)", { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 240_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  const sessions = new Map();
  try {
    const { project, ran } = await routineRun(app, "Routine run, a view that takes no note");
    const page = madePage(cmd, app.hub, project, "Hero board", "html", HERO("v1"));
    assert.ok(page, "the page");
    const title = "Sign off the hero board (#49944)";
    cmd(app.hub, "ask.raise", { thread: ran, title, context: "The hero, as drawn.", blocks: [{ kind: "page", page }], parts: [{ kind: "sign_off", what: "The hero board", proofs: [{ what: "The board", version: "v1" }] }] });
    const y = rows(app.hub, "ask").find((r) => r.title === title && r.state === "open")?.id;
    assert.ok(y, "raised");
    const sec = `[...document.querySelectorAll(${J(`.main.akv[data-ask="${y}"] section.pgr`)})].find((s) => s.querySelector('.pgr-t span')?.textContent.trim() === 'Hero board')`;
    const box = `${sec}?.querySelector('.vhv .cmb textarea')`;
    const why = `${sec}?.querySelector('.vhv .ask-err')`;
    const whole = `${sec}?.querySelector(':scope > .pgr-cb textarea')`;
    const wholeWhy = `${sec}?.querySelector(':scope > .ask-err')`;
    const notAdded = (words) => `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].filter((t) => t.querySelector('.u-toast-t')?.textContent.trim() === 'Note not added' && (t.querySelector('.u-toast-s')?.textContent ?? '').includes(${J(words)}))`;
    const open = async (v) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(y)} } })`);
      await app.until(`${sec}?.querySelector('.pgr-b')?.textContent.trim() === ${J(v)} && !!${sec}.querySelector('.pgr-c.is-html iframe.vfr')`, 30_000);
    };
    const pickOn = async () => {
      await app.until(`${sec}.querySelector('.pgr-note')?.disabled === false`, 10_000);
      await app.run(`${sec}.querySelector('.pgr-note').click()`);
      await app.until(`${sec}.querySelector('.pgr-note')?.getAttribute('aria-pressed') === 'true' && !!${sec}.querySelector('.vhv .vph .vph-b')`, 5_000);
    };
    /**
     * Both kept: a whole-deliverable note (the page's own) and a note on the heading (the view's), each sent with its
     * answer held, then refused while the view picks, so neither opens again at once.
     */
    const keepBoth = async (tag) => {
      await pickOn();
      await app.run(`${sec}.querySelector('.vhv .vph .vph-b').click()`);
      await app.until(`!!${whole}`, 10_000);
      await app.run(typeInto(whole, `${tag}: whole.`));
      await app.run(press(`${sec}.querySelector(':scope > .pgr-cb')`, "button", "Add note"));
      await app.until(`!${whole}`, 3_000);
      await pickOn();
      await sleep(300);
      await inViewFrames(app, `(() => { const h = document.querySelector('h1'); if (h) h.click(); return !!h; })()`, sessions);
      await app.until(`!!${box}`, 10_000);
      await app.run(typeInto(box, `${tag}: element.`));
      await app.run(press(`${sec}.querySelector('.vhv .cmb')`, "button", "Add note"));
      await app.until(`!${box}`, 3_000);
      assert.equal(await app.run(`window.__held.length`), 2, "both on their way");
      await pickOn();
      await app.run(`window.__letGo()`);
      await app.until(`${notAdded(`${tag}: whole.`)}.length > 0 && ${notAdded(`${tag}: element.`)}.length > 0`, 15_000);
      await sleep(400);
      assert.deepEqual(
        await app.run(`({ whole: !!${whole}, element: !!${box}, picking: ${sec}.querySelector('.pgr-note')?.getAttribute('aria-pressed') })`),
        { whole: false, element: false, picking: "true" },
        "both kept while the view picks",
      );
    };
    /** The newest version read again, as coming back to the app does. */
    const newVersion = async (content, v) => {
      assert.ok(cmd(app.hub, "page.add_version", { page, content }).ok !== false, v);
      await app.run(`(window.dispatchEvent(new Event('focus')), true)`);
      await app.until(`${sec}?.querySelector('.pgr-b')?.textContent.trim() === ${J(v)}`, 20_000);
    };

    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await open("v1");
    await app.run(HOLD(["note.add"]));
    await app.run(MISROUTE("note.add", page, "pag_00000000000000000000000000"));

    step("#49944: both kept; the view closed for leaving its page: the page's own note opens at once, alone");
    await keepBoth("Gone");
    await inViewFrames(app, `(setTimeout(() => { location.href = "about:blank"; }, 0), true)`, sessions);
    await app.until(`${sec}.querySelector('.vgo')?.textContent.includes('closed')`, 10_000);
    await app.until(`${whole}?.value === 'Gone: whole.' && !!${wholeWhy}`, 15_000);
    assert.equal(await app.run(`!!${box}`), false, "the element note stays kept: a closed view takes none");
    await app.run(press(`${sec}.querySelector(':scope > .pgr-cb')`, "button", "Cancel"));
    await app.until(`!${whole}`, 5_000);
    step("#49944: drawn afresh, the element note kept opens in its view");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!document.querySelector(${J(`.main.akv[data-ask="${y}"]`)})`, 10_000);
    await open("v1");
    await app.until(`${box}?.value === 'Gone: element.' && !!${why}`, 15_000);
    assert.equal(await app.run(`!!${whole}`), false, "alone");
    await app.run(press(`${sec}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`!${box} && !${why}`, 5_000);

    step("#49944: both kept; the newest version has no html: drawn as words, the view takes no note, the page's own opens");
    await keepBoth("Empty");
    await app.run(BLANK(page, 2));
    await newVersion(HERO("v2"), "v2");
    await app.until(`${whole}?.value === 'Empty: whole.' && !!${wholeWhy}`, 15_000);
    assert.deepEqual(
      await app.run(`({ frame: !!${sec}.querySelector('.pgr-c.is-html .vhv'), element: !!${box} })`),
      { frame: false, element: false },
      "no frame, and no element box taken into nothing",
    );
    await app.run(press(`${sec}.querySelector(':scope > .pgr-cb')`, "button", "Cancel"));
    await app.until(`!${whole}`, 5_000);
    await sleep(400);
    // Only its box: why it was refused stays said under the page after Cancel, as on every page (PageReview's own).
    assert.deepEqual(await app.run(`({ whole: !!${whole}, element: !!${box} })`), { whole: false, element: false }, "nothing more of the page's own, and no element box taken meanwhile");
    step("#49944: a version with html again: the element note, never lost, opens in its view");
    await app.run(`window.__unroute()`);
    await app.run(`window.__unblank()`);
    await newVersion(HERO("v3"), "v3");
    await app.until(`${box}?.value === 'Empty: element.' && !!${why}`, 20_000).catch(async (e) => {
      console.log("v3 state", J(await app.run(`({ closed: ${sec}.querySelector('.vgo')?.textContent ?? null, frame: !!${sec}.querySelector('.pgr-c.is-html iframe.vfr'), box: ${box}?.value ?? null, whole: !!${whole}, note: ${sec}.querySelector('.pgr-note')?.getAttribute('aria-pressed') ?? null })`)));
      throw e;
    });
    assert.equal(await app.run(`!!${sec}.querySelector('.vgo')`), false, "never closed for the page it could not draw");
    assert.equal(await app.run(`!!${whole}`), false, "alone");
    await app.run(press(`${sec}.querySelector('.vhv .cmb')`, "button", "Cancel"));
    await app.until(`!${box} && !${why}`, 5_000);
    await app.until(`${sec}.querySelector('.pgr-note')?.disabled === false`, 5_000);
    assert.deepEqual(ERRORS(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

// #51506: full screen only of a page the view can draw. The header's Full screen pressed while the newest version has no
// html (drawn as words) does nothing, and a version it can draw after opens inline, never full screen unasked; full
// screen open as the page turns unreadable is left, nothing around it left inert (the header live, the keyboard on its
// Full screen), and a version it can draw after opens inline again.
test("full screen never opens on a page with no html, and is left as its page turns to one, nothing left inert (#51506)", { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 240_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const { project, ran } = await routineRun(app, "Routine run, full screen of a page with no html");
    const page = madePage(cmd, app.hub, project, "Hero board", "html", HERO("v1"));
    assert.ok(page, "the page");
    const title = "Sign off the hero board (#51506)";
    cmd(app.hub, "ask.raise", { thread: ran, title, context: "The hero, as drawn.", blocks: [{ kind: "page", page }], parts: [{ kind: "sign_off", what: "The hero board", proofs: [{ what: "The board", version: "v1" }] }] });
    const y = rows(app.hub, "ask").find((r) => r.title === title && r.state === "open")?.id;
    assert.ok(y, "raised");
    const sec = `[...document.querySelectorAll(${J(`.main.akv[data-ask="${y}"] section.pgr`)})].find((s) => s.querySelector('.pgr-t span')?.textContent.trim() === 'Hero board')`;
    const fullBtn = `${sec}?.querySelector('.pgr-full')`;
    const inline = `!!${sec}?.querySelector('.pgr-c.is-html iframe.vfr') && !document.querySelector('.vhv-scrim')`;
    // What is inert now, beside what always is (the surface's park, a toast on its way out).
    const inert = `[...document.querySelectorAll('[inert]')].filter((e) => !e.closest('.u-toasts') && !e.matches('.dlv-park, .u-toast-item')).length`;
    const state = `({ scrim: !!document.querySelector('.vhv-scrim'), full: !!document.querySelector('.vhv.vfull'), inert: ${inert}, headerInert: !!${fullBtn}?.closest('[inert]') })`;
    /** The newest version read again, as coming back to the app does. */
    const newVersion = async (content, v) => {
      assert.ok(cmd(app.hub, "page.add_version", { page, content }).ok !== false, v);
      await app.run(`(window.dispatchEvent(new Event('focus')), true)`);
      await app.until(`${sec}?.querySelector('.pgr-b')?.textContent.trim() === ${J(v)}`, 20_000);
    };
    const asWords = async (v) => {
      await app.until(`!${sec}.querySelector('.pgr-c.is-html .vhv')`, 10_000).catch(async (e) => {
        console.log(`${v} state`, J(await app.run(state)));
        throw e;
      });
      await sleep(300);
    };

    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(y)} } })`);
    await app.until(`${sec}?.querySelector('.pgr-b')?.textContent.trim() === 'v1' && ${inline}`, 30_000);
    await sleep(300);
    const before = await app.run(inert);

    step("#51506 m1: the newest version has no html: Full screen pressed opens nothing");
    await app.run(BLANK(page, 2));
    await newVersion(HERO("v2"), "v2");
    await asWords("v2");
    assert.equal(await app.run(`!!${fullBtn}`), true, "the header's Full screen is there to press");
    await app.run(`${fullBtn}.click()`);
    await sleep(400);
    assert.deepEqual(await app.run(state), { scrim: false, full: false, inert: before, headerInert: false }, "no full screen, nothing made inert");
    step("#51506 m1: a version with html again opens inline, never full screen unasked");
    await app.run(`window.__unblank()`);
    await newVersion(HERO("v3"), "v3");
    await app.until(inline, 20_000);
    await sleep(400);
    assert.deepEqual(await app.run(state), { scrim: false, full: false, inert: before, headerInert: false }, "inline, as before");

    step("#51506 n1: full screen open as the newest version turns to one with no html: left, nothing left inert");
    await app.run(`${fullBtn}.click()`);
    await app.until(`!!document.querySelector('.vhv-scrim > .vhv.vfull iframe.vfr')`, 10_000);
    await sleep(300);
    const open = await app.run(state);
    assert.ok(open.inert > before && open.headerInert, `full screen is a modal, what is around it inert: ${J(open)}`);
    await app.run(BLANK(page, 4));
    await newVersion(HERO("v4"), "v4");
    await asWords("v4");
    assert.deepEqual(await app.run(state), { scrim: false, full: false, inert: before, headerInert: false }, "full screen left, the app around it live again");
    await app.until(`document.activeElement === ${fullBtn}`, 5_000).catch(async (e) => {
      console.log("focus", J(await app.run(`document.activeElement?.outerHTML.slice(0, 160) ?? null`)));
      throw e;
    });
    step("#51506 n1: a version with html again opens inline, never full screen unasked");
    await app.run(`window.__unblank()`);
    await newVersion(HERO("v5"), "v5");
    await app.until(inline, 20_000);
    await sleep(400);
    assert.deepEqual(await app.run(state), { scrim: false, full: false, inert: before, headerInert: false }, "inline, as before");
    assert.equal(await app.run(`!!${sec}.querySelector('.vgo')`), false, "never closed for the page it could not draw");
    assert.deepEqual(ERRORS(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

// ---- M5: a hub web page in the Deliverable Surface ----

/** Every word drawn under `root`, shadow roots too (a code view draws in its own). */
const deepText = (root) => `(() => { const out = []; const walk = (n) => { if (n.shadowRoot) walk(n.shadowRoot); for (const c of n.childNodes) { if (c.nodeType === 3) out.push(c.textContent); else if (c.nodeType === 1 || c.nodeType === 11) walk(c); } }; const r = ${root}; if (r) walk(r); return out.join(''); })()`;

/**
 * Where a hub web page's tools stand in the Deliverable Surface (page code): which of the surface's places holds them
 * (its bar, the row under it, a phone's bottom bar), each tool's box, and the bar's own parts to hold them to.
 */
/** The page's zoom among its tools, where the line has the room for it (adapters.css). */
const ZOOMS = ["Zoom out", "100%, reset to fit", "Zoom in"];
const surfaceAt = `(() => {
  const dlv = document.querySelector('section.dlv:has(.dla-html)');
  const t = dlv.querySelector('.dla-page-tools');
  const b = (el) => { if (!el) return null; const r = el.getBoundingClientRect(); return { l: Math.round(r.left * 10) / 10, r: Math.round(r.right * 10) / 10, t: Math.round(r.top * 10) / 10, b: Math.round(r.bottom * 10) / 10, m: Math.round((r.top + r.bottom) / 2), w: Math.round(r.width), h: Math.round(r.height) }; };
  const named = (x) => x.textContent.trim() || x.getAttribute('aria-label');
  // What is drawn: the page's zoom leaves the line where it has no room (a phone), for a place over the page's foot.
  const tools = [...t.querySelectorAll('button')].filter((e) => e.getClientRects().length);
  const bar = dlv.querySelector(':scope > .dlv-bar');
  const barActs = [...bar.querySelectorAll('.dlv-bar-slot[data-slot=right] > :is(button, [role=button])')].filter((e) => e.getBoundingClientRect().width > 0);
  const title = bar.querySelector('.dlv-title');
  const tracks = [...t.querySelectorAll('.vsg')];
  return {
    where: t.closest('.dlv-bar') ? 'bar' : t.closest('.dlv-tool-row') ? 'row' : t.closest('.dlv-bottom') ? 'bottom' : 'own',
    surface: b(dlv), zoomOver: !!dlv.querySelector('.dla-zoom-over')?.getClientRects().length, labels: tools.map(named), boxes: tools.map(b), tracks: tracks.map(b),
    rows: [...new Set(tools.map((x) => { const r = x.getBoundingClientRect(); return Math.round((r.top + r.bottom) / 2 / 6); }))].length,
    words: [...t.querySelectorAll('.vsg.vsg-w .vtw')].every((w) => w.getBoundingClientRect().width > 4),
    checked: tools.filter((x) => x.getAttribute('aria-checked') === 'true').map(named),
    off: tools.filter((x) => x.disabled || x.getAttribute('aria-disabled') === 'true').map(named),
    full: b(t.querySelector('.dla-page-full')), lastAct: b(barActs[barActs.length - 1]), title: b(title),
    // The bar's own first mark: its first button's glyph (the sidebar's toggle, or Close, whose press reaches back over
    // the gutter), or the file's name.
    lead: b([...bar.querySelectorAll('.dlv-bar-slot[data-slot=left] > button > svg, .dlv-bar-slot[data-slot=left] > .dlv-lead svg, .dlv-bar-slot[data-slot=left] > .dlv-title')].find((e) => e.getBoundingClientRect().width > 0)),
    over: t.scrollWidth > t.clientWidth + 1 || (t.closest('.dlv-tool-row, .dlv-bottom, .dlv-bar-slot')?.scrollWidth ?? 0) > (t.closest('.dlv-tool-row, .dlv-bottom, .dlv-bar-slot')?.clientWidth ?? 0) + 1,
    ownRow: dlv.querySelectorAll('.dla-html .dla-tools').length,
    // Soft and flat here too: each track a pill, its parts and Full screen pills, none ringed.
    pills: tracks.every((x) => parseFloat(getComputedStyle(x, '::before').borderTopLeftRadius) >= 16) && tools.every((x) => ${ENDS}(x).off <= ${ROUND}),
    rings: tools.filter((x) => x.getAttribute('aria-checked') === 'true').map((x) => getComputedStyle(x).boxShadow).filter((x) => x !== 'none'),
  };
})()`;

test("a hub web page in the Deliverable Surface runs its own script in Preview, its source a press away (M5)", { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 300_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd } = await import("./deliverables-seed.mjs");
  const shots = process.env.PAGE_KIND_SHOTS || mkdtempSync(join(tmpdir(), "page-kind-shots-"));
  mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  const sessions = new Map();
  try {
    const project = app.world.projects[0];
    const page = madePage(cmd, app.hub, project, "Design board", "html", HTML_PAGE);
    assert.ok(page, "the page");
    const html = `document.querySelector('.dla-html')`;
    const tool = (label) => `[...document.querySelectorAll('section.dlv .dla-page-tools button')].find((x) => (x.textContent.trim() || x.getAttribute('aria-label')) === ${J(label)})`;
    for (const [name, mode, w, h, finger] of [
      ["desktop-dark", "ink", 1440, 900, false],
      ["desktop-light", "paper", 1440, 900, false],
      ["ipad-dark", "ink", 834, 1194, true],
      ["ipad-light", "paper", 834, 1194, true],
      ["phone-dark", "ink", 390, 844, true],
      ["phone-light", "paper", 390, 844, true],
    ]) {
      step(`${name}: the page opened as a deliverable (#/page), its Preview live`);
      await touchOn(app, finger);
      await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: w <= 600 });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/page/${page}` });
      await app.until(`typeof __pill !== 'undefined' && !!${html}?.querySelector('.dla-html-live iframe.vfr')`, 30_000);
      await app.until(`${html}.querySelector('.dla-html-live .vpw').clientWidth > 0 && !!document.querySelector('section.dlv .dla-page-tools')`, 10_000);
      await sleep(400);
      const seen = await app.run(`(() => {
        const d = ${html}, f = d.querySelector('.dla-html-live iframe.vfr'), v = d.querySelector('.dla-html-live > .vhv'), vs = getComputedStyle(v), ps = getComputedStyle(v.querySelector(':scope > .vpw'));
        return {
          placement: d.dataset.placement, sandbox: f.getAttribute('sandbox'), referrer: f.getAttribute('referrerpolicy'),
          frames: d.querySelectorAll('iframe').length,
          ownBar: d.querySelectorAll('.dla-html-live :is(.vh, .vtb, .vpk)').length,
          note: !!v.querySelector('.vpk'), inlineTitle: !!v.querySelector('.vzt'), text: d.innerText,
          narrow: f.hasAttribute('data-narrow'), scale: Number(f.dataset.scale ?? 1), stage: v.querySelector(':scope > .vpw').clientWidth,
          stageH: v.querySelector(':scope > .vpw').clientHeight, frameH: Math.round(f.getBoundingClientRect().height),
          gutter: Math.round(v.querySelector(':scope > .vpw').getBoundingClientRect().width) - v.querySelector(':scope > .vpw').clientWidth,
          edges: [Math.round(f.getBoundingClientRect().left - d.getBoundingClientRect().left), Math.round(d.getBoundingClientRect().right - f.getBoundingClientRect().right)],
          stageScrolls: v.querySelector(':scope > .vpw').scrollHeight > v.querySelector(':scope > .vpw').clientHeight + 1,
          liveH: Math.round(d.querySelector('.dla-html-live').getBoundingClientRect().height),
          card: { margin: vs.marginTop, border: vs.borderTopWidth, radius: vs.borderTopLeftRadius, stage: ps.borderTopWidth, corner: ps.borderTopLeftRadius },
          flush: Math.round(v.querySelector(':scope > .vpw').getBoundingClientRect().left - d.getBoundingClientRect().left) + Math.round(d.getBoundingClientRect().right - v.querySelector(':scope > .vpw').getBoundingClientRect().right),
          over: document.documentElement.scrollWidth > innerWidth + 1,
        };
      })()`);
      const at = await app.run(surfaceAt);
      console.log(`${name} surface ${J({ ...seen, text: undefined })} tools ${J(at)}`);
      assert.equal(seen.sandbox, "allow-scripts", "the view's own frame: scripts alone");
      assert.ok(!/allow-same-origin/.test(seen.sandbox ?? ""), "never the app's origin");
      assert.equal(seen.referrer, "no-referrer");
      assert.equal(seen.frames, 1, "one frame: the view's");
      assert.equal(at.ownRow, 0, `${name}: no row of the page's own in its view (nothing says "Scripts are off": they are on)`);
      assert.equal(seen.ownBar, 0, `${name}: no bar and no foot of the view's own over or under the page`);
      // Its tools stand where the surface keeps every file's: the bar from 880px, the row under a narrower bar, a
      // phone's bottom bar; one line in each, every tool there.
      assert.deepEqual(at.labels, ["Preview", "Source", "Desktop", "Mobile", "Light", "Dark", ...(w > 600 ? ZOOMS : []), "Full screen"], `${name}: every tool, in one place`);
      assert.equal(at.zoomOver, w <= 600, `${name}: its zoom drawn once: on the line, or over the page where that is full`);
      assert.equal(at.where, w >= 1024 ? "bar" : w > 600 ? "row" : "bottom", `${name}: in the surface's own place for tools: ${at.where}`);
      assert.equal(at.rows, 1, `${name}: one line, never two: ${J(at.boxes)}`);
      assert.equal(at.over, false, `${name}: nothing past its line`);
      assert.ok(at.pills && at.rings.length === 0, `${name}: its tracks are the pills they are on an ask, their parts in force flat: ${J([at.pills, at.rings])}`);
      assert.deepEqual(at.checked, ["Preview", seen.narrow ? "Mobile" : "Desktop", mode === "ink" ? "Dark" : "Light"], `${name}: Preview at first, and the tracks say how the page is drawn`);
      assert.deepEqual(at.off, [], `${name}: every tool live in Preview`);
      assert.equal(at.words, w > 600, `${name}: Preview and Source say their words where there is room, their glyphs on a phone`);
      if (finger) assert.ok(at.boxes.every((x) => x.w >= 44 && x.h >= 44), `${name}: 44px to press: ${J(at.boxes)}`);
      if (at.where !== "bar") {
        // One line on the bar's own two edges: the first track starts under the bar's first mark (the sidebar toggle's
        // glyph on a tablet, its trail on a phone), and Full screen ends under the bar's last action.
        assert.ok(Math.abs(at.tracks[0].l - at.lead.l) <= 1.5, `${name}: the tools start under the bar's first mark: ${J([at.tracks[0], at.lead])}`);
        assert.ok(Math.abs(at.full.r - at.lastAct.r) <= 1.5 && Math.abs(at.full.l - at.lastAct.l) <= 1.5, `${name}: Full screen stands under the bar's last action: ${J([at.full, at.lastAct])}`);
      } else {
        assert.ok(at.full.r <= at.lastAct.l && Math.abs(at.full.m - at.lastAct.m) <= 1 && Math.abs(at.full.m - at.title.m) <= 1, `${name}: in the bar, on its one middle, before its own actions: ${J([at.full, at.lastAct, at.title])}`);
      }
      // The page is the surface's own size, at its own size or drawn smaller: to both edges and to the foot, the stage
      // keeping no bar's room beside it and never scrolling (the page scrolls in its own frame).
      assert.ok(Math.abs(seen.frameH - seen.stageH) <= 2, `${name}: the page fills the surface's height, never a short card: ${J(seen)}`);
      assert.deepEqual(seen.edges, [0, 0], `${name}: the page itself edge to edge, no strip beside it: ${J(seen)}`);
      assert.ok(seen.gutter === 0 && !seen.stageScrolls, `${name}: the stage keeps no gutter and never scrolls: ${J(seen)}`);
      assert.equal(seen.scale < 1, !seen.narrow && seen.stage < 1024, `${name}: a desktop's page drawn smaller only in a room narrower than a desktop: ${J(seen)}`);
      assert.ok(seen.stageH >= seen.liveH - 2, `${name}: the room is the surface's whole height: ${J(seen)}`);
      assert.equal(seen.note, false, "read only here: no Note");
      assert.equal(seen.inlineTitle, false, "named once, by the surface's own bar");
      for (const leak of LEAKS) assert.ok(!seen.text.includes(leak), `${name}: none of its source in Preview: ${leak}`);
      assert.equal(seen.narrow, seen.stage <= 560, `${name}: Mobile at first only in a narrow room: ${J(seen)}`);
      assert.deepEqual(seen.card, { margin: "0px", border: "0px", radius: "0px", stage: "0px", corner: "0px" }, `${name}: no card of the view's own inside the surface`);
      assert.equal(seen.flush, 0, `${name}: the page edge to edge in the surface`);
      assert.equal(seen.over, false, `${name}: nothing past the window`);
      if (name === "desktop-dark") {
        step("its own script ran in its frame, and answers a press");
        let said = [];
        for (let i = 0; i < 60 && !said.includes(RAN); i++) {
          said = await inViewFrames(app, `document.getElementById('out')?.textContent ?? null`, sessions);
          if (!said.includes(RAN)) await sleep(250);
        }
        assert.ok(said.includes(RAN), `its script ran: ${J(said)}`);
        await inViewFrames(app, `(() => { const b = document.getElementById('tap'); if (b) b.click(); return !!b; })()`, sessions);
        let tapped = [];
        for (let i = 0; i < 40 && !tapped.includes(TAPPED); i++) {
          tapped = await inViewFrames(app, `document.getElementById('out')?.textContent ?? null`, sessions);
          if (!tapped.includes(TAPPED)) await sleep(150);
        }
        assert.ok(tapped.includes(TAPPED), `a press heard by its own script: ${J(tapped)}`);
      }
      await snap(app, sessions, join(shots, `surface-${name}-preview.png`));
      if (name === "phone-dark") {
        // The bar's end moves at 440px (8px from the edge up to it, the gutter over it): the line under it moves with it.
        for (const width of [360, 440, 441, 560]) {
          step(`${name}: ${width}px wide, Full screen still under the bar's last action`);
          await app.send("Emulation.setDeviceMetricsOverride", { width, height: h, deviceScaleFactor: 0, mobile: true });
          await app.until(`Math.round(document.querySelector('section.dlv:has(.dla-html)').getBoundingClientRect().width) === ${width}`, 10_000);
          await sleep(300);
          const now = await app.run(surfaceAt);
          assert.equal(now.where, "bottom", `${width}px: a phone's bottom bar`);
          assert.ok(Math.abs(now.full.r - now.lastAct.r) <= 1.5, `${width}px: Full screen stands under the bar's last action: ${J([now.full, now.lastAct])}`);
          assert.ok(now.rows === 1 && !now.over, `${width}px: one line, nothing past it: ${J(now.boxes)}`);
        }
        await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: true });
        await app.until(`Math.round(document.querySelector('section.dlv:has(.dla-html)').getBoundingClientRect().width) === ${w}`, 10_000);
        await sleep(300);
      }
      {
        // The page's own window: as wide as it is laid out (a desktop's, drawn smaller, on an iPad upright) and the
        // stage's height at that size. A page taller than it scrolls there, under a real wheel; the stage stays put.
        step(`${name}: a page taller than the surface scrolls in its own frame`);
        const win = (await inViewFrames(app, `({ w: innerWidth, h: innerHeight })`, sessions)).filter(Boolean);
        assert.ok(win.some((x) => Math.abs(x.w - seen.stage / seen.scale) <= 1 && Math.abs(x.h - seen.stageH / seen.scale) <= 2), `${name}: its window is the stage, at the size it is drawn: ${J([win, seen.stage, seen.stageH, seen.scale])}`);
        if (seen.scale < 1) assert.ok(win.some((x) => x.w === 1024), `${name}: a desktop's width: ${J(win)}`);
        await inViewFrames(app, `(document.body.style.minHeight = innerHeight * 2 + 'px', scrollTo(0, 0), true)`, sessions);
        const mid = await app.run(`(() => { const r = ${html}.querySelector('.dla-html-live iframe.vfr').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
        let down = [];
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: mid.x, y: mid.y });
        for (let i = 0; i < 20 && !down.some((y) => y > 0); i++) {
          await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: mid.x, y: mid.y, deltaX: 0, deltaY: 240 });
          await sleep(150);
          down = await inViewFrames(app, `Math.round(scrollY)`, sessions);
        }
        const stageTop = await app.run(`${html}.querySelector('.dla-html-live .vpw').scrollTop`);
        assert.ok(down.some((y) => y > 0) && stageTop === 0, `${name}: the page scrolled in its frame, the stage did not: ${J([down, stageTop])}`);
        await inViewFrames(app, `(document.body.style.minHeight = '', scrollTo(0, 0), true)`, sessions);
        await sleep(150);
      }
      if (name === "desktop-dark") {
        step("Mobile: a phone on a stage, centred, an edge and corners of its own");
        await app.run(`${tool("Mobile")}.click()`);
        await app.until(`${html}.querySelector('.dla-html-live iframe.vfr').hasAttribute('data-narrow') && ${tool("Mobile")}.getAttribute('aria-checked') === 'true'`, 10_000);
        await sleep(400);
        const mob = await app.run(`(() => { const f = ${html}.querySelector('.dla-html-live iframe.vfr'), r = f.getBoundingClientRect(), s = ${html}.querySelector('.dla-html-live .vpw').getBoundingClientRect(); return { w: Math.round(r.width), style: f.style.width, centred: Math.abs((r.left - s.left) - (s.right - r.right)) < 3, above: Math.round(r.top - s.top), below: Math.round(s.bottom - r.bottom), staged: ${html}.querySelector('.dla-html-live .vpw').hasAttribute('data-staged'), radius: getComputedStyle(f).borderTopLeftRadius }; })()`);
        console.log(`desktop mobile ${J(mob)}`);
        assert.ok(mob.style === "390px" && mob.centred && mob.staged, `a phone's width, centred on its stage: ${J(mob)}`);
        assert.ok(mob.above === mob.below && mob.above >= 12 && mob.above <= 24 && mob.radius !== "0px", `the surface's height but for the same room above and below it, corners of its own: ${J(mob)}`);
        await snap(app, sessions, join(shots, "surface-desktop-dark-mobile.png"));
        await app.run(`${tool("Desktop")}.click()`);
        await app.until(`!${html}.querySelector('.dla-html-live iframe.vfr').hasAttribute('data-narrow')`, 10_000);
        step("Light: the page drawn again in Light, the track says so");
        await app.run(`${tool("Light")}.click()`);
        await app.until(`${tool("Light")}.getAttribute('aria-checked') === 'true' && ${tool("Dark")}.getAttribute('aria-checked') !== 'true'`, 10_000);
        let seenMode = [];
        for (let i = 0; i < 40 && !seenMode.includes("light"); i++) {
          seenMode = await inViewFrames(app, `document.documentElement.dataset.mode ?? null`, sessions);
          if (!seenMode.includes("light")) await sleep(150);
        }
        assert.ok(seenMode.includes("light"), `the page in Light: ${J(seenMode)}`);
        await snap(app, sessions, join(shots, "surface-desktop-dark-page-light.png"));
        await app.run(`${tool("Dark")}.click()`);
        await app.until(`${tool("Dark")}.getAttribute('aria-checked') === 'true'`, 10_000);
        step("Full screen: the whole bar there, Done gives the keyboard back to the surface's own");
        await app.run(`${tool("Full screen")}.click()`);
        await app.until(`!!document.querySelector('.vhv.vfull iframe.vfr') && !!document.querySelector('.vhv.vfull .vtb')`, 10_000);
        await sleep(300);
        const fs = await app.run(`[...document.querySelectorAll('.vhv.vfull .vh [data-slot=segmented-control-item], .vhv.vfull .vh button')].map((x) => x.textContent.trim() || x.getAttribute('aria-label'))`);
        assert.deepEqual(fs, ["Desktop", "Mobile", "Light", "Dark", "Done"], `full screen keeps its whole bar (no Note: read only here): ${J(fs)}`);
        await snap(app, sessions, join(shots, "surface-desktop-dark-full.png"));
        await app.run(`document.querySelector('.vhv.vfull .vhv-close').click()`);
        await app.until(`!document.querySelector('.vhv.vfull') && document.activeElement === ${tool("Full screen")}`, 10_000);
      }

      step(`${name}: Source, the page's markup as written; its own tools stay where they are, dimmed`);
      const was = await app.run(surfaceAt);
      await app.run(`${tool("Source")}.click()`);
      await app.until(`!${html}.querySelector('iframe') && ${deepText(html)}.includes('getElementById')`, 15_000);
      // Its markup drawn as code (numbered, highlighted), not the plain words shown while the highlighter is read.
      await app.until(`!!${html}.querySelector('.dla-code-host') && !${html}.querySelector('.dla-code-host > pre.fvt')`, 20_000);
      await sleep(200);
      const src = await app.run(deepText(html));
      for (const bit of ["box-sizing", "addEventListener", "<style>"]) assert.ok(src.includes(bit), `${name}: the source says ${bit}`);
      const inSource = await app.run(surfaceAt);
      assert.deepEqual(inSource.checked.slice(0, 1), ["Source"], `${name}: Source in force`);
      assert.deepEqual(inSource.off, ["Desktop", "Mobile", "Light", "Dark", ...(w > 600 ? ZOOMS : []), "Full screen"], `${name}: the page's own tools wait, dimmed: ${J(inSource.off)}`);
      assert.deepEqual(inSource.boxes, was.boxes, `${name}: no tool moves as Source is pressed: Preview is still under the pointer`);
      await snap(app, sessions, join(shots, `surface-${name}-source.png`));
      await app.run(`${tool("Preview")}.click()`);
      await app.until(`!!${html}.querySelector('.dla-html-live iframe.vfr')`, 10_000);
      if (name === "desktop-light") {
        // Review 1 round 2 P2-A: a room just over 560px, where scrollbars take room (15px). A desktop's page drawn smaller
        // once kept a gutter in its stage: Desktop lost the gutter's width to 551px (Mobile), Mobile won it back to 566px
        // (Desktop), a frame at a time. The stage keeps no gutter now (the page scrolls in its own frame), so the room is
        // one width whichever is drawn, and the deadband holds it besides: it settles once and stays.
        step("a 566px room where scrollbars take room: its width settles and stays");
        await app.run(`(() => { const st = document.createElement('style'); st.id = 'zz-gutter'; st.textContent = '::-webkit-scrollbar{width:15px;height:15px}::-webkit-scrollbar-thumb{background:#888}'; document.head.append(st); const l = ${html}.querySelector('.dla-html-live'); l.style.width = '566px'; l.style.flex = '1 1 auto'; l.style.alignSelf = 'flex-start'; return true; })()`);
        await sleep(800);
        const samples = [];
        for (let i = 0; i < 10; i++) {
          samples.push(await app.run(`(() => { const f = ${html}.querySelector('.dla-html-live iframe.vfr'); return { narrow: f.hasAttribute('data-narrow'), scale: f.dataset.scale ?? null, room: ${html}.querySelector('.dla-html-live .vpw').clientWidth }; })()`));
          await sleep(50);
        }
        console.log(`566 room ${J(samples)}`);
        assert.ok(samples.every((x) => x.room === 566), `the room is the one meant, no gutter taken from it: ${J(samples)}`);
        assert.equal(new Set(samples.map((x) => `${x.narrow}|${x.scale}`)).size, 1, `settled, never flipping: ${J(samples)}`);
        await app.run(`(document.getElementById('zz-gutter')?.remove(), ${html}.querySelector('.dla-html-live').removeAttribute('style'), true)`);
      }
    }
    assert.deepEqual(ERRORS(app), [], "no errors on the console");
    console.log(`shots: ${shots}`);
  } finally {
    await app.close();
  }
});

// ---- Review 1 P1: the live page moved between the Side Panel and Expanded where the browser has no moveBefore ----

test("a hub web page beside its thread, Expanded and back, where moving the surface reloads its frame (WebKit): drawn afresh, never closed", { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 240_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd } = await import("./deliverables-seed.mjs");
  const { loadMany } = await import("./ts.mjs");
  const DRAFTS_STUB = { "../drafts": 'const draftOf = () => ""; const keepDraft = () => {}; const newDraftKey = (p) => `new:${p ?? "home"}`; const keepDictated = () => {};' };
  const [briefs, brief] = await loadMany(["deliverables/threadBrief", "thread/brief"], DRAFTS_STUB);
  const shots = process.env.PAGE_KIND_SHOTS || mkdtempSync(join(tmpdir(), "page-kind-shots-"));
  mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  const sessions = new Map();
  try {
    const project = app.world.projects[0];
    const page = madePage(cmd, app.hub, project, "Design board", "html", HTML_PAGE);
    assert.ok(page, "the page");
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    // A thread started from the page, its first message the page's brief: its chip opens the page beside the thread.
    const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "About the design board", harness: "claude-code" }).answer`);
    assert.ok(made.ok, J(made));
    const thread = made.output.row.id;
    const text = brief.withBrief("Tighten the board", briefs.deliverableBrief({ project, deliverable: page, name: "Design board.html", refLabel: "Page" }));
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(thread)}, text: ${J(text)} }).answer`);
    assert.ok(sent.ok, J(sent));
    // As WebKit is (the desktop app, iPadOS and iOS, Safari): no moveBefore, so a move re-inserts the surface's node.
    assert.equal(await app.run(`(delete Element.prototype.moveBefore, typeof document.body.moveBefore)`), "undefined", "no moveBefore");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    // The chip on the hub's own copy of the first message (`[data-k]`), never on the bubble drawn as sent ahead of it
    // (`.me-snt`): a send made from here may be drawn as sent for a moment, until the thread's row says no turn takes it
    // yet (`takesNow`, pending.ts: the bubble goes), and is drawn afresh as its copy, a new node, once it is in the
    // transcript. The copy's chip stays.
    const chip = `document.querySelector('.th article.me[data-k]:not(.me-snt) ul.brs-c button.acb')`;
    await app.until(`!!${chip}`, 45_000).catch(async (e) => {
      console.log(`no chip: ${J(await app.run(`({ hash: location.hash, th: !!document.querySelector('.th'), me: [...document.querySelectorAll('.th article.me')].map((a) => [a.className, a.getAttribute('data-k'), a.innerText.slice(0, 200)]) })`))}`);
      throw e;
    });
    const live = (where) => `document.querySelector(${J(`${where} .dla-html-live iframe.vfr`)})`;
    /** The page's own script ran in a frame of it now (each move draws a new one), and nothing closed it. */
    const alive = async (where, label) => {
      await app.until(`!!${live(where)}`, 20_000);
      let said = [];
      for (let i = 0; i < 60 && !said.includes(RAN); i++) {
        said = await inViewFrames(app, `document.getElementById('out')?.textContent ?? null`, sessions);
        if (!said.includes(RAN)) await sleep(250);
      }
      assert.ok(said.includes(RAN), `${label}: its script ran: ${J(said)}`);
      // Long enough for a frame reloaded under it to have said it left (the old view would close on it).
      await sleep(1500);
      const seen = await app.run(`({ gone: [...document.querySelectorAll('.dla-html-live .vgo')].map((p) => p.textContent.trim()), frames: document.querySelectorAll('.dla-html-live iframe.vfr').length, sandbox: ${live(where)}?.getAttribute('sandbox') ?? null })`);
      console.log(`${label} ${J(seen)}`);
      assert.deepEqual(seen.gone, [], `${label}: never "tried to open another page"`);
      assert.equal(seen.frames, 1, `${label}: one live frame`);
      assert.equal(seen.sandbox, "allow-scripts", `${label}: scripts alone`);
    };
    const mark = (where) => app.run(`(window.__liveFrame = ${live(where)}, true)`);
    const fresh = (where) => app.run(`${live(where)} !== window.__liveFrame`);

    step("beside the thread (the Side Panel)");
    // Found and pressed in one evaluation: a redraw between finding it and pressing it never presses nothing.
    assert.equal(await app.until(`(() => { const b = ${chip}; if (!b) return false; b.click(); return true; })()`, 10_000), true, "the copy's chip, pressed");
    await app.until(`!!document.querySelector('.dlp section.dlv[data-placement=panel]')`, 20_000);
    await alive(".dlp section.dlv", "beside");
    // Beside a thread: one line under the bar, on the bar's own left edge (where the file's name starts). The
    // surface's own Expand, in the bar just above, is the one way to more room: one glyph for it, never two stacked.
    const row = await app.run(surfaceAt);
    console.log(`beside row ${J(row)}`);
    assert.equal(row.where, "row", "in the row under the Side Panel's bar");
    assert.deepEqual(row.labels, ["Preview", "Source", "Desktop", "Mobile", "Light", "Dark", ...(row.surface.w >= 374 ? ZOOMS : [])], "every tool on the panel's one line; Full screen is Expanded's");
    assert.equal(row.rows, 1, `one line, never two: ${J(row.boxes)}`);
    assert.equal(row.over, false, "nothing past the row");
    assert.equal(row.ownRow, 0, "no row of the page's own in its view");
    assert.equal(await app.run(`document.querySelectorAll('.dlp .dla-html-live :is(.vh, .vtb, .vpk)').length`), 0, "no bar of the view's own");
    assert.ok(Math.abs(row.tracks[0].l - row.title.l) <= 1.5 && Math.abs(row.lead.l - row.title.l) <= 0.5, `the tools start where the file's name does (the bar's first mark): ${J([row.tracks[0], row.title, row.lead])}`);
    assert.equal(await app.run(`document.querySelectorAll('.dlp section.dlv :is(.dlv-bar, .dlv-tool-row) [aria-label="Expand"], .dlp section.dlv :is(.dlv-bar, .dlv-tool-row) [aria-label="Full screen"]').length`), 1, "one way to more room, in the bar");
    // A narrow panel draws the page at its own whole width, edge to edge: never a phone with a sliver either side.
    const fit = await app.run(`(() => { const s = document.querySelector('.dlp .dla-html-live .vpw'), f = s.querySelector('iframe.vfr'); return { stage: s.clientWidth, frame: Math.round(f.getBoundingClientRect().width), narrow: f.hasAttribute('data-narrow'), staged: s.hasAttribute('data-staged'), styleW: f.style.width }; })()`);
    console.log(`beside fit ${J(fit)}`);
    assert.ok(fit.narrow && (fit.stage >= 486 ? fit.staged && fit.styleW === "390px" : !fit.staged && Math.abs(fit.frame - fit.stage) < 2), `Mobile in a panel: the panel's whole width, or a phone on its stage: ${J(fit)}`);
    await snap(app, sessions, join(shots, "surface-sidepanel-dark.png"));
    await mark(".dlp section.dlv");

    step("Expanded: the same surface moved, its frame drawn afresh");
    await app.run(`[...document.querySelectorAll('section.dlv .dlv-bar button')].find((b) => b.getAttribute('aria-label') === 'Expand').click()`);
    await app.until(`!!document.querySelector('section.dlv[data-placement=fullpage]')`, 15_000);
    await alive("section.dlv[data-placement=fullpage]", "Expanded");
    assert.equal(await fresh("section.dlv[data-placement=fullpage]"), true, "a frame of its own after the move");
    const wide = await app.run(surfaceAt);
    assert.deepEqual(wide.labels, ["Preview", "Source", "Desktop", "Mobile", "Light", "Dark", ...(wide.surface.w >= 414 ? ZOOMS : []), "Full screen"], "Expanded: Full screen with the rest");
    assert.equal(wide.where, "bar", "in the bar itself: no line under it at this width");
    await snap(app, sessions, join(shots, "surface-expanded-from-sidepanel-dark.png"));
    await mark("section.dlv[data-placement=fullpage]");

    step("back beside the thread");
    const beside = await app.run(`(() => { const b = [...document.querySelectorAll('section.dlv .dlv-bar button')].find((x) => x.getAttribute('aria-label') === 'Show beside the thread'); if (!b) return false; b.click(); return true; })()`);
    if (!beside) await app.run(`history.back()`);
    console.log(`back by ${beside ? "Show beside the thread" : "Back"}`);
    await app.until(`!!document.querySelector('.dlp section.dlv[data-placement=panel]')`, 15_000);
    await alive(".dlp section.dlv", "beside again");
    assert.equal(await fresh(".dlp section.dlv"), true, "a frame of its own after the move back");
    assert.deepEqual(ERRORS(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});
