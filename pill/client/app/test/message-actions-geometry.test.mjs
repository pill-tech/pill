// The message action rows' geometry (message-actions.css), against a real hub and the stand-in node: a finished reply's
// Copy and Fork (`.ag-tl`) and a member's Copy, Edit and Fork (`.me-tl`) at desktop 1440x900 with a mouse, iPad
// 1376x1032 and 834x1194 and phone 390x844 with a finger, and the iPad landscape with a trackpad.
// - Where a pointer hovers, an earlier turn's row takes no room at rest (12px to a system row, 20px to a turn) and
//   shows over the gap on hover, nothing moving; the last turn's row and every row where nothing hovers stay in the flow.
// - The reply's first icon starts where its words do; the message's last icon ends where the bubble's words do.
// - The icons sit as one group: 28px centre to centre with a mouse and on the phone; on an iPad 32px, the closest two
//   44px finger targets can be drawn with the list's 8px gutter (layout-lint: boxes share no more than 4px, never cut).
// - The words' last line to the icons and the last reply's icons to the composer are a glyph's rhythm, not a gulf.
// - An earlier reply's hover row stands clear of the next turn's mark (Home's picture, a guest's mark or pal, a project
//   thread's plain mark), whether that turn runs or has ended, after words and after work, at every density; and every
//   header is as tall before Read aloud comes to it as after, all of its line on one middle.
// - A finger's targets keep their 44x44, whole inside the list, and layout-lint's floors and overlap rule find nothing
//   on these rows. A hover pill is centred on its icon.
// The stylesheet is read as source; the page is measured in a real browser when CHROME is set.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SIG } from "./dictation-inputs-lib.mjs";
import { ADD_SYS_ROW, AS_GUEST, AS_LISTENING, END_IN_WORK, GEOMETRY_EXPR, HEAD_EXPR, HIDE_BETWEEN, MARK_UNDER_EXPR, OPEN_WORK, OVERLAY_EXPR, ROW_CONTROL, TO_END, TRACKPAD_FLAGS, VIEWS, WORK_ALIGN_EXPR, WORK_ROW_EXPR, bringIn, byKey, drawTurn, homeTurns, pointAt, projectTurns, setView } from "./message-actions-geometry.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const HUB = resolve(here, "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const live = !!process.env.CHROME;

