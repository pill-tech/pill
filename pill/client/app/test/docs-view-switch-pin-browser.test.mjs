// A document's Edit | Pages switch under a mouse, measured in a page on the demo hub with the File Format Showcase
// seeded. `Board letter.docx` has headings, so its strip holds the Outline tool: the switch, the strip's last word,
// was cut at 1440 and off the edge at 1366 and 1280.
//
//   - In Chrome at 1440×900, 1366×768 and 1280×800, in Dark and in Light, the strip scrolls and the switch stays whole
//     at its end, as far from the edge as where it rests when everything fits (a 1920 window); Pages answers a press.
//     Which of the three the strip fits at is read, never taken as given (a tool more or fewer moves it): where it
//     fits the switch rests as at 1920, where it does not the pin is held, and it never fits at the narrowest.
//   - The tools pass under it: over them the strip's end, from the switch on, is to the pixel the picture it is at
//     the strip's far end with nothing under it. The strip's far-end fade is at its edge while there is more, and gone at the far end.
//   - Every tool is still reached: at the far end none is under the switch, and a tool the keys take stops clear of
//     it, and of its fade while there is more.
//   - The switch ends the strip in every state. A document with something the editor keeps as it is (a field: the
//     showcase's letter with a page number) carries the host's "Some parts view only" eye: it stands before the
//     switch, passes under it with the tools, and at the far end is whole beside it and answers a press. Held at 1440
//     and 1366, and at 1920 where the whole strip fits. Its list, shown by a press, is drawn in the strip between the
//     eye and the switch: neither moves for it, where the strip fits and where it is full.
//   - A file that is view only as a whole (the letter signed: editing would break its signature, so the host calls it
//     protected) has a short strip, no editing tools: the host's eye stands for the View only token, which is not
//     drawn beside it. At 1440 the strip fits or pins as read, the eye before the switch, the switch last, and the
//     eye's list shown leaves both where they were.
//   - Right to left it is the same, mirrored: the switch whole at the strip's end (its left) from its start to its far
//     end, the fade the other way, the keys stopping clear of it. The pin stands inside the tools' own block, as WebKit
//     misplaces one that is the scroller's own child there (document.css).
//   - Left to right that block changes nothing: every tool stands where it does as the strip's own child.
//   - Beside its thread, in a Side Panel 680px wide, the pin is held the same, in both directions. In one 560px wide
//     nothing is pinned: the strip is a phone's, 8px clear of its first tool and of the switch at its two ends. So is a
//     phone's own, at the surface's foot.
//   - In Windows' High Contrast at 834, a tablet's width under a mouse, a pressed tool halfway past the switch's end shows
//     nothing there, in the dark and the light palette and in both directions: High Contrast drops a gradient, and the
//     ground behind the switch is one.
//   - Under a finger nothing is pinned: the strip is the platform's own scroller there.
//   - The same at 1366×768, in both directions, in the engine `BROWSER` names (test/playwright-launch.mjs): Chromium
//     from `CHROME` in `npm test`'s browser lane, WebKit (or Firefox) with `PLAYWRIGHT_DIR=<a folder with playwright>
//     BROWSER=webkit`.
//
// That is the strip of a hub that does not offer the review of tracked changes (`docx_track_changes_ui`): the hubs of the
// two tests that hold it are told to leave that out. Where it is offered, as on every hub, the host's eye stands with the
// review's tools at the menu bar's end instead (`DocumentEditor.tsx` `reviewBar`): whole and pressed there at 1440 and 1366,
// in Dark and in Light, its list naming the field, and the strip under it holds no eye and still ends in the switch.
//
// Skipped where there is no built hub or no browser, as the other suites measured in a page are.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { withHubEnv } from "./integrations-live-node.mjs";
import { BROWSER } from "./playwright-launch.mjs";
import { awayFromFiles, still } from "./minimal-chrome-probe.mjs";
import { reloaded } from "./office-menu-bars-probe.mjs";
import { media } from "./high-contrast-forced-colors-shots.mjs";
import { apart, pngPixels } from "./docs-paper-selection-probe.mjs";
import { AFTER_EYE, BESIDE, EDGE, FADE, FOOT_ENDS, LAYOUT, LENGTHS, MAIN, PRESSED, ROOM, ROW, SIZES, SLIM, STRIP, SWITCH, WORDS, focusTool, pressEye, scrollStrip } from "./docs-view-switch-pin-probe.mjs";

const J = JSON.stringify;
/** What a hub that does not offer the review of tracked changes is told. */
const NO_REVIEW = { PILL_HUB_FEATURES: "-docx_track_changes_ui" };
const HERE = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const ready = existsSync(HUB) && !!process.env.CHROME;
const skip = !ready && "needs target/release/pill-hub and CHROME";
// The engine `BROWSER` names is launched from PLAYWRIGHT_DIR, else it is the headless Chrome `CHROME` names.
const engine = existsSync(HUB) && !!(process.env.PLAYWRIGHT_DIR || process.env.CHROME);
const skipEngine = !engine && "needs target/release/pill-hub and CHROME, or PLAYWRIGHT_DIR (with BROWSER=webkit for WebKit)";

