// A reply read flat and whole (md/Words.tsx, design/thread-reading.css), in the real app in a headless Chrome: words
// mounted as a thread's reply are, at 1440 with a mouse and 390 with a finger, Dark and Light:
//
//   - a table drawn with no box (no border, no radius, no fill), its columns of figures set to the end, digit under
//     digit, heading and all; its first column and a column of words left to the start;
//   - a long code block cut at its height with "Show all N lines" under it, a 36px (44px to a finger) target; Show all
//     draws every line with no scroller of its own, Show less cuts it again, and a repaint keeps it open, its button
//     never gone from the page meanwhile;
//   - a block a few lines past its height drawn whole, nothing to press; a short one left be;
//   - a block wrapped, or its pane narrowed, until it stands past its height: cut in the same way, never a scroller of
//     its own, and back as it was once unwrapped or widened, the thread's scroll at its end never moved by the reading;
//   - a block still arriving whole at every length, cut once when the words are all in.
//
// The pure parts are test/thread-reading-units.test.mjs.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp, saidSince } from "./browser.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);

const TABLE = "| Item | Cost | Share | Where |\n|---|---|---|---|\n| Hosting | $45.00 | -3% | 10.20.4.7 |\n| Domains | $9.50 | 12% | 83.110.12.9 |\n| Mail | $120.00 | 1.2% | 10.20.4.8 |\n";
const fence = (n) => "```ts\n" + Array.from({ length: n }, (_, i) => `const line${i} = ${i};`).join("\n") + "\n```\n";

let app;
// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  // A hub that keeps how the app looks, for long lines wrapped everywhere.
  const was = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "appearance_customization" });
  try {
    app = await openApp({ width: 1440, height: 900, signal: stop.signal });
  } finally {
    if (was === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = was;
  }
});
after(async () => {
  await app?.close();
  stop.abort();
});

async function setMode(mode) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
  await app.until(`typeof __pillWords !== 'undefined' && !!document.querySelector('.bd .pd') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
}
async function setSize(width, height) {
  const phone = width <= 600;
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: phone });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: phone });
  await app.send("Emulation.setEmulatedMedia", {
    features: phone
      ? [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }]
      : [{ name: "hover", value: "hover" }, { name: "any-hover", value: "hover" }, { name: "pointer", value: "fine" }, { name: "any-pointer", value: "fine" }],
  });
  await app.until(`innerWidth === ${width} && document.querySelector('.pd')?.classList.contains('phn') === ${phone}`);
}

/**
 * Words mounted as a thread's reply (in its turns, `.th .msgs`), inside the app's frame (under `.bd`, as every reply is).
 * The `.th` is inside the host, never the frame's own child: a phone's Home hides the frame's `.th` (app.css,
 * `.phn.side>:is(.main,.th)`). `reply: false`: words in the thread's pane outside its turns (a page beside it).
 */
const mount = (text, { reply = true, live = false } = {}) =>
  app.run(`(() => {
    for (const h of document.querySelectorAll('.tr-host')) h.remove();
    const host = document.createElement('div');
    host.className = 'tr-host';
    host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--u-ground)';
    const th = document.createElement('div');
    th.className = 'th';
    const col = document.createElement('div');
    col.className = 'tr-col';
    col.style.cssText = 'max-width:720px;margin:0 auto;display:grid;grid-template-columns:minmax(0,1fr)';
    if (${reply}) {
      const msgs = document.createElement('div');
      msgs.className = 'msgs';
      msgs.append(col);
      th.append(msgs);
    } else th.append(col);
    host.append(th);
    document.querySelector('.bd .pd').append(host);
    window.__tr?.stop();
    window.__tr = __pillWords.mount(col, { text: ${J(text)}, live: ${live} });
    return true;
  })()`);
const ROOT = `document.querySelector('.tr-host [data-markdown=root]')`;
const laid = () => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => r(true), 50))))`);

const TABLE_SHAPE = `(() => {
  const box = document.querySelector('.tr-host .pz-tw'), cs = getComputedStyle(box);
  const col = (i) => [...box.querySelectorAll('tr')].map((tr) => { const c = tr.children[i]; return { fig: c.hasAttribute('data-fig'), align: getComputedStyle(c).textAlign, nums: getComputedStyle(c).fontVariantNumeric }; });
  return { border: cs.borderTopWidth, radius: cs.borderTopLeftRadius, bg: cs.backgroundColor, cols: [0, 1, 2, 3].map(col) };
})()`;

