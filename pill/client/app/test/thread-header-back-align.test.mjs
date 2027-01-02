// A thread's head on every frame (first itm_01MAFH6DS4TW91V7GZ0ZMC9SND, waves/active #52545, when Back stood in it; now its
// trail). What the sheets say, read from them; and, live in Chrome against a real hub, the head's own buttons within 1px
// of the line they stand on: a finger's on the trail's, a mouse's on the title's first; New discussion's on one:
// on the desktop (1440x900, a mouse), both iPads (1376x1032, 834x1194, a finger) and the phone (390x844, a finger), in
// Dark and Light, on New discussion, New thread, Home's Threads, a thread of one line, a thread wrapped to two, a fork,
// the second of two panes and a sub-agent's run; each again with the sync's words up; and right to left. Off the phone a
// calm New discussion or New thread is two lines (design/new-start.css): the title and its pill on theirs, in the middle
// of the pane; the trail and the sync's words on the pane's top line. With them, the
// line under a title right under its words, a finger's 44px on the title, and the head still as a title is renamed. The
// pictures are test/thread-header-back-align-shots.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const at = (css, rule) => {
  const i = css.indexOf(rule);
  assert.ok(i >= 0, rule);
  return i;
};

test("the sheets: New thread's and Home's heads on their middle line everywhere; a thread's and a run's on their buttons' top", () => {
  const app = read("design/app.css");
  // No longer only off the phone.
  assert.doesNotMatch(app, /\.app\.r27:not\(\.phn\)>\.home-th>\.thh\{align-items:center\}/);
  assert.match(app, /\.bd \.app\.r27\.phn>\.th>\.thh\{flex:none;align-items:flex-start;/);
  const fresh = at(app, ".bd .app.r27>.th:is(.home-th,.fresh)>.thh{align-items:center}");
  const freshWho = at(app, ".bd .app.r27>.th:is(.home-th,.fresh)>.thh>.who{padding-top:0}");
  // After the phone's head and the mouse's 3px, which they outweigh by order alone (the same specificity).
  assert.ok(fresh > at(app, ".bd .app.r27.phn>.th>.thh{flex:none;align-items:flex-start;"));
  assert.ok(freshWho > at(app, ".bd .app.r27:not(.phn)>.th>.thh>.who{padding-top:3px}"));
  assert.ok(freshWho > at(app, ".bd .app.r27.phn>.th>.thh>.who{padding-top:0}"));
  const touch = read("design/tablet-touch.css");
  const coarse = touch.slice(touch.indexOf("@media (pointer:coarse){"));
  assert.match(coarse, /\.bd \.app\.r27:not\(\.phn\)>\.th>\.thh \.ib\{width:44px;height:44px\}[\s\S]*?\.bd \.app\.r27:not\(\.phn\)>\.th>\.thh>\.who\{padding-top:0\}/);
});

test("the sheets: a finger's title press lays its first line on the 44px middle, over the plain line below it; a run's title is no press", () => {
  const css = read("design/inline-rename.css");
  const press = String.raw`\{display:flex;align-items:flex-start;flex:1 1 auto;box-sizing:border-box;min-height:44px;padding-block:9px;padding-block:calc\(\(44px - 1lh\) / 2\)\}`;
  const tuck = String.raw`:not\(:has\(~ \.sub>\.lk\)\)\{margin-bottom:-9px;margin-bottom:calc\(\(1lh - 44px\) / 2\)\}`;
  const aside = String.raw`:not\(:has\(~ \.sub>\.lk\)\):has\(>\.th-title-in\)\+\.sub\{visibility:hidden\}`;
  const run = String.raw`#th-run-title>\.th-title-btn\{padding-top:9px;padding-top:calc\(\(44px - 1lh\) / 2\)\}`;
  const coarse = css.slice(css.indexOf("@media (pointer:coarse){\n  .bd .thh #th-title>"));
  for (const [sheet, at, id] of [[css, String.raw`\.bd \.app\.phn \.thh `, "#th-title"], [coarse, String.raw`\n  \.bd \.thh `, "#th-title"], [read("design/split-pane.css"), String.raw`\n  \.bd \.thh `, "#th-title-split"]]) {
    assert.match(sheet, new RegExp(at + id + String.raw`>\.th-title-btn` + press));
    assert.match(sheet, new RegExp(at + id + tuck));
    assert.match(sheet, new RegExp(at + id + aside));
  }
  assert.match(css, new RegExp(String.raw`\.bd \.app\.phn \.thh ` + run));
  assert.match(coarse, new RegExp(String.raw`\n  \.bd \.thh ` + run));
  // A mouse's run title stays a block (ux-audit-wave-c1.test.mjs).
  assert.match(css, /\.bd \.thh #th-run-title>\.th-title-btn\{display:block;/);
});

test("the sheets: the sync's words are on the buttons' line in a thread's and a run's head, centred in the one-row heads", () => {
  const css = read("shell/sync.css");
  const row1 = at(css, ".th:not(.fresh,.home-th)>.thh>.sy-st{align-self:flex-start;line-height:var(--u-tap,32px)}");
  assert.ok(row1 > at(css, ".thh>.sy-st{align-self:center}"));
});

test("a calm fresh screen's measures: the pill from the title, the trail and the sync's words from the pane's top line, each still held to 1px", async () => {
  const { offs, probe } = await import("./thread-header-back-align.mjs");
  const s = { kind: "fresh" };
  const m = (over = {}, pill = 0, sync = 0) => ({ kind: "fresh", phone: false, calm: true, trail: null, from: "the top line", title: { mid: 354.5, lines: 1 }, under: null, press: null, link: null, out: [{ what: "pill", from: "the title", delta: pill }, { what: "sync", from: "the top line", delta: sync }], missing: [], ...over });
  assert.deepEqual(offs(m(), s, { synced: true }), []);
  assert.deepEqual(offs(m({}, 1.5), s), ["pill +1.5px from the title"]);
  assert.deepEqual(offs(m({}, 0, -4), s), ["sync -4px from the top line"]);
  assert.equal(offs(m({ out: [] }), s, { synced: true }).length, 1);
  // Its trail is held to the pane's top line; what the probe finds missing is off.
  assert.match(probe(), /if \(calm && cr\) put\('trail', mid\(cr\)\);/);
  assert.deepEqual(offs(m({ missing: ["no trail"] }), s), ["no trail"]);
  // A phone's stands on the state line its thread will have, right under the title.
  assert.match(probe(), /phone \? put\('pill', mid\(p\), 'the state line', t\.bottom \+ 20 \/ 2\)/);
  // One row (a screen with something to read): the title is on the trail's line.
  assert.deepEqual(offs(m({ calm: false, out: [{ what: "title", from: "the trail", delta: 326.5 }] }), s), ["title +326.5px from the trail"]);
  // A trail over the title: right over it, never on it.
  assert.deepEqual(offs({ ...m({ calm: false, out: [], over: -3 }), under: 0, kind: "thread" }, { kind: "thread" }), ["the title starts -3px under the trail's row"]);
});

const live = !!process.env.CHROME;

test("live: the head's buttons, the place pill and the sync's words are on the trail's line under a finger, on the title's first with a mouse (a calm fresh screen's two, a phone's pill on the state line)", { skip: !live && "CHROME is not set", timeout: 1_500_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { newThread } = await import("./deliverables-inline-seed.mjs");
  const { HOVERS, MODES, SHORT_TITLE, TAP, TRACKPAD, TRACKPAD_FLAGS, VIEWS, hoverGround, leave, offs, open, probe, reload, renaming, screens, seed, setView, shownIn, syncWords } = await import("./thread-header-back-align.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  const bad = [];
  let measured = 0;
  let calm = 0;
  let synced = 0;
  let renamed = 0;
  // A hovered title's ground hugs its words, whatever the title's press is: never laid over the line below.
  const hovered = async (on, view, list) => {
    await reload(on, view, "dark");
    await open(on, view, list.find((s) => s.name === "thread"));
    const g = await hoverGround(on);
    console.log(`    ${view.name} hovered ${JSON.stringify(g)}`);
    if (!g.drawn || g.coarse !== !!view.coarse || Math.abs(g.over - 3) > 0.5 || Math.abs(g.under - 3) > 0.5) bad.push(`${view.name}: the hovered title's ground ${JSON.stringify(g)}`);
  };
  try {
    const list = screens(await seed(app));
    for (const view of VIEWS) {
      await setView(app, view);
      for (const mode of MODES) {
        await reload(app, view, mode);
        for (const s of shownIn(view, list)) {
          for (const dir of mode === "dark" && s.kind !== "home" ? ["ltr", "rtl"] : ["ltr"]) {
            const where = `${view.name} ${view.width}x${view.height}${view.finger ? " coarse" : ""} ${mode} ${s.name}${dir === "rtl" ? " rtl" : ""}`;
            try {
              await open(app, view, s, { dir });
              const m = await app.run(probe(!!s.split));
              const off = offs(m, s);
              if (dir === "rtl" && m.dir !== "rtl") off.push(`the head reads ${m.dir}`);
              if ((m.phone ?? false) !== view.width <= 600) off.push(`phone frame ${m.phone}`);
              measured += 1;
              if (m.calm) calm += 1;
              console.log(`${off.length ? "OFF" : "ok "} ${where} ${JSON.stringify({ from: m.from, trail: m.trail, title: m.title, over: m.over, under: m.under, press: m.press, link: m.link, out: m.out, head: m.head })}`);
              for (const o of off) bad.push(`${where}: ${o}`);
              // The sync's words up: every head has them (of two panes, the first).
              await syncWords(app, true);
              const w = await app.run(probe());
              const offw = offs(w, s.split ? null : s, { synced: true });
              synced += 1;
              console.log(`${offw.length ? "OFF" : "ok "} ${where} syncing ${JSON.stringify({ from: w.from, title: w.title, under: w.under, out: w.out })}`);
              for (const o of offw) bad.push(`${where} syncing: ${o}`);
              await syncWords(app, false);
              // Renamed in place: the head keeps its height, and the field covers no words.
              if (s.kind === "thread" && dir === "ltr" && mode === "dark") {
                const r = await renaming(app, !!s.split);
                renamed += 1;
                console.log(`    ${where} renaming ${JSON.stringify({ before: r.before, head: r.head, field: r.field, over: r.over })}`);
                // A wrapped title's field is one line: its head gives up the second (as before this check).
                if (!s.wrapped && Math.abs(r.head - r.before) > 0.5) bad.push(`${where} renaming: the head goes from ${r.before}px to ${r.head}px`);
                if (r.over.length) bad.push(`${where} renaming: the field lies over ${JSON.stringify(r.over)}`);
                if (view.finger && r.field < TAP) bad.push(`${where} renaming: the field is ${r.field}px high`);
                await r.done();
              }
            } catch (e) {
              bad.push(`${where}: ${String(e?.message ?? e).slice(0, 240)}`);
            } finally {
              await syncWords(app, false).catch(() => {});
              await leave(app, s).catch(() => {});
            }
          }
        }
        await app.run(`(document.documentElement.dir = "ltr", true)`);
      }
    }
    for (const view of HOVERS) {
      await setView(app, view);
      await hovered(app, view, list);
    }
  } finally {
    await app.close();
  }
  const pad = await openApp({ width: TRACKPAD.width, height: TRACKPAD.height, chrome: TRACKPAD_FLAGS, signal: t.signal });
  try {
    const project = pad.world.projects[0];
    await hovered(pad, TRACKPAD, screens({ project, short: await newThread(pad.hub, project, SHORT_TITLE) }));
  } finally {
    await pad.close();
  }
  assert.ok(measured >= 70 && synced === measured && renamed >= 10, `measured ${measured} heads, ${synced} syncing, ${renamed} renamed`);
  // New discussion and New thread off the phone, each way they are drawn: three views, Dark both directions and Light.
  assert.equal(calm, 18, `${calm} calm screens measured`);
  assert.deepEqual(bad, [], bad.join("\n"));
});