/** The ground behind the switch reaches `px` before it, drawn as a fade (never one flat fill: see document.css). */
const reaches = (ground, px) => !!ground && ground.fades && Math.abs(ground.reach - px) < 0.6;
/** Two boxes on the same spot, to within half a pixel. */
const same = (a, b) => ["x", "y", "w", "h"].every((k) => Math.abs(a[k] - b[k]) < 0.5);

/** The whole strip fits: the switch rests at its end, last, nothing under it, its ground there with nothing to fade. */
function resting(v, at) {
  assert.ok(v.scrollWidth <= v.clientWidth + 1 && !v.more, at(`the whole strip fits (${v.scrollWidth} in ${v.clientWidth})`));
  assert.ok(v.last && v.whole && v.pagesWhole && v.pagesHit, at("the switch ends the strip, whole, and a press on Pages reaches Pages"));
  assert.ok(Math.abs(v.fromEnd - ROOM) < 0.5, at(`the room after the switch (${v.fromEnd}px)`));
  assert.ok(reaches(v.ground, EDGE), at(`nothing to fade when the strip fits; the ground behind the switch is there (${J(v.ground)})`));
  assert.deepEqual(v.under, [], at("nothing is under the switch"));
}

/**
 * The eye's list shown by a press, then put away by another: with it open (a child of the strip, between the eye and
 * the switch) the eye and the switch are where `was` read them. `strip` reads the strip once it stands still.
 */
async function listOpen({ run, strip, was, at }) {
  await run(pressEye);
  const open = await strip("the eye's list shown", (v) => !!v.eye?.open);
  assert.ok(same(open.eye.box, was.eye.box) && same(open.box, was.box) && Math.abs(open.eye.gap - AFTER_EYE) < 0.5, at(`with its list shown the eye and the switch stay where they were (the eye ${J(open.eye.box)}, it was at ${J(was.eye.box)}; ${open.eye.gap}px between them)`));
  await run(pressEye);
  await strip("the eye's list put away", (v) => !!v.eye && !v.eye.open);
  // A list put away hands the keys back to what showed it: taken off again, so what follows starts with none.
  await run(`(document.activeElement?.blur(), true)`);
}

/**
 * The pinned switch held, in a page whose strip is wider than it shows: at rest, at the strip's far end, and with the
 * keys on a tool that was under it. `run` evaluates in the page and `picture` reads a box of it as drawn; each read
 * waits for the strip to stand still in the state it is after (`still`), never a fixed pause. `eye`: the file has
 * something the editor keeps as it is, so the host's eye is in the strip, before the switch. Says what it measured.
 */