/** Each code block: cut or whole, its button, and whether its pre still hides lines. */
const BLOCKS = `[...document.querySelectorAll('.tr-host [data-markdown=code-block]')].map((b) => {
  const pre = b.querySelector(':scope > pre'), m = b.querySelector(':scope > .pz-more');
  const r = m?.getBoundingClientRect(), br = b.getBoundingClientRect();
  const words = document.createRange();
  if (m) words.selectNodeContents(m);
  const edge = pre.getBoundingClientRect().left + parseFloat(getComputedStyle(pre).paddingLeft);
  return {
    cut: b.hasAttribute('data-cut'), whole: b.hasAttribute('data-whole'),
    hides: pre.scrollHeight - pre.clientHeight, height: pre.clientHeight, line: parseFloat(getComputedStyle(pre).lineHeight),
    more: m ? { says: m.textContent, expanded: m.getAttribute('aria-expanded'), h: Math.round(r.height), inside: r.left >= br.left - 0.5 && r.right <= br.right + 0.5, radius: getComputedStyle(m).borderTopLeftRadius, off: Math.round((words.getBoundingClientRect().left - edge) * 10) / 10 } : null,
    count: b.querySelectorAll(':scope > .pz-more').length,
  };
})`;

/**
 * The words mounted told anew as `text`, and each code block as the paint of them left it: read before any frame is drawn
 * (none is given to the page meanwhile). `said`: what the new words end on.
 */
const repaint = (text, said) =>
  app.run(`(async () => {
    const raf = window.requestAnimationFrame, held = [];
    window.requestAnimationFrame = (f) => -held.push(f);
    try {
      window.__tr.set({ text: ${J(text)} });
      for (let i = 0; i < 200 && !${ROOT}.textContent.includes(${J(said)}); i++) await new Promise((r) => setTimeout(r, 5));
      if (!${ROOT}.textContent.includes(${J(said)})) throw new Error('the words were never drawn again');
      return ${BLOCKS};
    } finally {
      window.requestAnimationFrame = raf;
      for (const f of held) raf.call(window, f);
    }
  })()`);