test("message-actions.css: the rows' 44px finger boxes, their icons placed toward each other, a pill on the icon", () => {
  const css = readFileSync(resolve(SRC, "design/message-actions.css"), "utf8");
  // A finger's floor on a touch screen and in the phone's layout, both rows.
  assert.match(css, /@media \(pointer:coarse\)\{[^@]*\.me-tl \.ib,\.ag-tl \.ib\{width:44px;height:44px\}/);
  assert.match(css, /^\.phn \.me-tl \.ib,\.phn \.ag-tl \.ib\{width:44px;height:44px\}$/m);
  // Neighbours share 4px of box, never more (layout-lint's overlapping-controls rule allows 4).
  assert.match(css, /\.ag-tl>\.ib\+\.ib\{--j:1;margin-left:-4px\}/);
  assert.match(css, /\.me-tl>\.ib\+\.ib\{margin-left:-6px\}/, "the row's 2px gap and 4px of shared box");
  // A dictated message's mark is in its bubble and its row is a typed message's (no foot of its own): on a finger's
  // screen and in the phone's layout the bubble keeps 20px under the mark, so the mark's 44px tap ends where the row's
  // rising boxes begin.
  assert.doesNotMatch(css, /me-foot/);
  assert.match(css, /@media \(pointer:coarse\)\{[^@]*\n  \.me-b\[data-dict\]\{padding-bottom:20px\}/);
  assert.match(css, /^\.phn \.me-b\[data-dict\]\{padding-bottom:20px\}$/m);
  assert.match(css, /@media \(pointer:coarse\)\{[^@]*article\.me\[data-bub\]>\.me-tl\{margin:-8px calc\(0px - var\(--g\)\) -12px 0\}/);
  const wave = readFileSync(resolve(SRC, "design/dictation-wave.css"), "utf8");
  assert.doesNotMatch(wave, /me-foot/);
  assert.match(wave, /\.me-b-dict \{\s*display: flex;\s*margin-block-start: 6px;\s*margin-inline-start: -8px;\s*(?:\/\*[^*]*\*\/\s*)?user-select: none;\s*-webkit-user-select: none;\s*\}/, "the mark's waveform on the words' start edge, logical for right to left; never in a drag's quote");
  // The tint is the icon's pill, never the box.
  assert.match(css, /:is\(\.ag-tl,\.me-tl\)>\.ib::before\{content:"";position:absolute;top:8px;width:28px;height:28px;border-radius:999px;background:var\(--step\);opacity:0;pointer-events:none\}/);
  // Primary-hover media would leave an iPad with a trackpad out (mobile-composer.test.mjs holds .me-tl to any-hover).
  assert.doesNotMatch(css, /\(hover:/);
  // The composer's own 8px top (PillPal's feet stand on it) is not this sheet's to change.
  assert.doesNotMatch(css, /\.cmp\b/);
  // Where a pointer hovers, an earlier turn's row is laid over the gap (no room at rest); the last turn's stays in flow.
  assert.match(css, /@media \(any-hover:hover\)\{\s*\.th \.msgs>:is\(\.ag,article\.me\[data-bub\]\):not\(\[data-last\]\[data-last\]\)\{position:relative\}/);
  assert.match(css, /\.msgs>\.ag:not\(\[data-last\]\[data-last\]\)>\.ag-tl\{position:absolute;top:100%;left:var\(--ag-tl-x,0px\);width:max-content;height:22px;gap:0;padding:0 3px;margin:-2px 0 0 -7px;pointer-events:none;z-index:2\}/);
  // The last is asked of its attribute, there too (thread/paneMarks.ts): asked of the page, every turn is styled again as
  // one is drawn or let go of.
  assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ""), /:nth-last-child\(1 of/);
  // There, compact on every pointer: 22px buttons on a strip that is all that can be pressed.
  assert.match(css, /\.msgs>\.ag:not\(\[data-last\]\[data-last\]\)>\.ag-tl>\.ib,[^{]*\{width:22px;height:22px;min-width:0;min-height:0;padding:0;margin:0 0 0 6px;place-items:center\}/);
  // A reply ending in work: the row's pull-up stops on the fold's edge.
  assert.match(css, /\.msgs \.ag>\.btw\+\.ag-tl,\.phn \.msgs \.ag>\.btw\+\.ag-tl\{margin-top:-8px\}/);
  // Laid over the gap after work, the row starts on the fold's edge because the turn ends 2px past it, as it does past its
  // words: never a row pushed down into the next turn. Where turns are closer than the row is tall, the header whose mark
  // would be under it starts lower.
  // The work just before the row: the turn says it has one, never a `:has()` asked of the work (css-has-perf.test.mjs).
  assert.match(css, /^  \.msgs>\.ag\[data-tl\]:not\(\[data-last\]\[data-last\]\)>\.btw:nth-last-child\(2\)\{margin-bottom:2px\}$/m);
  const turn = readFileSync(resolve(SRC, "thread/Thread.tsx"), "utf8");
  assert.match(turn, /<article class="ag" data-k=\{props\.turn\.key\} data-tl=\{hasRow\(\) \? "" : undefined\}/);
  assert.match(turn, /<Show when=\{hasRow\(\)\}>\s*<ReplyActions [^>]*\/>\s*<\/Show>\s*<\/article>/, "said by what draws the row, the turn's last child");
  assert.doesNotMatch(css, /\.btw\+\.ag-tl\{margin-top:4px\}/);
  assert.match(css, /^  \.msgs>\.ag>\.hd\{margin-top:max\(0px,18px - var\(--u-gap-turn,20px\)\)\}\n  \.msgs>\.ag>\.hd:is\(\.hd-g,:has\(>\.aav\)\)\{margin-top:max\(0px,22px - var\(--u-gap-turn,20px\)\)\}$/m, "a 16px mark, then a 28px one, which asks for more");
  // Every turn's header is as tall as Read aloud makes it, whatever its mark, so no mark stands past its turn's top.
  const picture = readFileSync(resolve(SRC, "design/assistant-avatar.css"), "utf8");
  assert.match(picture, /^\.ag>\.hd\{min-height:32px\}\n\.phn \.ag>\.hd\{min-height:36px\}\n\.ag>\.hd>\.pll\{margin-block:-2px\}\n\.phn \.ag>\.hd>\.plb\{margin-block:-4px\}\n\.phn \.ag>\.hd>\.pll\{margin-block:-6px\}$/m);
  assert.doesNotMatch(picture, /\.hd>\.aav\{/, "the picture asks for no room of its own");
  const pal = readFileSync(resolve(SRC, "design/r5d-pals-desk.css"), "utf8");
  assert.match(pal, /^\.hd\.hd-g>\.hd-pal\{display:inline-flex;align-items:center;flex:none\}\n\.hd\.hd-g>\.hd-pal>\.ab-av\{place-items:center\}$/m);
  assert.doesNotMatch(pal, /\.hd\.hd-g[^{]*\{[^}]*(?:flex-end|margin)/, "a guest's header on the line's middle, as every other");
  // The row's first icon on the words' edge, shifted by --ag-tl-x (0 but after work) on every pointer: in the flow with
  // a mouse, a finger's and the phone's, and laid over the gap.
  assert.match(css, /^\.msgs \.ag>\.ag-tl\{justify-self:start;margin:-12px 0 0 calc\(-7px \+ var\(--ag-tl-x,0px\)\)\}$/m);
  assert.match(css, /@media \(pointer:coarse\)\{[^@]*\n  \.msgs \.ag>\.ag-tl\{margin:-15px 0 0 calc\(var\(--ag-tl-x,0px\) - var\(--g\)\)\}/);
  assert.match(css, /^\.phn \.msgs \.ag>\.ag-tl\{margin:-15px 0 0 calc\(var\(--ag-tl-x,0px\) - var\(--g\)\)\}$/m);
  // After work, the icons in the column of the work's marks: an opened run's lines' (8px of line, a 14px mark centred
  // in 20px: 11px) only where a line draws one (an opened run of thoughts alone draws none: the chevron is its only
  // mark, no shift), a lone action's (no inset of its own: 3px); a folded run's chevron is on the edge (no shift).
  assert.match(css, /^\.msgs \.ag>\.btw\[data-marks\]\+\.ag-tl\{--ag-tl-x:11px\}$/m);
  assert.match(readFileSync(resolve(SRC, "thread/Thread.tsx"), "utf8"), /const marks = \(\) => !single\(\) && open\(\) && listed\(\)\.length > 0 && \(listed\(\)\.some\(\(x\) => x\.kind === "action"\) \|\| /, "no shift keyed on the lines alone: a thought's line draws no mark");
  assert.match(css, /^\.msgs \.ag>\.btw\.btw-one\+\.ag-tl\{--ag-tl-x:3px\}$/m);
  assert.equal([...css.matchAll(/--ag-tl-x:/g)].length, 2, "--ag-tl-x is set only after work");
  const app = readFileSync(resolve(SRC, "design/app.css"), "utf8");
  // The rows fade in .12s, held here: the tests in the page wait a fade out, so a slower one would pass them.
  assert.match(css, /^\.ag-tl\{[^}]*;opacity:0;transition:opacity \.12s\}$/m, "a reply's row fades in .12s");
  assert.match(app, /^\.me-tl\{[^}]*;opacity:0;transition:opacity \.12s\}$/m, "a message's row fades in .12s");
  assert.match(app, /\.th \.alh\{display:grid;grid-template-columns:20px minmax\(0,1fr\) auto;[^}]*padding:6px 8px;/, "a line's mark cell (20px) and inset (8px) the 11px is made of");
  assert.match(app, /^\.th \.alc>\.ic,\.th \.alc>svg\{width:14px;height:14px;margin:0\}$/m);
  // The small cut is for Pill's own marks: an integration's (`svg.int-ic`) and a password manager's keep their makers' line.
  assert.match(app, /^\.th \.alc>\.ic\{stroke-width:var\(--ic-w-s,2\.25\)\}$/m);
  assert.doesNotMatch(app, /\.alc>svg[^{}]*\{[^}]*stroke-width/);
  assert.doesNotMatch(readFileSync(resolve(SRC, "design/vault.css"), "utf8"), /\.vt-gl > svg \{[^}]*stroke-width/);
  // A lone action's card bleeds out past the words by --al-bleed and its line is padded in by as much: no inset of its
  // own on any pointer, its mark 3px in.
  assert.match(app, /^\.th \.btw-one>\.wl-one\{--al-bleed:10px;width:auto;margin:0 calc\(var\(--al-bleed\) \* -1\)\}$/m);
  assert.match(app, /^\.phn \.th \.btw-one>\.wl-one\{--al-bleed:8px\}$/m);
  assert.match(app, /^\.th \.btw-one>\.wl-one>\.al>\.alh\{padding-inline:var\(--al-bleed\)\}$/m, "a lone action's line padded in by its bleed: its mark 3px in");
  // A reply's words followed by nothing but its row are its last words: their time sits under them (thread-tools.css).
  const tools = readFileSync(resolve(SRC, "design/thread-tools.css"), "utf8");
  assert.match(tools, /\.th :is\(\.ag>\.txb:is\(:last-child,:where\(\[data-last-said\]\):has\(\+ \.ag-tl:last-child\)\),\.msgs>\.run-msg,\.msgs>\.run-say\)>\.txs\{top:100%\}/);
});

test("a member's message draws its words in a bubble of their own (.me-b), its row under it", () => {
  const versions = readFileSync(resolve(SRC, "thread/Versions.tsx"), "utf8");
  // The words (a dictated message's mark under them) or the edit's field in the bubble; the row (time, switcher, Copy,
  // Edit, Fork) after it, outside it, typed or dictated alike.
  assert.match(versions, /<div class="me-b" data-dict=\{[^{}]*\}[^>]*>\s*<Show\s+when=\{editing\(\)\}\s+fallback=\{\s*<>\s*\{props\.children\}\s*<MeDictated when=\{!!props\.dictated\} \/>\s*<\/>\s*\}\s*>[\s\S]*?<\/Show>\s*<\/div>\s*<Show when=\{!editing\(\)\}>\s*<span class="me-tl"[^>]*>/);
  assert.doesNotMatch(versions, /MeFoot|me-foot/);
  // A message on its way is drawn as it will settle: its words in the same bubble, so nothing moves when it lands.
  const thread = readFileSync(resolve(SRC, "thread/Thread.tsx"), "utf8");
  // (Its words, or a discussion's first message's brief drawn as its copy's will be: `BriefedWords`, #39137 N1.)
  // Its words come in as the reader sends it: rising under the top of the thread (`me-in`, Prompt-to-Top), or its bubble
  // growing (`arriveSent`, on `.me-b`). Never its own box, which the thread reads its place from.
  assert.match(thread, /<article class=\{entering \? "me me-snt me-in" : "me me-snt"\} data-bub="" data-pending=\{p\(\)\.id\}>\s*<h3 class="sr">\{youSaid\(\)\}<\/h3>[\s\S]*?<div class="me-b" data-dict=\{[^{}]*\} lang=\{bodyLang\(raw\(\)\)\} ref=\{[^{}]*\}>\s*<Show\s+when=\{briefed\(\) && splitBrief\(raw\(\)\)\}\s+fallback=\{\s*<Said\s/);
  const css = readFileSync(resolve(SRC, "design/message-actions.css"), "utf8");
  assert.match(css, /^article\.me\[data-bub\]\{display:flex;flex-direction:column;align-items:flex-end;padding:0;border-radius:0;background:none;/m);
  assert.match(css, /^\.me-b\{max-width:100%;min-width:0;padding:12px 16px;border-radius:12px;background:var\(--panel\);/m);
});

/** A thread with two finished turns, open on the screen. */
async function twoTurns(app) {
  const thread = cmd(app.hub, "thread.create", { title: "Gateway address fix", harness: "claude-code" }).result.output.row.id;
  cmd(app.hub, "thread.send", { thread, text: "Fix the logged client address" });
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
  await app.until(`document.querySelectorAll('.th .ag .ag-tl').length >= 1`, 120_000);
  cmd(app.hub, "thread.send", { thread, text: "Now check the request log on dev" });
  await app.until(`document.querySelectorAll('.th .ag .ag-tl').length >= 2`, 120_000);
  return thread;
}

const near = (got, want, tol, what) => assert.ok(Math.abs(got - want) <= tol, `${what}: ${got} (want ${want} ± ${tol})`);
const within = (got, lo, hi, what) => assert.ok(got >= lo - 0.5 && got <= hi + 0.5, `${what}: ${got} (want ${lo}..${hi})`);

/**
 * A pointer walked down a pixel at a time from 4px inside the bottom of `from` onto the middle of `to`, at `to`'s x (all
 * element expressions): the turn keeps its hover the whole way, its row (`row`) shown and taking the pointer.
 */
async function walkDown(app, turn, row, from, to, what) {
  assert.ok(await bringIn(app, `(${turn}).querySelector(':scope > ${row}')`), `${what}: its row on screen, above the composer`);
  const g = await app.run(`(() => { const f = (${from}).getBoundingClientRect(), t = (${to}).getBoundingClientRect(); return { x: Math.round(t.left + t.width / 2), from: Math.floor(f.bottom) - 4, to: Math.round(t.top + t.height / 2) }; })()`);
  await pointAt(app, g.x, g.from);
  const state = `(() => { const t = ${turn}; const cs = getComputedStyle(t.querySelector(':scope > ${row}')); return { hover: t.matches(':hover'), opacity: cs.opacity, events: cs.pointerEvents }; })()`;
  for (let y = g.from; y <= g.to; y++) {
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: g.x, y });
    const s = await app.run(state);
    assert.ok(s.hover && s.opacity === "1" && s.events === "auto", `${what}: the row stays shown and pressable at y ${y} of ${g.from}..${g.to}: ${J(s)}`);
  }
}

test("the message action rows as drawn, against a real hub", { skip: !live && "CHROME is not set", timeout: 600_000 }, async (t) => {
  const { openAppWithRoom: openApp } = await import("./browser.mjs");
  const { AUDIT_EXPR, FLOORS_EXPR } = await import("./layout-lint.mjs");
  const mouse = await openApp({ hover: true, signal: t.signal });
  // The iPad with its trackpad in a Chrome of its own: its pointer is said at launch (TRACKPAD_FLAGS), with a thread
  // of its own on its own hub.
  let pad = null;
  const on = async (view) => {
    if (!view.trackpad) return main;
    if (!pad) {
      pad = { app: await openApp({ chrome: TRACKPAD_FLAGS, signal: t.signal }) };
      step("the iPad with its trackpad: its own Chrome, a thread with two finished turns");
      pad.thread = await twoTurns(pad.app);
    }
    return pad;
  };
  const main = { app: mouse, thread: null };
  try {
    step("a thread with two finished turns");
    main.thread = await twoTurns(mouse);
    for (const view of VIEWS) {
      const { app } = await on(view);
      step(`${view.name} ${view.width}x${view.height} ${view.trackpad ? "trackpad" : view.touch ? "finger" : "mouse"}`);
      await setView(app, view, { trackpad: !!view.trackpad });
      await app.run(`(location.reload(), true)`);
      await sleep(600);
      await app.until(`typeof __pill !== 'undefined' && document.querySelectorAll('.th .ag .ag-tl').length >= 2`, 30_000);
      for (let i = 0; i < 6; i++) {
        await app.run(TO_END);
        await sleep(250);
      }
      const g = await app.run(GEOMETRY_EXPR);
      console.log(`${view.name}: ${J(g)}`);
      // A finger's sizes on a coarse first pointer (the iPad's trackpad too); an earlier turn's row laid over the gap
      // wherever a pointer hovers (a mouse, the trackpad), in the flow where nothing does.
      const finger = view.touch;
      // The phone's layout (a finger's, or a narrow window's with a mouse) draws a reply's row at a finger's size.
      const big = finger || !!view.narrow;
      const hovers = !view.touch || !!view.trackpad;
      const pitch = finger && !g.phone ? 32 : 28;
      assert.equal(g.coarse, finger, "the media a finger's screen answers");
      assert.ok(g.listEnd <= 1, `the list is at its end (${g.listEnd})`);

      const last = g.replies.at(-1);
      const earlier = g.replies.at(-2);
      assert.ok(last.isLast, "the last reply ends the list");
      assert.ok(!earlier.isLast);
      for (const [name, r] of [["last reply", last], ["earlier reply", earlier]]) {
        // An earlier reply's row where a pointer hovers is the compact overlay on every pointer (22px, a glyph apart).
        const overlay = hovers && r === earlier;
        assert.deepEqual(r.labels, ["Copy reply", "Fork thread from here"], name);
        near(r.flush, 0, 1, `${name}: the first icon's left edge on the words' left edge`);
        near(r.pitch[0], overlay ? 28 : pitch, 1, `${name}: icon centre to centre`);
        within(r.gaps[0], 12, finger && !g.phone && !overlay ? 18 : 16, `${name}: icon edge to edge`);
        if (overlay) within(r.above, 3, 8, `${name}: the words' last line to the icons`);
        else within(r.above, big ? 10 : 8, big ? 14 : 12, `${name}: the words' last line to the icons`);
        if (!overlay) assert.ok(r.boxTopLessWords >= -1, `${name}: its boxes start under the words' last glyphs (${r.boxTopLessWords})`);
        assert.equal(r.txs, false, `${name}: the words' time clear of the icons`);
        if (overlay) near(r.min, 22, 0.5, `${name}: the overlay's 22px buttons`);
        else if (big) {
          assert.ok(r.min >= 44, `${name}: a finger's 44px (${r.min})`);
          assert.ok(r.overlap.every((o) => o <= 4), `${name}: neighbours share at most 4px (${r.overlap})`);
          for (const p of r.pills) assert.ok(p && Math.abs(p[0]) <= 0.5 && Math.abs(p[1]) <= 0.5, `${name}: its hover pill on the icon (${J(p)})`);
        }
      }
      within(last.below, big ? 18 : 16, big ? 24 : 22, "the last reply's icons to the composer");
      assert.ok(last.boxBottomToList >= -1, `the last reply's boxes inside the list (${last.boxBottomToList})`);
      assert.ok(last.whole.every(Boolean), "the last reply's boxes whole inside the list");
      assert.equal(last.flow, "static", "the last reply's row in the flow, its room over the composer kept");
      if (hovers) {
        assert.equal(earlier.flow, "absolute", "an earlier reply's row laid over the gap where a pointer hovers");
        near(earlier.toNext, 20, 2, `the earlier reply to the message after it, at rest: a turn's 20px, no hidden row's room`);
      } else {
        assert.equal(earlier.flow, "static", "an earlier reply's row in the flow where nothing hovers");
        assert.ok(earlier.below >= 16, `the earlier reply's icons stand clear of the next turn (${earlier.below})`);
      }

      step(`${view.name}: the member's last message`);
      await app.run(`[...document.querySelectorAll('.th .msgs .me')].at(-1).scrollIntoView({ block: 'center' })`);
      await sleep(400);
      const m = (await app.run(GEOMETRY_EXPR)).messages.at(-1);
      console.log(`${view.name} message: ${J(m)}`);
      assert.deepEqual(m.labels, ["Copy message", "Edit message", "Fork thread from here"]);
      assert.ok(m.split, "the words in their own bubble (.me-b), the row under it");
      near(m.flushRight, 0, 2, "the last icon's right edge on the bubble's right edge");
      // Under the bubble the row has only the list's gutter past its edge: three icons take a wider pitch on a finger's
      // screen (36 on an iPad, 32 on the phone) so the far one's box still holds it.
      // Where a pointer hovers this message is followed by a reply: its row is the compact overlay (28) on every pointer.
      const mePitch = hovers || !finger ? 28 : g.phone ? 32 : 36;
      for (const [i, p] of m.pitch.entries()) near(p, mePitch, 1, `message icon ${i} to ${i + 1}, centre to centre`);
      near(m.padTop, m.padBottom, 2, `the bubble's room over its words and under them (${m.padTop} / ${m.padBottom})`);
      within(m.bubbleToIcons, 5, 8, "the bubble's bottom to the icons");
      within(m.timeToIcon, 8, 12, "the time to the first icon");
      assert.ok(m.whole.every(Boolean), "the message's boxes whole inside the list");
      assert.equal(m.clash, false, "its time clear of its icons");
      assert.equal(m.overflowX, false, "nothing in the row or the message scrolls sideways");
      const first = (await app.run(GEOMETRY_EXPR)).messages[0];
      if (hovers) {
        assert.equal(first.flow, "absolute", "an earlier message's row laid over the gap where a pointer hovers");
        near(first.bubbleToNext, 20, 2, "the first message's bubble to the reply after it, at rest: a turn's 20px");
      } else {
        assert.equal(first.flow, "static");
        within(first.bubbleToNext, 28, 38, "the first message's bubble to the turn after it");
        assert.ok(first.rowIntoNext <= 0.5, `its row's boxes clear of the next turn's header (${first.rowIntoNext})`);
      }
      if (hovers) {
        step(`${view.name}: a system row after the first reply ("Ask was answered"), then each earlier turn hovered`);
        await app.run(ADD_SYS_ROW);
        await app.run(`document.querySelector('.th .msgs > article.ag').scrollIntoView({ block: 'center' })`);
        await pointAt(app, 2, 2);
        const rest = (await app.run(GEOMETRY_EXPR)).replies[0];
        assert.equal(rest.nextIs, "sys", "the first reply, then the system row");
        near(rest.toNext, 12, 2, "the first reply to the system row, at rest: the list's 12px, no hidden row's room");
        const A = "document.querySelector('.th .msgs > article.ag')", M = "document.querySelector('.th .msgs > article.me')";
        for (const [what, turn, row, from, to] of [
          ["reply", A, ".ag-tl", `[...(${A}).querySelectorAll(':scope > .txb')].at(-1)`, `(${A}).querySelector(':scope > .ag-tl > .ib')`],
          ["message", M, ".me-tl", `(${M}).querySelector(':scope > .me-b')`, `(${M}).querySelector(':scope > .me-tl .me-edit')`],
        ]) {
          const state = `(() => { const t = ${turn}; const n = t.nextElementSibling; const r = t.querySelector(':scope > ${row}'); return { next: n.getBoundingClientRect().top, opacity: getComputedStyle(r).opacity, events: getComputedStyle(r).pointerEvents, z: getComputedStyle(t).zIndex }; })()`;
          await app.run(`(${turn}).scrollIntoView({ block: 'center' })`);
          await sleep(300);
          const still = await app.run(state);
          const at = await app.run(`(() => { const b = (${turn}).querySelector('.txb p, .me-b'); const r = b.getBoundingClientRect(); return { x: r.left + Math.min(40, r.width / 2), y: r.top + r.height / 2 }; })()`);
          await pointAt(app, at.x, at.y);
          const hovered = await app.run(state);
          assert.equal(still.opacity, "0", `${what} at rest: its row hidden (${J(still)})`);
          assert.equal(still.events, "none", `${what} at rest: its row takes no pointer (${J(still)})`);
          assert.equal(hovered.opacity, "1", `${what} hovered: its row shown (${J(hovered)})`);
          assert.equal(hovered.events, "auto", `${what} hovered: its row pressable (${J(hovered)})`);
          assert.equal(hovered.z, "2", `${what} hovered: raised over the next turn (${J(hovered)})`);
          assert.equal(hovered.next, still.next, `${what} hovered: nothing moves (${still.next} -> ${hovered.next})`);
          const o = await app.run(OVERLAY_EXPR(turn));
          console.log(`${view.name} ${what} overlay: ${J(o)}`);
          assert.ok(o.inStrip, `${what} hovered: every button inside its drawn strip, nothing live past it (${J(o)})`);
          assert.ok(o.clear !== null && o.clear >= 1, `${what} hovered: the row clear of the next row's words (${J(o)})`);
          await walkDown(app, turn, row, from, to, `${view.name} ${what}, walked down onto its row`);
          await pointAt(app, 2, 2);
        }
      }
      if (view.name === "desktop") {
        step("desktop: an earlier reply that ends in work, hovered: its row starts on the fold's edge, the hover held from the fold down");
        const R = "document.querySelector('.th .msgs > article.ag')";
        assert.equal(await app.run(END_IN_WORK(0)), true, "the first reply holds a work block to end on");
        assert.ok(await bringIn(app, `(${R}).querySelector(':scope > .ag-tl')`), "the first reply's row on screen");
        await walkDown(app, R, ".ag-tl", `(${R}).querySelector(':scope > .btw .wkh')`, `(${R}).querySelector(':scope > .ag-tl > .ib')`, "desktop: the reply that ends in work, walked down from its fold");
        const w = await app.run(WORK_ROW_EXPR(0));
        console.log(`desktop earlier reply ends in work: ${J(w)}`);
        assert.ok(w && w.overlap <= 0.5 && Math.abs(w.gap) <= 1, `desktop: the hovered row starts on the fold's edge, none of it over the fold (${J(w)})`);
        const sys = await app.run(OVERLAY_EXPR(R));
        assert.ok(sys.nextIs.startsWith("sys") && sys.clear >= 1, `desktop: the row after work clear of the system row's words 12px under the turn (${J(sys)})`);
        await pointAt(app, 2, 2);

        step("a narrow window (390) with a mouse: the phone's layout, its 44px floor kept off an earlier turn's hover row");
        await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: false });
        await app.run(`(location.reload(), true)`);
        await sleep(600);
        await app.until(`typeof __pill !== 'undefined' && document.querySelectorAll('.th .ag .ag-tl').length >= 2`, 30_000);
        assert.ok(await app.run(`!!document.querySelector('.app.phn') && matchMedia('(any-hover: hover)').matches`), "the phone's layout under a pointer that hovers");
        await app.run(ADD_SYS_ROW);
        for (const [what, turn, row] of [["reply", R, ".ag-tl"], ["message", "document.querySelector('.th .msgs > article.me')", ".me-tl"]]) {
          assert.ok(await bringIn(app, `(${turn}).querySelector(':scope > ${row}')`), `390 mouse: the ${what}'s row on screen`);
          const at = await app.run(`(() => { const r = (${turn}).querySelector(':scope > ${row} > .ib').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top - 8 }; })()`);
          await pointAt(app, at.x, at.y);
          const o = await app.run(OVERLAY_EXPR(turn));
          console.log(`390 mouse ${what} overlay: ${J(o)}`);
          assert.ok(o.inStrip && o.clear !== null && o.clear >= 1, `390 mouse ${what}: inside its strip, clear of the next row (${J(o)})`);
          assert.ok(o.boxes.every((b) => b[2] === 22 && b[3] === 22), `390 mouse ${what}: 22x22 buttons, not the phone's 44px (${J(o.boxes)})`);
          await pointAt(app, 2, 2);
        }
      }
      if (finger && !view.trackpad) {
        assert.ok(m.min >= 44, `the message's finger targets (${m.min})`);
        assert.ok(m.overlap.every((o) => o <= 4), `the message's neighbours share at most 4px (${m.overlap})`);
        for (const p of m.pills) assert.ok(p && Math.abs(p[0]) <= 0.5 && Math.abs(p[1]) <= 0.5, `the message's hover pill on the icon (${J(p)})`);

        step(`${view.name}: layout-lint's floors and overlap rule on these rows`);
        const said = [];
        for (const at of ["end", "message"]) {
          if (at === "end") for (let i = 0; i < 3; i++) (await app.run(TO_END), await sleep(200));
          const floors = await app.run(FLOORS_EXPR(true));
          const audit = await app.run(AUDIT_EXPR);
          said.push(...floors.issues.filter((i) => i.rule === "touch-target" && ROW_CONTROL.test(i.detail)), ...floors.taps.cut.filter((c) => ROW_CONTROL.test(c.detail)), ...audit.filter((i) => i.rule === "overlapping-controls" && ROW_CONTROL.test(i.detail)));
        }
        assert.deepEqual(said, [], "no touch-target, cut or overlap finding on the rows");
      }
    }

    step("a reply that ends in work (a stopped turn, or one ending on a tool call) on a finger's iPad and phone: its row clear of the fold");
    for (const view of VIEWS.filter((v) => v.touch && !v.trackpad)) {
      const { app } = await on(view);
      await setView(app, view);
      await app.run(`(location.reload(), true)`);
      await sleep(600);
      await app.until(`typeof __pill !== 'undefined' && document.querySelectorAll('.th .ag .ag-tl').length >= 2`, 30_000);
      for (let i = 0; i < 4; i++) (await app.run(TO_END), await sleep(250));
      assert.equal(await app.run(END_IN_WORK()), true, `${view.name}: the last reply holds a work block to end on`);
      for (let i = 0; i < 4; i++) (await app.run(TO_END), await sleep(250));
      const w = await app.run(WORK_ROW_EXPR());
      console.log(`${view.name} ends in work: ${J(w)}`);
      assert.ok(w, `${view.name}: the reply's row right after its work block`);
      assert.ok(w.overlap <= 1, `${view.name}: the row's boxes reach ${w.overlap}px into the fold (0 wanted, layout-lint allows 4)`);
      assert.ok(w.min >= 44, `${view.name}: a finger's 44px after work (${w.min})`);
      const audit = await app.run(AUDIT_EXPR);
      const floors = await app.run(FLOORS_EXPR(true));
      const said = [...audit.filter((i) => i.rule === "overlapping-controls" && ROW_CONTROL.test(i.detail)), ...floors.issues.filter((i) => i.rule === "touch-target" && ROW_CONTROL.test(i.detail)), ...floors.taps.cut.filter((c) => ROW_CONTROL.test(c.detail))];
      assert.deepEqual(said, [], `${view.name}: no overlap, touch-target or cut finding on the row after work`);
    }

    step("a message with versions on the phone and the iPad: its time, switcher and icons, none wrapped into another");
    const edited = new Set();
    for (const view of VIEWS.filter((v) => v.touch)) {
      const { app, thread } = await on(view);
      if (!edited.has(app)) {
        const seqs = JSON.parse(execFileSync(HUB, ["get", "transcript", J({ thread, after: 0, limit: 500 }), "--data", app.hub]).toString()).result.filter((p) => p.entry?.kind === "message" && p.entry?.from?.kind === "member").map((p) => p.seq);
        cmd(app.hub, "thread.edit", { thread, message: seqs.at(-1), text: "Now check the request log on dev, and on staging" });
        edited.add(app);
      }
      await setView(app, view, { trackpad: !!view.trackpad });
      await app.run(`(location.reload(), true)`);
      await sleep(600);
      await app.until(`!!document.querySelector('.th .vsw') && document.querySelectorAll('.th .ag .ag-tl').length >= 2`, 120_000);
      assert.ok(await bringIn(app, `document.querySelector('.th .vsw').closest('.me')`), `${view.name}: the versioned message on screen`);
      const m = (await app.run(GEOMETRY_EXPR)).messages.find((x) => x.versioned);
      console.log(`${view.name} versioned: ${J(m)}`);
      assert.equal(m.clash, false, `${view.name}: the time and switcher clear of the icons`);
      assert.ok(m.time && m.time.pastEdge <= 1 && m.time.underBubble >= 2, `${view.name}: versioned, the time under the bubble and within its edge (${J(m.time)})`);
      near(m.flushRight, 0, 2, `${view.name}: versioned, the last icon on the bubble's edge`);
      assert.equal(m.overflowX, false, `${view.name}: versioned, nothing scrolls sideways`);
      assert.ok(m.whole.every(Boolean), `${view.name}: versioned, its boxes whole`);
      assert.ok(m.overlap.every((o) => o <= 4), `${view.name}: versioned, neighbours share at most 4px`);
    }

    step("dictated messages on every surface (a sentence, and one word): the mark in the bubble, the row a typed message's");
    const DICT = `[...document.querySelectorAll('.th .msgs > article.me')].filter((e) => e.querySelector(':scope > .me-b > .me-b-dict'))`;
    const DICTATED = `(() => { const t = [...document.querySelectorAll('.th .msgs > :not(.sr)')].filter((e) => e.getBoundingClientRect().height > 0).at(-1); return ${DICT}.length >= 2 && !!t && t.matches('article.ag') && !!t.querySelector(':scope > .ag-tl'); })()`;
    const ROW_OR_MARK = new RegExp(`${ROW_CONTROL.source}|Dictated`);
    const dictated = new Set();
    for (const view of VIEWS) {
      const { app, thread } = await on(view);
      if (!dictated.has(app)) {
        // A sentence, then a single word: the shortest bubble, where the mark sits over the row's icons.
        cmd(app.hub, "thread.send", { thread, text: `Then post the summary in waves active once the build is green\n\n${SIG}` });
        cmd(app.hub, "thread.send", { thread, text: `Yes\n\n${SIG}` });
        dictated.add(app);
      }
      await setView(app, view, { trackpad: !!view.trackpad });
      await app.run(`(location.reload(), true)`);
      await sleep(600);
      await app.until(`typeof __pill !== 'undefined' && ${DICTATED}`, 180_000);
      for (let i = 0; i < 4; i++) (await app.run(TO_END), await sleep(250));
      const finger = view.touch;
      const hovers = !view.touch || !!view.trackpad;
      const phoneLayout = finger || !!view.narrow;
      for (const [k, what] of [[0, "a sentence"], [1, "one word"]]) {
        await pointAt(app, 2, 2);
        assert.ok(await bringIn(app, `${DICT}[${k}]`), `${view.name}: the dictated message (${what}) on screen`);
        const g = await app.run(GEOMETRY_EXPR);
        const m = g.messages.filter((x) => x.dictated)[k];
        const tag = `${view.name}: dictated (${what})`;
        console.log(`${view.name} dictated ${what}: ${J(m)}`);
        assert.ok(m && m.split, `${tag}: the words in their own bubble`);
        assert.ok(m.dictInBubble, `${tag}: the mark wholly inside the bubble`);
        assert.equal(m.foot, false, `${tag}: no foot of its own`);
        within(m.dictBar, -2, 2, `${tag}: the waveform's first bar on the words' start edge`);
        near(m.dictUnder, phoneLayout ? 20 : 12, 1, `${tag}: the bubble's room under the mark`);
        assert.deepEqual(m.labels, ["Copy message", "Edit message", "Fork thread from here"], tag);
        // Its row is a typed message's: laid over the gap where a pointer hovers (an earlier message), in the flow
        // where nothing does, rising 8px into the bubble.
        assert.equal(m.flow, hovers ? "absolute" : "static", `${tag}: its row's place`);
        near(m.flushRight, 0, 2, `${tag}: the last icon's right edge on the bubble's right edge`);
        within(m.bubbleToIcons, 5, 8, `${tag}: the bubble's bottom to the icons`);
        within(m.timeToIcon, 8, 12, `${tag}: the time to the first icon`);
        const mePitch = hovers ? 28 : g.phone ? 32 : 36;
        for (const [i, p] of m.pitch.entries()) near(p, mePitch, 1, `${tag}: icon ${i} to ${i + 1}, centre to centre`);
        if (hovers) near(m.bubbleToNext, 20, 2, `${tag}: the bubble to the turn after it, at rest: a turn's 20px`);
        else {
          within(m.bubbleToNext, 28, 38, `${tag}: the bubble to the turn after it`);
          assert.ok(m.rowIntoNext <= 0.5, `${tag}: its row's boxes clear of the next turn's header (${m.rowIntoNext})`);
          assert.ok(m.dictTapToRow >= 0, `${tag}: the mark's tap ends where the row's boxes begin (${m.dictTapToRow})`);
        }
        assert.equal(m.clash, false, `${tag}: its time clear of its icons`);
        assert.equal(m.dictClash, false, `${tag}: the mark clear of the row`);
        assert.equal(m.overflowX, false, `${tag}: nothing scrolls sideways`);
        assert.ok(m.whole.every(Boolean), `${tag}: its boxes whole inside the list`);
        if (finger && !view.trackpad) {
          assert.ok(m.min >= 44, `${tag}: a finger's 44px (${m.min})`);
          assert.ok(m.overlap.every((o) => o <= 4), `${tag}: neighbours share at most 4px (${m.overlap})`);
          for (const p of m.pills) assert.ok(p && Math.abs(p[0]) <= 0.5 && Math.abs(p[1]) <= 0.5, `${tag}: its hover pill on the icon (${J(p)})`);
          const floors = await app.run(FLOORS_EXPR(true));
          const audit = await app.run(AUDIT_EXPR);
          const said = [...floors.issues.filter((i) => i.rule === "touch-target" && ROW_OR_MARK.test(i.detail)), ...floors.taps.cut.filter((c) => ROW_OR_MARK.test(c.detail)), ...audit.filter((i) => i.rule === "overlapping-controls" && ROW_OR_MARK.test(i.detail))];
          assert.deepEqual(said, [], `${tag}: no touch-target, cut or overlap finding on the mark or the row`);
        }
        if (hovers) {
          // Hovered: the row shows over the gap, the mark stays where it was, nothing moves.
          const M = `${DICT}[${k}]`;
          const state = `(() => { const t = ${M}; const r = t.querySelector(':scope > .me-tl'); const d = t.querySelector('.me-dict').getBoundingClientRect(); return { next: t.nextElementSibling.getBoundingClientRect().top, dict: [d.left, d.top], opacity: getComputedStyle(r).opacity, events: getComputedStyle(r).pointerEvents }; })()`;
          const still = await app.run(state);
          const at = await app.run(`(() => { const b = (${M}).querySelector(':scope > .me-b').getBoundingClientRect(); return { x: b.right - 12, y: b.top + 12 }; })()`);
          await pointAt(app, at.x, at.y);
          const hovered = await app.run(state);
          assert.equal(still.opacity, "0", `${tag} at rest: its row hidden, the mark alone shown (${J(still)})`);
          assert.equal(hovered.opacity, "1", `${tag} hovered: its row shown (${J(hovered)})`);
          assert.equal(hovered.events, "auto", `${tag} hovered: its row pressable (${J(hovered)})`);
          assert.deepEqual([hovered.next, hovered.dict], [still.next, still.dict], `${tag} hovered: nothing moves`);
          const o = await app.run(OVERLAY_EXPR(M));
          assert.ok(o.inStrip && o.clear !== null && o.clear >= 1, `${tag} hovered: inside its strip, clear of the next row (${J(o)})`);
        }
        if (hovers && k === 0) {
          // A pointer's drag from the words' start to the far end of the mark's line quotes the words alone, never the
          // mark's "Dictated" (SelectionMenu.tsx takes the selection's text).
          const M = `${DICT}[0]`;
          const ends = await app.run(`(() => { const b = (${M}).querySelector(':scope > .me-b'); const d = b.querySelector(':scope > .me-b-dict'); const w = document.createTreeWalker(b, NodeFilter.SHOW_TEXT, { acceptNode: (n) => n.parentElement.closest('.me-b-dict') || !n.data.trim() ? NodeFilter.FILTER_SKIP : NodeFilter.FILTER_ACCEPT }); const t = w.nextNode(); const r = document.createRange(); r.setStart(t, t.data.search(/\\S/)); r.setEnd(t, t.data.search(/\\S/) + 1); const c = r.getBoundingClientRect(); const bb = b.getBoundingClientRect(); const db = d.getBoundingClientRect(); return { from: [c.left + 1, c.top + c.height / 2], to: [bb.right - 4, db.top + db.height / 2], select: getComputedStyle(d).userSelect }; })()`);
          assert.equal(ends.select, "none", `${tag}: the mark's line not selectable`);
          const [x1, y1] = ends.from;
          const [x2, y2] = ends.to;
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1, y: y1 });
          await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: x1, y: y1, button: "left", buttons: 1, clickCount: 1 });
          for (let i = 1; i <= 10; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1 + ((x2 - x1) * i) / 10, y: y1 + ((y2 - y1) * i) / 10, button: "left", buttons: 1 });
          await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: x2, y: y2, button: "left", buttons: 0, clickCount: 1 });
          await sleep(300);
          const picked = await app.run(`document.getSelection()?.toString() ?? ''`);
          await app.run(`(document.getSelection()?.removeAllRanges(), true)`);
          await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
          await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
          await sleep(200);
          assert.ok(picked.startsWith("Then post the summary") && picked.trimEnd().endsWith("green"), `${tag}: the drag takes the words (${J(picked)})`);
          assert.ok(!/Dictated/.test(picked), `${tag}: the drag leaves the mark out (${J(picked)})`);
        }
      }
    }
  } finally {
    await mouse.close();
    await pad?.app.close();
  }
});