async function pinned({ run, picture, at, room = ROOM, eye = false }) {
  const strip = (what, ok = () => true) => still({ run }, STRIP, { ok: (v) => !!v && ok(v), scope: `${MAIN} .dlv-docs-head`, what: at(what), reads: 4 });
  // The eye comes once the host has read what the file holds: waited for where it is expected.
  const rest = await strip("the strip as the file opens", (v) => v.more && !!v.eye === eye);
  assert.deepEqual({ coarse: rest.coarse, scrollLeft: rest.scrollLeft }, { coarse: false, scrollLeft: 0 }, at("a mouse, the strip at its start"));
  assert.ok(rest.outline, at("the document has headings, so Outline is in its strip"));
  assert.ok(rest.scrollWidth > rest.clientWidth + 1, at(`the strip is wider than it shows (${rest.scrollWidth} in ${rest.clientWidth})`));
  assert.ok(rest.last, at("the switch ends the strip"));
  assert.equal(!!rest.eye, eye, at(eye ? "the host's eye is in the strip" : "no eye in this file's strip"));
  if (eye) assert.ok(rest.eye.before, at("the eye stands before the switch"));
  assert.equal(rest.position, "sticky", at("the switch is pinned"));
  assert.ok(rest.whole && rest.pagesWhole, at("the switch is whole, Pages with it"));
  assert.ok(rest.pagesHit, at("a press on Pages reaches Pages"));
  assert.ok(Math.abs(rest.fromEnd - room) < 0.5, at(`as far from the edge as where it rests when everything fits (${rest.fromEnd}px, ${room} there)`));
  assert.ok(rest.under.length > 0, at("tools are under it"));
  assert.ok(reaches(rest.ground, FADE), at(`the band's ground is behind it to the strip's end, and fades in before it where the strip's far-end fade was (${J(rest.ground)})`));
  assert.equal(rest.fade, "0px", at("the strip's own far-end fade gives way to the switch's"));
  // The ground reaches past the switch's own box on both sides: it adds nothing to how far the strip scrolls.
  const lengths = await run(LENGTHS);
  assert.deepEqual([lengths.pinned, lengths.again], [lengths.plain, lengths.plain], at(`the pin adds nothing to the strip's length (${J(lengths)})`));
  assert.equal(rest.ground.to, rest.rtl ? "left" : "right", at("the ground fades in toward the strip's end, the way it is written"));
  // The tools' block lays them out as the strip did when they were its own children, scrolled or not. (Right to left
  // the bare strip is where WebKit misplaces the pin, so it is read left to right.)
  const layout = async (where) => {
    if (rest.rtl) return;
    const v = await run(LAYOUT);
    assert.ok(v.tools > 2 && v.block === v.bare && v.again === v.block, at(`${where}: every tool stands where it would as the strip's own child (${v.block} in the block, ${v.bare} bare)`));
  };
  await layout("at its start");
  // One box of whole pixels for both pictures: from the switch's start to the strip's end, the strip's whole height.
  const box = { x: Math.floor(rest.cover.x), y: Math.floor(rest.cover.y), w: Math.ceil(rest.cover.x + rest.cover.w) - Math.floor(rest.cover.x), h: Math.ceil(rest.cover.y + rest.cover.h) - Math.floor(rest.cover.y) };
  const over = await picture(box);

  // Halfway: the switch has not moved, whole, the tools passing under it; its fade there.
  await run(scrollStrip(Math.round((rest.scrollWidth - rest.clientWidth) / 2)));
  const mid = await strip("the strip halfway", (v) => v.scrollLeft > 0 && v.more);
  assert.ok(same(mid.box, rest.box) && mid.whole && mid.pagesWhole && mid.pagesHit && Math.abs(mid.fromEnd - room) < 0.5, at(`halfway (${mid.scrollLeft}) the switch has not moved and answers a press (${J(mid.box)}, it was at ${J(rest.box)})`));
  assert.ok(reaches(mid.ground, FADE), at(`halfway the fade is there (${J(mid.ground)})`));
  await layout("halfway");

  // The strip at its far end: every tool out from under the switch, which has not moved; no fade. (Scrolled there
  // again if the strip grew meanwhile: a file's font name settles in it a moment after it opens.)
  let end = null;
  for (let n = 0; n < 4 && !(end && end.scrollLeft >= end.scrollWidth - end.clientWidth - 1); n++) {
    await run(scrollStrip(99_999));
    end = await strip("the strip at its far end", (v) => v.scrollLeft > 0);
  }
  assert.ok(Math.abs(end.scrollLeft - (end.scrollWidth - end.clientWidth)) <= 1, at(`the far end (${end.scrollLeft} of ${end.scrollWidth - end.clientWidth})`));
  assert.equal(end.more, false, at("nothing more past the far end"));
  assert.deepEqual(end.under, [], at("at the far end no tool is under the switch"));
  if (eye) assert.ok(end.eye.whole && end.eye.clear && end.eye.hit && Math.abs(end.eye.gap - AFTER_EYE) < 0.5, at(`at the far end the eye is whole beside the switch and answers a press (${J(end.eye)}, ${AFTER_EYE}px between them)`));
  assert.ok(same(end.box, rest.box), at(`the switch has not moved (${J(end.box)}, it was at ${J(rest.box)})`));
  assert.ok(reaches(end.ground, EDGE), at(`no fade at the far end, the ground still behind the switch (${J(end.ground)})`));
  await layout("at its far end");
  const clear = await picture(box);
  assert.deepEqual([over.w, over.h], [clear.w, clear.h], at("the two pictures of the strip's end are of a size"));
  // Where the strip is full, the eye's list shown: the eye keeps its room before the switch.
  if (eye) await listOpen({ run, strip, was: end, at: (what) => at(`the far end: ${what}`) });
  let worst = 0;
  for (let y = 0; y < over.h; y++) for (let x = 0; x < over.w; x++) worst = Math.max(worst, apart(over.rgb(x, y), clear.rgb(x, y)));
  // To the pixel where the two stand on the same spot: no tool's ink, and the switch's words drawn the same way (over
  // a flat fill Chrome gives them sub-pixel edges at the far end). An engine that keeps scroll offsets whole (WebKit)
  // leaves the switch a fraction of a pixel off there: its letters' edges may differ, a tool's ink showing may not.
  const slack = Math.abs(end.box.x - rest.box.x) < 0.01 ? 2 : 96;
  assert.ok(worst <= slack, at(`over tools the strip's end, from the switch on, is drawn as over none (a pixel ${worst} apart, ${slack} allowed)`));

  // The keys: a tool that was under the switch, taken by the keyboard, stops clear of it, and of its fade while the
  // strip has more past it (the last tool is reached only at the far end, where there is no fade: it stops beside the
  // switch). The first and the last of them, each from the strip's start.
  // Back at its start: the fade and the switch where they were.
  await run(scrollStrip(0));
  const back = await strip("the strip back at its start", (v) => v.scrollLeft === 0 && v.more);
  assert.ok(reaches(back.ground, FADE) && same(back.box, rest.box), at(`back at its start, the fade and the switch where they were (${J(back.box)}, ${J(back.ground)})`));
  assert.ok(rest.underOn.length > 0, at(`a tool under the switch that the keys can take (${rest.under.join(", ")})`));
  const taken = [];
  for (const name of new Set([rest.underOn[0], rest.underOn.at(-1)])) {
    await run(scrollStrip(0));
    await strip("the strip back at its start", (v) => v.scrollLeft === 0 && v.more && !v.focused);
    assert.ok(await run(focusTool(name)), at(`${name} takes the keys`));
    const keys = await strip(`the keys on ${name}`, (v) => v.focused?.label === name);
    const room = keys.more ? FADE : 0;
    assert.ok(keys.focused.clear >= room - 0.5, at(`${name}, taken by the keys, stops clear of the switch${keys.more ? " and its fade" : ""} (${keys.focused.clear}px before it, ${room} wanted)`));
    assert.ok(same(keys.box, rest.box), at(`the switch has not moved (${J(keys.box)})`));
    await run(`(document.activeElement?.blur(), true)`);
    taken.push(`${name} ${keys.focused.clear}px before it${keys.more ? "" : " (the far end)"}`);
  }
  return { box: rest.box, said: `strip ${rest.scrollWidth} in ${rest.clientWidth} · switch ${rest.box.w}×${rest.box.h}, ${rest.fromEnd}/${mid.fromEnd}/${end.fromEnd}px from the end at the start/halfway (${mid.scrollLeft})/far end (${end.scrollLeft}) · under it at rest: ${rest.under.join(", ")} · over tools ${worst} apart from over none · by the keys: ${taken.join("; ")}` };
}