for (const [mode, width, height] of [
  ["ink", 1440, 900],
  ["paper", 1440, 900],
  ["ink", 390, 844],
  ["paper", 390, 844],
]) {
  test(`${mode} @${width}: a table has no box and its figures stand to the end; a long code block reads whole on asking`, async () => {
    await setMode(mode);
    await setSize(width, height);
    const at = `${mode} @${width}`;

    step(`${at}: a table`);
    await mount(`The bill:\n\n${TABLE}`);
    await app.until(`!!document.querySelector('.tr-host .pz-tw table tbody tr')`, 20_000);
    await laid();
    const t = await app.run(TABLE_SHAPE);
    assert.equal(t.border, "0px", `${at}: no box round a table: ${J(t)}`);
    assert.equal(t.radius, "0px", `${at}: no box's corners: ${J(t)}`);
    assert.equal(t.bg, "rgba(0, 0, 0, 0)", `${at}: no fill behind a table: ${J(t)}`);
    for (const i of [1, 2]) {
      assert.ok(t.cols[i].every((c) => c.fig && (c.align === "end" || c.align === "right") && c.nums.includes("tabular-nums")), `${at}: column ${i} set to the end, digit under digit: ${J(t.cols[i])}`);
    }
    for (const i of [0, 3]) assert.ok(t.cols[i].every((c) => !c.fig && c.align !== "end" && c.align !== "right"), `${at}: column ${i} to the start: ${J(t.cols[i])}`);

    step(`${at}: a long code block, a short one`);
    await mount(`Long:\n\n${fence(160)}\nShort:\n\n${fence(3)}`);
    await app.until(`document.querySelectorAll('.tr-host [data-markdown=code-block]').length === 2 && !!document.querySelector('.tr-host .pz-more')`, 20_000);
    await laid();
    let [long, short] = await app.run(BLOCKS);
    assert.equal(long.cut, true, `${at}: a long block is cut: ${J(long)}`);
    assert.ok(long.hides > 0, `${at}: it is cut at its height: ${J(long)}`);
    assert.equal(long.more?.says, "Show all 160 lines", `${at}: it says how long it is: ${J(long)}`);
    assert.equal(long.more.expanded, "false");
    assert.ok(long.more.h >= (width <= 600 ? 44 : 36), `${at}: Show all is a ${long.more.h}px target`);
    assert.ok(long.more.inside, `${at}: Show all stands inside its block`);
    assert.ok(Math.abs(long.more.off) <= 0.5, `${at}: Show all's words stand on the code's own edge (${long.more.off}px off it)`);
    const keyed = await app.run(`(() => { const m = document.querySelector('.tr-host .pz-more'), bg = () => getComputedStyle(m).backgroundColor; const rest = bg(); m.focus({ preventScroll: true, focusVisible: true }); const on = bg(), ring = getComputedStyle(m).outlineStyle; m.blur(); return { rest, on, ring }; })()`);
    assert.ok(keyed.rest === "rgba(0, 0, 0, 0)" && keyed.on !== keyed.rest && keyed.ring === "none", `${at}: the keyboard on Show all tints it, with no ring: ${J(keyed)}`);
    assert.ok(parseFloat(long.more.radius) >= long.more.h / 2, `${at}: Show all is a pill (${long.more.radius} on ${long.more.h}px)`);
    assert.deepEqual([short.cut, short.whole, short.more, short.count], [false, false, null, 0], `${at}: a short block is left be: ${J(short)}`);

    step(`${at}: Show all, a repaint, Show less`);
    await app.run(`(document.querySelector('.tr-host .pz-more').click(), true)`);
    await laid();
    [long] = await app.run(BLOCKS);
    assert.equal(long.whole, true, `${at}: shown whole: ${J(long)}`);
    assert.equal(long.cut, false);
    assert.ok(long.hides <= 1, `${at}: every line drawn, no scroller of its own: ${J(long)}`);
    assert.equal(long.more?.says, "Show less");
    assert.equal(long.more.expanded, "true");
    assert.equal(long.count, 1, `${at}: one button`);

    // More words stream in under it: the block is drawn again and stays whole, its button with it before any frame.
    let now = await repaint(`Long:\n\n${fence(160)}\nShort:\n\n${fence(3)}\nAnd one more line of words.`, "one more line of words");
    assert.deepEqual([now[0].whole, now[0].more?.says, now[0].count, now[1].count], [true, "Show less", 1, 0], `${at}: drawn again, Show less is there before the next frame: ${J(now)}`);
    await app.until(`${ROOT}?.textContent.includes('one more line of words')`, 20_000);
    await laid();
    [long] = await app.run(BLOCKS);
    assert.equal(long.whole, true, `${at}: a repaint keeps it whole: ${J(long)}`);
    assert.equal(long.more?.says, "Show less");

    await app.run(`(document.querySelector('.tr-host .pz-more').click(), true)`);
    await laid();
    [long] = await app.run(BLOCKS);
    assert.deepEqual([long.cut, long.whole, long.more?.says], [true, false, "Show all 160 lines"], `${at}: Show less cuts it again: ${J(long)}`);
    // How many lines a cut block shows, for the block a few lines past it below.
    const shown = Math.round(long.height / long.line);

    // Drawn again while it is cut, as when the highlighter comes: Show all is there at once, and presses.
    now = await repaint(`Long:\n\n${fence(160)}\nShort:\n\n${fence(3)}\nAnd a last line of words.`, "a last line of words");
    assert.deepEqual([now[0].cut, now[0].more?.says, now[0].more?.expanded, now[0].count, now[1].count], [true, "Show all 160 lines", "false", 1, 0], `${at}: drawn again, Show all is there before the next frame: ${J(now)}`);
    await laid();
    await app.run(`(document.querySelector('.tr-host .pz-more').click(), true)`);
    await laid();
    [long] = await app.run(BLOCKS);
    assert.deepEqual([long.whole, long.more?.says], [true, "Show less"], `${at}: Show all opens it: ${J(long)}`);

    step(`${at}: a block a few lines past its height`);
    await mount(`Just over:\n\n${fence(shown + 3)}`);
    await app.until(`document.querySelectorAll('.tr-host [data-markdown=code-block]').length === 1`, 20_000);
    await laid();
    const [over] = await app.run(BLOCKS);
    assert.deepEqual([over.whole, over.cut, over.more], [true, false, null], `${at}: ${shown + 3} lines in a ${shown}-line height: whole, nothing to press: ${J(over)}`);
    assert.ok(over.hides <= 1, `${at}: every line drawn: ${J(over)}`);

    step(`${at}: the same words outside a thread's turns are left as their own sheets draw them`);
    await mount(`The bill:\n\n${TABLE}\nLong:\n\n${fence(160)}`, { reply: false });
    await app.until(`!!document.querySelector('.tr-host .pz-tw table tbody tr') && document.querySelectorAll('.tr-host [data-markdown=code-block]').length === 1`, 20_000);
    await laid();
    const away = await app.run(`(() => ({ figs: document.querySelectorAll('.tr-host [data-fig]').length, more: document.querySelectorAll('.tr-host .pz-more').length, cut: document.querySelectorAll('.tr-host [data-cut], .tr-host [data-whole]').length }))()`);
    assert.deepEqual(away, { figs: 0, more: 0, cut: 0 }, `${at}: no figures marked, no code folded: ${J(away)}`);
    await app.run(`(() => { window.__tr?.stop(); window.__tr = null; for (const h of document.querySelectorAll('.tr-host')) h.remove(); return true; })()`);
  });
}