/**
 * A thread whose replies end in work, open on the screen: a run of a thought and two actions and no words (its row Fork
 * alone), one action alone (its own line, no fold; Fork alone), a run of a thought alone (a "Thought" fold whose line
 * draws no mark; Fork alone), then a reply with words (Copy and Fork), which the test makes end in its first work block
 * (END_IN_WORK) each time the page is drawn.
 */
async function workTurns(app) {
  const { ONE_ACTION_ASK, THOUGHT_ONLY_ASK, WORK_ONLY_ASK } = await import("../demo/seed.mjs");
  const thread = cmd(app.hub, "thread.create", { title: "Gateway work", harness: "claude-code" }).result.output.row.id;
  cmd(app.hub, "thread.send", { thread, text: `${WORK_ONLY_ASK}: the gateway` });
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
  await app.until(`document.querySelectorAll('.th .ag .ag-tl').length >= 1`, 120_000);
  cmd(app.hub, "thread.send", { thread, text: `${ONE_ACTION_ASK}: its config` });
  await app.until(`document.querySelectorAll('.th .ag .ag-tl').length >= 2`, 120_000);
  cmd(app.hub, "thread.send", { thread, text: `${THOUGHT_ONLY_ASK}: the header` });
  await app.until(`document.querySelectorAll('.th .ag .ag-tl').length >= 3`, 120_000);
  cmd(app.hub, "thread.send", { thread, text: "Fix the logged client address" });
  await app.until(`document.querySelectorAll('.th .ag .ag-tl').length >= 4`, 120_000);
  return thread;
}