test("in Chrome, under a mouse: a document's Edit | Pages switch stays whole at the strip's end at 1440, 1366 and 1280, the tools and the host's eye passing under it, in Dark and in Light, and right to left", { skip, timeout: 600_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { seedLetterWithField, seedShowcase, seedSignedLetter } = await import("../demo/deliverables-showcase.mjs");
  const app = await withHubEnv(NO_REVIEW, () => openApp({ width: 1440, height: 900, hover: true, signal: t.signal }));
  try {
    const w = await seedShowcase(app.hub, { log: () => {} });
    // The same letter with a page-number field: the editor keeps a field as it is, so its strip carries the host's eye.
    const field = await seedLetterWithField(app.hub, w);
    // The letter signed: view only as a whole, so its strip carries the host's eye in place of the View only token.
    const signed = await seedSignedLetter(app.hub, w);
    /** A document (the showcase's letter, or `file`) open afresh at a window's size, its strip at rest and the pointer off it; `rtl`: in a page written right to left. */
    const open = async (width, height, touch = false, rtl = false, file = w.files.docx.deliverable) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await reloaded(app);
      await awayFromFiles(app);
      if (rtl) await app.run(`(document.documentElement.dir = "rtl", true)`);
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(file)} } })`);
      await app.until(`!!document.querySelector(${J(SWITCH)})`, 45_000);
      await app.run(`document.fonts.ready.then(() => true)`);
      if (!touch) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: Math.round(width / 2), y: height - 120, button: "none", buttons: 0 });
    };
    /** The letter beside its thread, afresh, in a Side Panel `width` wide (a dragged width is kept as `dl.panel`): how wide it is drawn. */
    const beside = async (width, rtl) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
      await app.run(`(localStorage.setItem("dl.panel", ${J(String(width))}), true)`);
      await reloaded(app);
      await awayFromFiles(app);
      if (rtl) await app.run(`(document.documentElement.dir = "rtl", true)`);
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "thread", id: ${J(w.thread)} } })`);
      const card = `document.querySelector(${J(`.dlc[data-deliverable="${w.files.docx.deliverable}"]`)})`;
      await app.until(`!!${card}`, 30_000);
      await app.run(`((c) => { c.scrollIntoView({ block: "center" }); (c.querySelector(".dlc-crop") ?? c.querySelector(".dlc-act")).click(); return true; })(${card})`);
      await app.until(`!!document.querySelector(${J(`${MAIN}[data-placement=panel]`)}) && !!document.querySelector(${J(SWITCH)})`, 45_000);
      await app.run(`document.fonts.ready.then(() => true)`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 720, y: 890, button: "none", buttons: 0 });
      return app.run(`Math.round(document.querySelector(${J(MAIN)}).getBoundingClientRect().width)`);
    };
    const read = (what, ok = () => true) => still(app, STRIP, { ok: (v) => !!v && ok(v), scope: `${MAIN} .dlv-docs-head`, what, reads: 4 });
    const picture = async (box) => pngPixels(Buffer.from((await app.send("Page.captureScreenshot", { format: "png", clip: { x: box.x, y: box.y, width: box.w, height: box.h, scale: 1 } })).data, "base64"));

    for (const mode of ["dark", "light"]) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
      // Where the switch rests when the whole strip fits.
      await open(1920, 1000);
      const fits = await read(`${mode}, 1920: the strip as the file opens`, (v) => v.window === 1920);
      assert.ok(fits.outline, `${mode}: the document has headings, so Outline is in its strip`);
      resting(fits, (what) => `${mode}, 1920: ${what}`);

      /**
       * A file at a size: the pin held where the strip is wider than it shows, the switch at rest where it fits. Says
       * which. `rtl`: in a page written right to left.
       * `word`: what the eye is called (it is asked for, and where the strip fits the eye is held there: whole
       * beside the switch, its list shown leaving both where they were; where it does not, `pinned` holds it).
       */
      const held = async (width, height, file, eye, word = null, rtl = false) => {
        const at = (what) => `${mode}, ${width}×${height}${rtl ? ", right to left" : ""}${eye ? ", with the eye" : ""}: ${what}`;
        await open(width, height, false, rtl, file);
        const first = await read(at("the strip as the file opens"), (v) => v.window === width && v.rtl === rtl && !!v.eye === eye);
        if (word) assert.ok(first.eye.label.startsWith(`${word}:`), at(`the eye says ${word} (${first.eye.label})`));
        if (first.scrollWidth <= first.clientWidth + 1) {
          resting(first, at);
          assert.ok(same(first.box, { ...fits.box, x: first.box.x }) && Math.abs(first.fromEnd - fits.fromEnd) < 0.5, at(`the switch rests as it does at 1920 (${J(first.box)})`));
          if (eye && word) {
            assert.ok(first.eye.before && first.eye.whole && first.eye.clear && first.eye.hit && Math.abs(first.eye.gap - AFTER_EYE) < 0.5, at(`the eye stands whole before the switch, which ends the strip (${J(first.eye)})`));
            await listOpen({ run: app.run, strip: (what, ok) => read(at(what), ok), was: first, at });
          }
          t.diagnostic(`${mode} ${width}×${height}${rtl ? ", right to left" : ""}${eye ? ", with the eye" : ""}: the whole strip fits (${first.scrollWidth} in ${first.clientWidth}); the switch at rest, ${first.fromEnd}px from the end`);
          return false;
        }
        const got = await pinned({ run: app.run, picture, at, room: fits.fromEnd, eye });
        assert.ok(Math.abs(got.box.w - fits.box.w) < 0.5 && Math.abs(got.box.h - fits.box.h) < 0.5, at(`the switch's own size (${got.box.w}×${got.box.h})`));
        t.diagnostic(`${mode} ${width}×${height}${rtl ? ", right to left" : ""}${eye ? ", with the eye" : ""}: ${got.said}`);
        return true;
      };
      const pins = [];
      for (const [width, height] of SIZES) pins.push(await held(width, height, w.files.docx.deliverable, false));
      assert.ok(pins.at(-1), `${mode}: at the narrowest size the strip is wider than it shows, so the pin is held (pinned at ${SIZES.filter((_, i) => pins[i]).map((s) => s[0]).join(", ") || "none"})`);

      // The letter with a field: its strip carries the eye. Where the whole strip fits, the eye and the switch stand
      // together at its end, the switch last; where it does not, the eye passes under the pinned switch with the tools.
      await open(1920, 1000, false, false, field.deliverable);
      const wide = await read(`${mode}, 1920, with the eye: the strip as the file opens`, (v) => v.window === 1920 && !!v.eye);
      resting(wide, (what) => `${mode}, 1920, with the eye: ${what}`);
      assert.ok(wide.eye.before, `${mode}, 1920: the eye stands before the switch, which ends the strip`);
      assert.ok(Math.abs(wide.fromEnd - ROOM) < 0.5 && same(wide.box, fits.box), `${mode}, 1920: the switch rests where it does with no eye (${J(wide.box)}, ${J(fits.box)})`);
      assert.ok(wide.eye.whole && wide.eye.clear && wide.eye.hit && Math.abs(wide.eye.gap - AFTER_EYE) < 0.5, `${mode}, 1920: the eye is whole beside the switch, at the strip's end with it (${J(wide.eye)})`);
      // Where the strip has room to spare, the eye's list shown: the room is not shared out again, the eye stays put.
      await listOpen({ run: app.run, strip: (what, ok) => read(`${mode}, 1920, with the eye: ${what}`, ok), was: wide, at: (what) => `${mode}, 1920, with the eye: ${what}` });
      const eyed = [];
      for (const [width, height] of SIZES.slice(0, 2)) eyed.push(await held(width, height, field.deliverable, true));
      assert.ok(eyed.at(-1), `${mode}, with the eye: at ${SIZES[1][0]} the strip is wider than it shows, so the eye is held passing under the pinned switch`);

      // The letter signed, view only as a whole: no editing tools, so a short strip. The host's eye stands for the
      // View only token (the editor draws none of its own beside it), before the switch, which ends the strip; whether
      // the strip fits at 1440 or the pin is held there is read.
      const [vw, vh] = SIZES[0];
      await held(vw, vh, signed.deliverable, true, "View only");
      assert.equal(await app.run(`document.querySelectorAll(${J(`${ROW} .dlv-view-only`)}).length`), 0, `${mode}, ${vw}×${vh}, view only: the eye stands for the View only token, which is not drawn beside it`);
      assert.equal(await app.run(`document.querySelectorAll(${J(`${ROW} .dlv-save-tool`)}).length`), 0, `${mode}, ${vw}×${vh}, view only: no Save in its strip`);

      // Right to left at 1366, the letter and the letter with a field: the pin held as it is left to right, mirrored.
      const [rw, rh] = SIZES[1];
      for (const [file, eye] of [[w.files.docx.deliverable, false], [field.deliverable, true]]) assert.ok(await held(rw, rh, file, eye, null, true), `${mode}, ${rw}×${rh}, right to left${eye ? ", with the eye" : ""}: the strip is wider than it shows, so the pin is held`);

      // Beside the thread, by the Side Panel's width: pinned at 680, not at 560, left to right and right to left. (The
      // file is drawn inside the panel's own edge, a pixel or two narrower.)
      const near = (got, want, what) => assert.ok(got <= want && got >= want - 4, `${what}: drawn ${got} wide`);
      for (const rtl of [false, true]) {
        const said = (px) => `${mode}, a Side Panel of ${px}${rtl ? ", right to left" : ""}`;
        near(await beside(BESIDE, rtl), BESIDE, said(BESIDE));
        const got = await pinned({ run: app.run, picture, at: (what) => `${said(BESIDE)}: ${what}`, room: fits.fromEnd });
        t.diagnostic(`${said(BESIDE)}: ${got.said}`);
        near(await beside(SLIM, rtl), SLIM, said(SLIM));
        const start = await read(`${said(SLIM)}: the strip as the file opens`, (v) => v.more && v.rtl === rtl);
        assert.notEqual(start.position, "sticky", `${said(SLIM)}: the switch is not pinned`);
        assert.equal(start.ground, null, `${said(SLIM)}: nor has it a ground or a fade of its own`);
        assert.equal(start.fade, `${FADE}px`, `${said(SLIM)}: the strip's far-end fade is its own`);
        assert.ok(!start.whole, `${said(SLIM)}: the switch is past the strip's end until it is scrolled to`);
        assert.ok(Math.abs(start.fromStart - ROOM) < 0.5, `${said(SLIM)}: the room before the first tool (${start.fromStart}px)`);
        await app.run(scrollStrip(99_999));
        const end = await read(`${said(SLIM)}: the strip at its far end`, (v) => v.scrollLeft > 0 && !v.more);
        assert.ok(end.whole && end.pagesHit && end.last, `${said(SLIM)}: at the far end the switch is whole and answers a press`);
        assert.ok(Math.abs(end.fromEnd - ROOM) < 0.5, `${said(SLIM)}: the room after the switch (${end.fromEnd}px)`);
        t.diagnostic(`${said(SLIM)}: not pinned; strip ${start.scrollWidth} in ${start.clientWidth}, ${start.fromStart}px before the first tool, ${end.fromEnd}px after the switch`);
      }
    }

    // Under a finger (a tablet upright), last: Chrome drops the launch flags' mouse once touch emulation has been on.
    await open(834, 1194, true);
    const finger = await read("a tablet under a finger: the strip as the file opens", (v) => v.window === 834);
    assert.equal(finger.coarse, true, "a finger");
    assert.notEqual(finger.position, "sticky", "under a finger the switch is not pinned");
    assert.equal(finger.ground, null, "under a finger the switch has no ground or fade of its own");
    assert.equal(finger.fade, finger.more ? `${FADE}px` : "0px", "under a finger the strip's far-end fade is its own");

    // A phone's strip, at the surface's foot: as far from the screen's two edges.
    for (const rtl of [false, true]) {
      const said = `a phone's strip${rtl ? ", right to left" : ""}`;
      await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
      await reloaded(app);
      await awayFromFiles(app);
      if (rtl) await app.run(`(document.documentElement.dir = "rtl", true)`);
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.files.docx.deliverable)} } })`);
      await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-bottom [data-strip] .dlv-office-viewswitch`)})`, 45_000);
      const ends = await still(app, `await ${FOOT_ENDS}`, { ok: (v) => !!v && v.rtl === rtl, what: said });
      assert.ok(Math.abs(ends.start - ROOM) < 0.5 && Math.abs(ends.end - ROOM) < 0.5, `${said}: the room at its two ends (${J(ends)})`);
      t.diagnostic(`${said}: ${ends.start}px and ${ends.end}px at its ends`);
    }
  } finally {
    await app.close();
  }
});

test("on a hub that offers the review of tracked changes, the host's eye stands in the review's bar: whole, pressed, its list naming the field, at 1440 and 1366, in Dark and in Light", { skip, timeout: 240_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { seedLetterWithField, seedShowcase } = await import("../demo/deliverables-showcase.mjs");
  const app = await withHubEnv(null, () => openApp({ width: 1440, height: 900, hover: true, signal: t.signal }));
  try {
    const w = await seedShowcase(app.hub, { log: () => {} });
    const field = await seedLetterWithField(app.hub, w);
    const EYE = `${MAIN} .dlv-rl-bar > .dlv-cap-pill`;
    for (const mode of ["dark", "light"]) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
      for (const [width, height] of SIZES.slice(0, 2)) {
        const at = (what) => `${mode}, ${width}×${height}: ${what}`;
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
        await reloaded(app);
        await awayFromFiles(app);
        await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(field.deliverable)} } })`);
        await app.until(`!!document.querySelector(${J(EYE)}) && !!document.querySelector(${J(SWITCH)})`, 45_000);
        const v = await still(app, `(() => {
          const e = document.querySelector(${J(EYE)}), r = e?.getBoundingClientRect(), s = document.querySelector(${J(SWITCH)}), run = s?.parentElement;
          if (!r) return null;
          const on = document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2);
          return { word: e.getAttribute("aria-label"), box: [r.left, r.top, r.right, r.bottom].map(Math.round), inside: r.left >= 0 && r.right <= innerWidth && r.width >= 28 && r.height >= 28, hit: e.contains(on), eyes: document.querySelectorAll(${J(`${MAIN} .dlv-cap-pill`)}).length, last: run.lastElementChild === s };
        })()`, { ok: (x) => !!x, scope: `${MAIN} .dlv-docs-head`, what: at("the review's bar as the file opens"), reads: 4 });
        assert.ok(v.word.startsWith("Some parts view only") && v.inside && v.hit, at(`the eye is whole in the bar, and a press reaches it (${J(v)})`));
        assert.deepEqual([v.eyes, v.last], [1, true], at(`one eye, and the strip still ends in the switch (${J(v)})`));
        await app.run(`(document.querySelector(${J(EYE)}).click(), true)`);
        await app.until("!!document.querySelector('.dlv-cap-pop .dlv-cap-list li')", 5_000);
        assert.deepEqual(await app.run("[...document.querySelectorAll('.dlv-cap-pop .dlv-cap-list strong')].map((e) => e.textContent.trim())"), ["Fields"], at("its list names what is kept as it is"));
      }
    }
  } finally {
    await app.close();
  }
});