/** `n` lines of about 80 letters: one row each in a wide pane, several in a narrow one or once wrapped there. */
const wide = (n, letters = 80) => "```ts\n" + Array.from({ length: n }, (_, i) => `const line${i} = "${"word ".repeat(Math.ceil(letters / 5)).slice(0, letters - 18)}";`).join("\n") + "\n```\n";
const wrapPress = () => app.run(`(document.querySelector('.tr-host [data-markdown=code-block] button.u-wrap').click(), true)`);
const colWidth = (px) => app.run(`(document.querySelector('.tr-col').style.maxWidth = '${px}px', true)`);
/** A block that stands past its height is cut or whole: its `pre` never scrolls up and down by itself. */
const SCROLLER = `[...document.querySelectorAll('.tr-host [data-markdown=code-block]>pre')].some((p) => p.scrollHeight - p.clientHeight > 1 && getComputedStyle(p).overflowY !== 'hidden')`;
const ready = () => app.until(`!!document.querySelector('.tr-host [data-markdown=code-block] button.u-wrap')`, 20_000);

for (const [width, height] of [[1440, 900], [390, 844]]) {
  test(`@${width}: a wrapped block, or one in a narrower pane, is cut again, never a scroller of its own`, async () => {
    await setMode("ink");
    await setSize(width, height);
    await app.listen();
    const since = saidSince(app.said);

    step(`@${width}: Wrap`);
    // Lines four panes long: sixteen fit unwrapped, and stand far past the block's height wrapped.
    await mount(`Long lines:\n\n${wide(16, 400)}`);
    await ready();
    await laid();
    let [b] = await app.run(BLOCKS);
    assert.deepEqual([b.cut, b.whole, b.more], [false, false, null], `@${width}: sixteen lines fit: ${J(b)}`);
    // Read in the press itself, before a frame is drawn.
    const [now, scrolls] = await app.run(`(() => { document.querySelector('.tr-host [data-markdown=code-block] button.u-wrap').click(); return [${BLOCKS}, ${SCROLLER}]; })()`);
    assert.deepEqual([now[0].cut, now[0].whole, now[0].more?.says], [true, false, "Show all 16 lines"], `@${width}: wrapped past its height, it is cut at once: ${J(now[0])}`);
    assert.equal(scrolls, false, `@${width}: no scroller inside the thread's own`);
    await laid();
    [b] = await app.run(BLOCKS);
    assert.deepEqual([b.cut, b.count], [true, 1], `@${width}: and stays so: ${J(b)}`);
    await app.run(`(document.querySelector('.tr-host .pz-more').click(), true)`);
    await laid();
    [b] = await app.run(BLOCKS);
    assert.deepEqual([b.whole, b.more?.says], [true, "Show less"]);
    assert.ok(b.hides <= 1, `@${width}: every wrapped row drawn: ${J(b)}`);
    await app.run(`(document.querySelector('.tr-host .pz-more').click(), true)`);
    await wrapPress();
    await laid();
    [b] = await app.run(BLOCKS);
    assert.deepEqual([b.cut, b.whole, b.more], [false, false, null], `@${width}: unwrapped, it fits again, nothing to press: ${J(b)}`);

    step(`@${width}: the pane resized`);
    const [broad, narrow] = width > 600 ? [720, 260] : [358, 120];
    await mount(`Lines a pane long:\n\n${wide(16, width > 600 ? 80 : 34)}`);
    await ready();
    await wrapPress();
    await laid();
    [b] = await app.run(BLOCKS);
    assert.deepEqual([b.cut, b.more], [false, null], `@${width}: wrapped in a broad pane, a row a line: ${J(b)}`);
    await colWidth(narrow);
    await laid();
    [b] = await app.run(BLOCKS);
    assert.deepEqual([b.cut, b.more?.says], [true, "Show all 16 lines"], `@${width}: narrowed, a line takes several rows and it is cut: ${J(b)}`);
    assert.equal(await app.run(SCROLLER), false);
    await colWidth(broad);
    await laid();
    [b] = await app.run(BLOCKS);
    assert.deepEqual([b.cut, b.whole, b.more], [false, false, null], `@${width}: widened, as it was: ${J(b)}`);

    step(`@${width}: a whole block at the thread's end, read again`);
    const line = b.line, shown = Math.round(448 / line);
    await mount(`${"Words above it.\n\n".repeat(60)}${fence(shown + 3)}`);
    await ready();
    await laid();
    [b] = await app.run(BLOCKS);
    assert.deepEqual([b.whole, b.more], [true, null], `@${width}: a few lines over: ${J(b)}`);
    const held = await app.run(`(() => { const h = document.querySelector('.tr-host'); h.style.overflowAnchor = 'none'; h.scrollTop = h.scrollHeight; const was = h.scrollTop; document.querySelector('.tr-host button.u-wrap').click(); return [was, h.scrollTop]; })()`);
    assert.ok(held[0] > 0);
    assert.equal(held[1], held[0], `@${width}: the scroll at its end is not moved by the reading`);

    step(`@${width}: long lines wrapped everywhere, in Settings`);
    // A few lines over unwrapped (whole), far over wrapped (cut): cut, it stands as tall either way, so only being told
    // of the choice folds it again.
    await mount(`Long lines:\n\n${wide(shown + 3, 400)}`);
    await ready();
    await laid();
    const few = (await app.run(BLOCKS))[0];
    assert.deepEqual([few.cut, few.whole, few.more], [false, true, null], `@${width}: a few lines over: ${J(few)}`);
    const everywhere = (on) => app.run(`__pillAppearance.changeAppearance({ code_wrap: ${on || null} }).then(() => true)`);
    const WRAPPED = `document.querySelector('.tr-host [data-markdown=code-block]').hasAttribute('data-wrap')`;
    await app.until(`__pillAppearance.offered() === true`, 30_000);
    try {
      await everywhere(true);
      await app.until(WRAPPED, 10_000);
      await laid();
      [b] = await app.run(BLOCKS);
      assert.deepEqual([b.cut, b.whole, b.more?.says], [true, false, `Show all ${shown + 3} lines`], `@${width}: wrapped, it is cut: ${J(b)}`);
    } finally {
      await everywhere(false);
    }
    await app.until(`!${WRAPPED}`, 10_000);
    await laid();
    [b] = await app.run(BLOCKS);
    assert.deepEqual([b.cut, b.whole, b.more], [false, true, null], `@${width}: unwrapped, whole again, nothing to press: ${J(b)}`);

    const loops = since().filter((s) => /ResizeObserver loop/.test(s.text));
    assert.deepEqual(loops, [], J(loops.slice(0, 5)));
    await app.run(`(() => { window.__tr?.stop(); window.__tr = null; for (const h of document.querySelectorAll('.tr-host')) h.remove(); return true; })()`);
  });

  test(`@${width}: a block still arriving is whole at every length, and is cut once, when the words are all in`, async () => {
    await setMode("ink");
    await setSize(width, height);
    // The fence is open until its last line is in.
    const upTo = (n) => `Long:\n\n${fence(120)}`.split("\n").slice(0, n + 3).join("\n");
    await mount(upTo(4), { live: true });
    await ready();
    await laid();
    let last = 0;
    for (const n of [10, 24, 27, 30, 34, 60, 120]) {
      // Read as soon as the piece is drawn, before a frame: never shorter for the moment, which would clamp the scroll.
      const [now] = await app.run(`(async () => { window.__tr.set({ text: ${J(upTo(n))}, live: true }); for (let i = 0; i < 3; i++) await Promise.resolve(); return ${BLOCKS}; })()`);
      assert.ok(now.whole && now.hides <= 1 && now.height > last, `@${width}: ${n} lines in, whole before the next frame: ${J({ last, now })}`);
      await laid();
      const [b] = await app.run(BLOCKS);
      assert.deepEqual([b.cut, b.whole, b.more], [false, true, null], `@${width}: ${n} lines in: ${J(b)}`);
      assert.ok(b.hides <= 1 && b.height > last, `@${width}: ${n} lines in, it only grows, no scroller of its own: ${J({ last, b })}`);
      last = b.height;
    }
    await app.run(`(window.__tr.set({ text: ${J(`Long:\n\n${fence(120)}`)}, live: false }), true)`);
    await laid();
    const [b] = await app.run(BLOCKS);
    assert.deepEqual([b.cut, b.whole, b.more?.says], [true, false, "Show all 120 lines"], `@${width}: all in: ${J(b)}`);

    // The turns' own scroller, as a thread has it: at its end the block is cut; scrolled up into its later lines, those
    // lines stay where they are, and Show less cuts it. The same with nothing after the block: the reply ends on its fence.
    for (const [up, onFence] of [[false, false], [true, false], [true, true]]) {
      const all = onFence ? upTo(115) : `Long:\n\n${fence(120)}\n${"Words after it.\n\n".repeat(60)}`;
      const last = onFence ? `Long:\n\n${fence(120)}` : `${all}The last words.`;
      await mount(all, { live: true });
      await ready();
      await laid();
      const PANE = `document.querySelector('.tr-host .msgs')`;
      await app.run(`(() => { const m = ${PANE}; m.style.cssText = 'height:500px;max-height:500px;overflow-y:auto;overflow-anchor:none'; m.scrollTop = ${up} ? document.querySelector('.tr-host pre').offsetTop + 900 : m.scrollHeight; return true; })()`);
      await laid();
      const PLACE = `(() => { const m = ${PANE}, p = document.querySelector('.tr-host pre'); return Math.round(p.getBoundingClientRect().top - m.getBoundingClientRect().top); })()`;
      const was = await app.run(PLACE);
      // Where the reader is as the last words come: at the end, or with the block's later lines on screen.
      const HERE = `(() => { const m = ${PANE}, p = document.querySelector('.tr-host pre'), b = p.parentElement; return { gap: Math.round(m.scrollHeight - m.scrollTop - m.clientHeight), top: Math.round(m.scrollTop), h: m.scrollHeight, view: m.clientHeight, pre: Math.round(p.getBoundingClientRect().top - m.getBoundingClientRect().top), preH: p.clientHeight, whole: b.hasAttribute('data-whole'), live: !!document.querySelector('.tr-host [data-streaming]') }; })()`;
      const here = await app.run(HERE);
      assert.ok(here.live && here.whole && (up ? here.gap > 100 && here.pre < -500 : here.gap <= 2), `@${width}: ${up ? "scrolled up into it" : "at the end"}: ${J(here)}`);
      // Read as soon as the last words are drawn, before a frame, as the long list may: the block no shorter for it.
      const drawn = await app.run(`(async () => { window.__tr.set({ text: ${J(last)}, live: false }); for (let i = 0; i < 3; i++) await Promise.resolve(); return { live: !!document.querySelector('.tr-host [data-streaming]'), place: ${PLACE}, h: document.querySelector('.tr-host pre').clientHeight }; })()`);
      assert.ok(!drawn.live && drawn.h >= here.preH, `@${width}: the last words drawn, the block as tall as it was: ${J({ here, drawn })}`);
      if (up) assert.equal(drawn.place, was, `@${width}: ${onFence ? "ending on its fence" : "words after it"}: the lines read are where they were before the next frame`);
      await laid();
      const [b2] = await app.run(BLOCKS);
      if (!up) {
        assert.deepEqual([b2.cut, b2.more?.says], [true, "Show all 120 lines"], `@${width}: followed to its end, cut: ${J(b2)}`);
        continue;
      }
      assert.deepEqual([b2.cut, b2.whole, b2.more?.says], [false, true, "Show less"], `@${width}: being read, whole: ${J({ here, after: await app.run(HERE), b2 })}`);
      assert.equal(await app.run(PLACE), was, `@${width}: the lines read stay where they are`);
      await app.run(`(document.querySelector('.tr-host .pz-more').click(), true)`);
      await laid();
      assert.equal((await app.run(BLOCKS))[0].cut, true, `@${width}: Show less cuts it`);
    }
    await app.run(`(() => { window.__tr?.stop(); window.__tr = null; for (const h of document.querySelectorAll('.tr-host')) h.remove(); return true; })()`);
  });
}