test("a reply that ends in work: its row's icons in the column of the work's own marks, against a real hub", { skip: !live && "CHROME is not set", timeout: 900_000 }, async (t) => {
  const { openAppWithRoom: openApp } = await import("./browser.mjs");
  const { AUDIT_EXPR, FLOORS_EXPR } = await import("./layout-lint.mjs");
  const mouse = { app: await openApp({ hover: true, signal: t.signal }) };
  let pad = null;
  const on = async (view) => {
    if (!view.trackpad) return mouse;
    if (!pad) {
      pad = { app: await openApp({ chrome: TRACKPAD_FLAGS, signal: t.signal }) };
      step("work: the iPad with its trackpad, its own Chrome and thread");
      pad.thread = await workTurns(pad.app);
    }
    return pad;
  };
  const FORK = ["Fork thread from here"], BOTH = ["Copy reply", "Fork thread from here"];
  const [A, B, C, D] = [0, 1, 2, 3];
  const turn = (i) => `[...document.querySelectorAll('.th .msgs > article.ag')].at(${i})`;
  /** The thread drawn afresh: its four replies, the last made to end in work, at the list's end. */
  const fresh = async (app) => {
    await app.run(`(location.reload(), true)`);
    await sleep(600);
    await app.until(`typeof __pill !== 'undefined' && document.querySelectorAll('.th .ag .ag-tl').length >= 4`, 30_000);
    for (let i = 0; i < 4; i++) (await app.run(TO_END), await sleep(200));
    assert.equal(await app.run(END_IN_WORK(D)), true, "the reply with words holds a work block to end on");
    for (let i = 0; i < 4; i++) (await app.run(TO_END), await sleep(200));
  };
  /** Each reply's row against its work, brought on screen first (its boxes measured whole there). */
  const measure = async (app, what) => {
    const out = [];
    for (const i of [A, B, C, D]) {
      // The last reply's row is the list's end (its boxes reach it, as the first test holds): scrolled there, not centred.
      if (i === D) for (let k = 0; k < 4; k++) (await app.run(TO_END), await sleep(200));
      else assert.ok(await bringIn(app, `(${turn(i)}).querySelector(':scope > .ag-tl')`), `${what}: reply ${i}'s row on screen`);
      await sleep(150);
      const w = await app.run(WORK_ALIGN_EXPR(i));
      const r = (await app.run(GEOMETRY_EXPR)).replies[i];
      out.push({ w, r });
    }
    console.log(`${what}: ${J(out.map(({ w, r }) => ({ ...w, whole: r.whole, pills: r.pills, neighbours: r.overlap })))}`);
    return out;
  };
  try {
    step("work: a thread whose replies end in work");
    mouse.thread = await workTurns(mouse.app);
    for (const view of [...VIEWS, { name: "narrow-mouse", width: 390, height: 844, touch: false }]) {
      const { app } = await on(view);
      const hovers = !view.touch || !!view.trackpad;
      const finger = view.touch;
      step(`work: ${view.name} ${view.width}x${view.height}`);
      await setView(app, view, { trackpad: !!view.trackpad });
      // A narrow desktop window, not a phone's page (as the first test's 390 with a mouse).
      if (view.name === "narrow-mouse") await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: false });
      await fresh(app);
      if (view.name === "narrow-mouse") assert.ok(await app.run(`!!document.querySelector('.app.phn') && matchMedia('(any-hover: hover)').matches`), "the phone's layout under a pointer that hovers");

      // Folded: the run's chevron is on the turn's edge, as words are, and the row's first icon with it (no shift).
      const folded = await measure(app, `${view.name} folded`);
      for (const [i, want, labels] of [[A, "folded", FORK], [B, "one", FORK], [C, "folded", FORK], [D, "folded", BOTH]]) {
        const { w } = folded[i];
        assert.ok(w, `${view.name}: reply ${i}'s row right after its work block`);
        assert.equal(w.kind, want, `${view.name}: reply ${i}'s work as drawn`);
        assert.deepEqual(w.labels, labels, `${view.name}: reply ${i}'s row`);
        near(w.dLeft, 0, 1, `${view.name}: reply ${i} (${want}): the row's first icon's left edge on the work's first mark's`);
        near(w.dCenter, 0, 1, `${view.name}: reply ${i} (${want}): the row's first icon's centre on the work's first mark's`);
        if (want === "folded") near(w.edge, 0, 1, `${view.name}: reply ${i} folded: its row on the turn's edge, unchanged`);
      }

      // Opened: each line's mark is 11px in; the row's first icon stands in that column, its boxes clear of the lines.
      // A run of thoughts alone draws no mark on its line: its row stays on the chevron, the only mark above it.
      step(`work: ${view.name}, the runs opened`);
      assert.equal(await app.run(OPEN_WORK(A)), true);
      assert.equal(await app.run(OPEN_WORK(C)), true);
      assert.equal(await app.run(OPEN_WORK(D)), true);
      await sleep(400);
      for (let i = 0; i < 4; i++) (await app.run(TO_END), await sleep(200));
      const opened = await measure(app, `${view.name} opened`);
      for (const i of [A, B, C, D]) {
        const { w, r } = opened[i];
        const overlay = hovers && i !== D;
        assert.ok(w, `${view.name}: reply ${i}'s row right after its opened work`);
        assert.equal(w.kind, i === B ? "one" : "open", `${view.name}: reply ${i}'s work as drawn`);
        assert.equal(w.on, i === C ? "chevron" : "line", `${view.name}: reply ${i}'s mark above its row`);
        near(w.dLeft, 0, 1, `${view.name}: reply ${i} (${w.kind}, ${w.on}): the row's first icon's left edge on the work's marks' column`);
        near(w.dCenter, 0, 1, `${view.name}: reply ${i} (${w.kind}, ${w.on}): the row's first icon's centre on the work's marks' column`);
        assert.equal(w.x, i === B ? "3px" : i === C ? "0px" : "11px", `${view.name}: reply ${i}'s row's shift`);
        if (i === C) near(w.edge, 0, 1, `${view.name}: reply ${i} opened, thoughts alone: its row on the turn's edge, unchanged`);
        assert.ok(w.overlap <= 1, `${view.name}: reply ${i}'s row reaches ${w.overlap}px into the work's own controls (0 wanted)`);
        assert.equal(w.flow, overlay ? "absolute" : "static", `${view.name}: reply ${i}'s row ${overlay ? "laid over the gap" : "in the flow"}`);
        assert.ok(r.whole.every(Boolean), `${view.name}: reply ${i}'s boxes whole inside the list (${J(r.whole)})`);
        if (overlay) near(w.min, 22, 0.5, `${view.name}: reply ${i}'s overlay's 22px buttons`);
        else if (finger || view.name === "narrow-mouse") {
          assert.ok(w.min >= 44, `${view.name}: reply ${i}: a finger's 44px (${w.min})`);
          assert.ok(r.overlap.every((o) => o <= 4), `${view.name}: reply ${i}: neighbours share at most 4px (${r.overlap})`);
          for (const p of r.pills) assert.ok(p && Math.abs(p[0]) <= 0.5 && Math.abs(p[1]) <= 0.5, `${view.name}: reply ${i}: its hover pill on the icon (${J(p)})`);
        }
      }

      if (hovers) {
        step(`work: ${view.name}, each earlier reply hovered and walked down onto its row`);
        for (const i of [A, B, C]) {
          const T = turn(i);
          await pointAt(app, 2, 2);
          // Its work block whole on screen first, not just its row: a row at the list's top edge leaves the lines the
          // pointer starts on clipped above it (a list long enough to scroll).
          assert.ok(await bringIn(app, `(${T}).querySelector(':scope > .btw')`), `${view.name}: reply ${i}'s work on screen`);
          assert.ok(await bringIn(app, `(${T}).querySelector(':scope > .ag-tl')`), `${view.name}: reply ${i}'s row on screen`);
          const at = await app.run(`(() => { const r = (${T}).querySelector(':scope > .btw .alh').getBoundingClientRect(); return { x: r.left + Math.min(40, r.width / 2), y: r.top + r.height / 2 }; })()`);
          await pointAt(app, at.x, at.y);
          const o = await app.run(OVERLAY_EXPR(T));
          console.log(`${view.name} work reply ${i} overlay: ${J(o)}`);
          assert.ok(o.inStrip, `${view.name}: reply ${i} hovered: every button inside its drawn strip (${J(o)})`);
          assert.ok(o.clear !== null && o.clear >= 1, `${view.name}: reply ${i} hovered: the row clear of the next row's words (${J(o)})`);
          const w = await app.run(WORK_ALIGN_EXPR(i));
          near(w.dCenter, 0, 1, `${view.name}: reply ${i} hovered: its icon on the work's marks' column`);
          await walkDown(app, T, ".ag-tl", `[...(${T}).querySelectorAll(':scope > .btw .alh')].at(-1)`, `(${T}).querySelector(':scope > .ag-tl > .ib')`, `${view.name}: work reply ${i}, walked down from its last line`);
        }
        await pointAt(app, 2, 2);
      } else {
        step(`work: ${view.name}, layout-lint's floors and overlap rule on the rows after work`);
        const said = [];
        for (const i of [A, B, C, D]) {
          if (i === D) for (let k = 0; k < 4; k++) (await app.run(TO_END), await sleep(200));
          else assert.ok(await bringIn(app, `(${turn(i)}).querySelector(':scope > .ag-tl')`));
          const floors = await app.run(FLOORS_EXPR(true));
          const audit = await app.run(AUDIT_EXPR);
          said.push(...floors.issues.filter((x) => x.rule === "touch-target" && ROW_CONTROL.test(x.detail)), ...floors.taps.cut.filter((c) => ROW_CONTROL.test(c.detail)), ...audit.filter((x) => x.rule === "overlapping-controls" && ROW_CONTROL.test(x.detail)));
        }
        assert.deepEqual(said, [], `${view.name}: no touch-target, cut or overlap finding on the rows after work`);
      }
    }
  } finally {
    await mouse.app.close();
    await pad?.app.close();
  }
});