test("in High Contrast at 834, under a mouse: a pressed tool passing under the switch never shows past its end, in either palette and either direction", { skip, timeout: 240_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
  const app = await withHubEnv(null, () => openApp({ width: 834, height: 1194, hover: true, signal: t.signal }));
  try {
    const w = await seedShowcase(app.hub, { log: () => {} });
    const mouse = (type, [x, y], more = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, ...more });
    for (const mode of ["ink", "paper"]) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode === "ink" ? "dark" : "light")}), true)`);
      await app.send("Emulation.setEmulatedMedia", { features: media({ finger: false, mode, forced: true }) });
      for (const rtl of [false, true]) {
        const at = (what) => `High Contrast, ${mode}${rtl ? ", right to left" : ""}: ${what}`;
        await reloaded(app);
        await awayFromFiles(app);
        if (rtl) await app.run(`(document.documentElement.dir = "rtl", true)`);
        await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.files.docx.deliverable)} } })`);
        await app.until(`matchMedia("(forced-colors: active)").matches && !!document.querySelector(${J(SWITCH)}) && !!${WORDS}`, 45_000);
        await app.run(`document.fonts.ready.then(() => true)`);
        // The caret in the letter's words, by a real press, and the pointer off the strip.
        const word = await still(app, WORDS, { what: at("the words to press"), reads: 4 });
        await mouse("mousePressed", word, { button: "left", buttons: 1, clickCount: 1 });
        await mouse("mouseReleased", word, { button: "left", clickCount: 1 });
        await mouse("mouseMoved", [417, 1100]);
        await app.until(`${PRESSED}.length > 0`, 10_000);
        const strip = (what, ok) => still(app, STRIP, { ok: (v) => !!v && v.rtl === rtl && ok(v), scope: `${MAIN} .dlv-docs-head`, what: at(what), reads: 4 });
        const picture = async (v) => {
          // From the switch's start to the strip's end, whole pixels inside it: the fade before the switch is not in it.
          const x = Math.ceil(v.cover.x), y = Math.ceil(v.cover.y), right = Math.floor(v.cover.x + v.cover.w), foot = Math.floor(v.cover.y + v.cover.h);
          return pngPixels(Buffer.from((await app.send("Page.captureScreenshot", { format: "png", clip: { x, y, width: right - x, height: foot - y, scale: 1 } })).data, "base64"));
        };
        await app.run(scrollStrip(99_999));
        const end = await strip("the strip at its far end", (v) => v.scrollLeft > 0 && !v.more);
        assert.deepEqual([end.position, end.coarse, end.under], ["sticky", false, []], at("pinned, a mouse, and nothing under the switch at the far end"));
        assert.ok(reaches(end.ground, EDGE), at(`the ground behind the switch is there (${J(end.ground)})`));
        const clear = await picture(end);
        const pressed = await app.run(PRESSED);
        assert.ok(pressed.length > 0, at("a pressed tool passes under the switch"));
        for (const tool of pressed) {
          await app.run(scrollStrip(tool.at));
          const over = await strip(`${tool.label} under the switch's end`, (v) => v.more && Math.abs(v.scrollLeft - tool.at) <= 1);
          assert.ok(over.under.includes(tool.label) && same(over.box, end.box), at(`${tool.label} is under the switch, which has not moved (${over.under.join(", ")})`));
          assert.ok(reaches(over.ground, FADE), at(`the ground fades in before the switch (${J(over.ground)})`));
          const got = await picture(over);
          assert.deepEqual([got.w, got.h], [clear.w, clear.h], at("the two pictures are of a size"));
          let worst = 0;
          for (let y = 0; y < got.h; y++) for (let x = 0; x < got.w; x++) worst = Math.max(worst, apart(got.rgb(x, y), clear.rgb(x, y)));
          assert.ok(worst <= 2, at(`with ${tool.label}, pressed, half past the switch's end, the strip's end is drawn as over nothing (a pixel ${worst} apart)`));
          t.diagnostic(at(`${tool.label} at ${tool.at}: ${worst} apart`));
        }
      }
    }
  } finally {
    await app.close();
  }
});

test(`in ${BROWSER}, under a mouse at 1366×768: the switch stays whole at the strip's end, the tools and the host's eye pass under it and the keys stop clear of it, left to right and right to left, in Dark and in Light`, { skip: skipEngine, timeout: 420_000 }, async (t) => {
  const { demoEnv, ephemeralTmpdir, parseAppPort } = await import("./browser.mjs");
  const { seedLetterWithField, seedShowcase } = await import("../demo/deliverables-showcase.mjs");
  const { launchBrowser } = await import("./playwright-launch.mjs");
  const tmp = ephemeralTmpdir();
  const dir = mkdtempSync(join(tmp, "pill-pin-"));
  const demo = spawn(process.execPath, [resolve(HERE, "../demo/run.mjs"), "--port", "0", "--dir", dir, "--threads", "0"], { env: { ...demoEnv(tmp), PILL_DEMO_HUB_ENV: J(NO_REVIEW) }, stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  demo.stderr.on("data", (d) => (log += d));
  let browser;
  try {
    const port = await new Promise((res, rej) => {
      let said = "";
      demo.stdout.on("data", (d) => {
        said += d;
        const p = parseAppPort(said);
        if (p) res(p);
      });
      demo.on("error", (e) => rej(new Error(`the demo did not start: ${e.message}`)));
      demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${log.slice(-2000)}`)));
    });
    const w = await seedShowcase(join(dir, "hub"), { log: () => {} });
    const field = await seedLetterWithField(join(dir, "hub"), w);
    browser = await launchBrowser();
    t.diagnostic(`${BROWSER} ${browser.version()}`);
    const [width, height] = SIZES[1];
    for (const mode of ["ink", "paper"]) {
      const at = (what) => `${BROWSER}, ${mode === "ink" ? "dark" : "light"}, ${width}×${height}: ${what}`;
      const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: 1 });
      try {
        await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
        const page = await ctx.newPage();
        const run = (expr) => page.evaluate(expr);
        const until = (expr, ms = 20_000) => page.waitForFunction(expr, null, { timeout: ms, polling: 100 });
        await page.goto(`http://127.0.0.1:${port}/?mode=${mode}`);
        await until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
        // The showcase's letter, then the letter with a field, whose strip carries the host's eye; then both right to left.
        const files = [[w.files.docx.deliverable, false], [field.deliverable, true]];
        for (const [file, eye, rtl] of [...files.map((f) => [...f, false]), ...files.map((f) => [...f, true])]) {
          if (eye || rtl) await awayFromFiles({ run, until });
          await run(`(document.documentElement.dir = ${J(rtl ? "rtl" : "ltr")}, true)`);
          await run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(file)} } })`);
          await until(`!!document.querySelector(${J(SWITCH)})`, 45_000);
          await run(`document.fonts.ready.then(() => true)`);
          await page.mouse.move(Math.round(width / 2), height - 120);
          const held = await pinned({ run, picture: async (box) => pngPixels(await page.screenshot({ clip: { x: box.x, y: box.y, width: box.w, height: box.h } })), at: (what) => at(`${rtl ? "right to left, " : ""}${eye ? "with the eye: " : ""}${what}`), eye });
          t.diagnostic(`${mode === "ink" ? "dark" : "light"}${rtl ? ", right to left" : ""}${eye ? ", with the eye" : ""}: ${held.said}`);
        }
      } finally {
        await ctx.close();
      }
    }
  } finally {
    await browser?.close().catch(() => {});
    // The demo is asked to stop (so it stops its hub), and killed if it has not in 5 s.
    if (demo.exitCode === null && demo.signalCode === null) {
      const gone = new Promise((r) => demo.once("exit", r));
      demo.kill("SIGTERM");
      const late = setTimeout(() => demo.kill("SIGKILL"), 5_000);
      await gone;
      clearTimeout(late);
    }
    for (const s of [demo.stdout, demo.stderr]) s?.destroy();
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  }
});