/** Each kind of thread: its turns, the marks its headers are drawn with (its own, then a guest's two looks), and how far
 * under an earlier reply's hover row its own mark stands at the least, by density (a guest's: a picture's, 4px). */
const THREADS = {
  Home: { turns: homeTurns, own: "picture", marks: ["picture", "guest mark", "guest pal"], drawn: ".aav > img", clear: { default: 4, compact: 4, comfortable: 10 } },
  project: { turns: projectTurns, own: "plain", marks: ["plain"], drawn: ".pg", clear: { default: 8, compact: 6, comfortable: 16 } },
};

for (const [kind, K] of Object.entries(THREADS)) test(`an earlier reply's hover row stands clear of the next turn's mark, running or ended, in a ${kind} thread, against a real hub`, { skip: !live && "CHROME is not set", timeout: 900_000 }, async (t) => {
  const { openAppWithRoom: openApp } = await import("./browser.mjs");
  const { AUDIT_EXPR } = await import("./layout-lint.mjs");
  let mouse = null, pad = null;
  // The densities are Appearance's, drawn only on a hub that offers it (appearance/store.ts).
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(had || "{}"), PILL_HUB_FEATURES: "appearance_customization" });
  const open = async (opts) => {
    const app = await openApp({ ...opts, signal: t.signal });
    await app.until("typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true", 30_000);
    return { app, keys: await K.turns(app, (name, args) => cmd(app.hub, name, args)) };
  };
  const away = (app) => pointAt(app, 2, 2);
  try {
    step(`marks: a ${kind} thread, its last turn at work`);
    mouse = await open({ hover: true });
    for (const view of VIEWS) {
      if (view.trackpad && !pad) {
        step("marks: the iPad with its trackpad, its own Chrome and thread");
        pad = await open({ chrome: TRACKPAD_FLAGS });
      }
      const { app, keys } = view.trackpad ? pad : mouse;
      const hovers = !view.touch || !!view.trackpad;
      await setView(app, view, { trackpad: !!view.trackpad });
      /** The thread drawn afresh at a density, its running turn on the page. */
      const fresh = async (density) => {
        await app.run(`(localStorage.setItem('pill.appearance.device', ${J(J({ density }))}), location.reload(), true)`);
        await sleep(600);
        await app.until(`typeof __pill !== 'undefined' && !!${byKey(keys.live)}?.querySelector(':scope > .hd > ${K.drawn}')`, 30_000);
        // Drawn at it, not only kept: a hub that offers no Appearance leaves every density at its default.
        await app.until(`document.documentElement.getAttribute('data-u-density') === ${density === "default" ? "null" : J(density)}`, 10_000);
        for (let i = 0; i < 4; i++) (await app.run(TO_END), await sleep(200));
      };

      step(`marks: ${view.name}, a header before and after Read aloud comes to it`);
      await fresh("default");
      assert.ok(await drawTurn(app, keys.done), `${view.name}: the finished turn drawn`);
      const L = byKey(keys.live), D = byKey(keys.done);
      for (const mark of K.marks) {
        if (mark !== K.own) for (const x of [L, D]) await app.run(AS_GUEST(x, mark));
        const running = await app.run(HEAD_EXPR(L)), ended = await app.run(HEAD_EXPR(D));
        console.log(`${view.name} ${kind} header, ${mark}: ${J({ running, ended })}`);
        assert.deepEqual([running.mark, running.voice, ended.mark, ended.voice], [mark, false, mark, true], `${view.name}: a turn at work has no Read aloud, a finished one has`);
        assert.equal(running.height, view.width <= 600 ? 36 : 32, `${view.name}: ${mark}: the header's one height`);
        assert.ok(running.markTop >= 2, `${view.name}: a running turn's ${mark} stands inside its turn, 2px in at least (${running.markTop})`);
        for (const k of ["markTop", "markBottom", "name", "height"]) near(running[k], ended[k], 0.5, `${view.name}: ${mark}: a running turn's header as a finished one's (${k})`);
        for (const [what, off] of Object.entries(ended.off)) near(off, 0, 1, `${view.name}: ${mark}: the ${what} on the line's middle`);
        // The very turn, as it ends: Read aloud comes to its header and nothing in it moves.
        await app.run(`(${L}).querySelector(':scope > .hd').append((${D}).querySelector(':scope > .hd > .plb').cloneNode(true))`);
        const now = await app.run(HEAD_EXPR(L));
        assert.deepEqual({ ...now, off: null }, { ...running, voice: true, off: null }, `${view.name}: ${mark}: Read aloud comes and nothing moves`);
        // And as it listens for an answer, a taller pill in the same line. Not at a phone's width, where the pill is
        // squeezed and wraps (canvas.css `.pll`), so what it measures there is only said.
        await app.run(AS_LISTENING(L));
        const listening = await app.run(HEAD_EXPR(L));
        console.log(`${view.name} ${kind} header, ${mark}, listening: ${J(listening)}`);
        if (view.width > 600) for (const k of ["markTop", "markBottom", "name", "height"]) near(listening[k], ended[k], 0.5, `${view.name}: ${mark}: listening, the header as with Read aloud (${k})`);
        await app.run(`(${L}).querySelector(':scope > .hd > .pll').remove()`);
      }

      if (!hovers) {
        step(`marks: ${view.name}, Read aloud's target and the rows' around it`);
        await fresh("default");
        assert.ok(await drawTurn(app, keys.done) && (await bringIn(app, `${byKey(keys.done)}.querySelector(':scope > .hd')`)), `${view.name}: the finished turn's header on screen`);
        const said = (await app.run(AUDIT_EXPR)).filter((i) => i.rule === "overlapping-controls" && (ROW_CONTROL.test(i.detail) || /Read aloud/.test(i.detail)));
        assert.deepEqual(said, [], `${view.name}: Read aloud shares no more than 4px with what is over and under it`);
        continue;
      }

      for (const density of ["default", "compact", "comfortable"])
        for (const [from, to] of [["text", "done"], ["work", "done"], ["text", "live"], ["work", "live"]]) {
          await fresh(density);
          assert.ok(await drawTurn(app, keys[from]), `${view.name}: the earlier reply drawn`);
          const T = byKey(keys[from]), N = byKey(keys[to]);
          // Its next neighbour drawn too (the thread is short enough that both are near), what is between them away.
          assert.equal(await app.run(HIDE_BETWEEN(keys[from], keys[to])), true, `${view.name}: both turns on the page`);
          for (const mark of K.marks) {
            if (mark !== K.own) await app.run(AS_GUEST(N, mark));
            const what = `${view.name} ${density}: a reply ending in ${from === "work" ? "work" : "words"} over a ${to === "live" ? "running" : "finished"} turn's ${mark}`;
            await away(app);
            assert.ok(await bringIn(app, `(${T}).querySelector(':scope > .ag-tl')`), `${what}: its row on screen`);
            const rest = await app.run(MARK_UNDER_EXPR(T));
            const said = `(${T}).querySelector(':scope > .ag-tl').previousElementSibling`;
            const at = await app.run(`(() => { const r = (${said}).getBoundingClientRect(); return { x: r.left + 40, y: r.bottom - 10 }; })()`);
            await pointAt(app, at.x, at.y);
            const m = await app.run(MARK_UNDER_EXPR(T));
            console.log(`${what}: ${J(m)}`);
            assert.deepEqual([rest.opacity, m.opacity, m.voice], ["0", "1", to === "done"], `${what}: hidden at rest, shown hovered`);
            assert.equal(m.next, rest.next, `${what}: nothing moves`);
            assert.ok(m.across > 0, `${what}: the two share a column (${J(m)})`);
            const want = mark === K.own ? K.clear[density] : 4;
            assert.ok(m.clear >= want, `${what}: ${want}px clear at least (${J(m)})`);
            const o = await app.run(OVERLAY_EXPR(T));
            assert.ok(o.inStrip && o.clear >= 1, `${what}: inside its strip, clear of the next turn's name (${J(o)})`);
            // The row is the same whatever is under it: walked onto once, over the thread's own mark.
            if (density !== "comfortable" && mark === K.own) await walkDown(app, T, ".ag-tl", said, `(${T}).querySelector(':scope > .ag-tl > .ib')`, `${what}, walked down onto its row`);
          }
        }

      step(`marks: ${view.name}, a member's message hovered over a turn's mark`);
      await fresh("default");
      assert.ok(await drawTurn(app, keys.done));
      const M = `${byKey(keys.done)}.previousElementSibling`;
      assert.ok(await app.run(`(${M}).matches('article.me[data-bub]')`), "the message that asked for it");
      assert.ok(await bringIn(app, `(${M}).querySelector(':scope > .me-tl')`));
      const b = await app.run(`(() => { const r = (${M}).querySelector(':scope > .me-b').getBoundingClientRect(); return { x: r.right - 12, y: r.top + 12 }; })()`);
      await pointAt(app, b.x, b.y);
      const m = await app.run(MARK_UNDER_EXPR(M));
      console.log(`${view.name} ${kind} message over a ${K.own}: ${J(m)}`);
      assert.ok(m.opacity === "1" && (m.across <= -2 || m.clear >= 2), `${view.name}: a message's row beside the next turn's mark, or clear over it (${J(m)})`);
      await away(app);
    }
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
    await mouse?.app.close();
    await pad?.app.close();
  }
});
