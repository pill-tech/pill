// A brief unfolded over New discussion's composer, taller than the room there is (itm_01MANV78ABXE4D86GR8QGJPWHF): the
// message and Start stay whole on the screen and under the pointer, the brief's own line (its fold, its Remove) stays
// at its head, and what is under that line scrolls to its last word, by a finger on the facts or on the instruction, or by a
// wheel. It is the one scroller there: a long instruction in it stands whole, never a scroller of its own. Folded it is
// one line, as before, and that line is seen all the way as it folds; where all of it fits, nothing scrolls. In Dark and
// in Light, on the real app and a hub: a phone upright (and with the keys up) and on its side, a short window, a laptop, a
// tablet, a desktop.
// `BRIEF_SHOTS=<folder>` keeps pictures.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { HUB, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const skip = !(existsSync(HUB) && process.env.CHROME) && "needs target/release/pill-hub and CHROME";
const SHOTS = process.env.BRIEF_SHOTS ?? "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const DEALS = ["Northwind Logistics", "Contoso Retail Group", "Fabrikam Manufacturing", "Tailspin Outdoor", "Wide World Importers", "Adventure Works Cycles", "Litware Health", "Proseware Education", "Woodgrove Financial", "Lucerne Publishing", "Alpine Ski House", "Coho Vineyard"];
const INSTRUCTION = "Read these twelve deals where price came up as the objection and tell me what the ones we won had in common. Then draft one short answer our team can give the next time a buyer says it costs too much, and say which of the open deals to try it on first.";
/** One past the cap the instruction has on its own (420px), at every width here. */
const LONG_INSTRUCTION = `${INSTRUCTION}\n\n${DEALS.map((d, i) => `${i + 1}. ${d}: ${["note when price first came up, who raised it and what we answered, then say which part of the pilot changed their mind.", "compare our quote with the bid they took, say what they gave up for the lower price and whether we should have offered less.", "read the last two calls, say what the buyer still needs to hear about cost before renewal and who on our side should say it."][i % 3]}`).join("\n")}\n\nKeep it to one page.`;
/** The fades at the scroller's edges (px): at rest, and scrolled to its end, its words stand clear of them. */
const FADE = { top: 8, foot: 16 };
const brief = (project, { long, wordy = false }) => ({
  project,
  kind: "Objections",
  subject: "It costs too much",
  title: "Objection: It costs too much",
  facts: [
    ["Heard", long ? "12 deals, last 90 days" : "3 deals"],
    ["Outcome", long ? "5 won, 4 lost, 3 open" : "2 won, 1 open"],
    ...(long ? [["Deals", DEALS.map((d, i) => `${d}: ${["won after a pilot", "lost to a cheaper bid", "open, renewal in review"][i % 3]}, $${18 + i * 7},000`).join("\n")]] : []),
    ["Answer used most", long ? "Compare the cost of a month of manual work with a year of the plan, then offer a pilot with one team before the whole company signs." : "Offer a pilot"],
  ],
  instruction: wordy ? LONG_INSTRUCTION : long ? INSTRUCTION : "Draft a short answer to this objection.",
});

/** `fits`: the long brief has room there whole, so nothing in it scrolls (null: near enough either way not to say). */
const DEVICES = [
  { name: "phone", width: 390, height: 844, finger: true, phn: true, fits: false },
  { name: "phone-side", width: 844, height: 390, finger: true, phn: true, fits: false },
  { name: "short", width: 1280, height: 560, finger: false, phn: false, fits: false },
  { name: "laptop", width: 1280, height: 720, finger: false, phn: false, fits: null },
  { name: "tablet", width: 834, height: 1194, finger: true, phn: false, fits: true },
  { name: "desktop", width: 1440, height: 900, finger: false, phn: false, fits: true },
];

const NEW = `!!document.querySelector('.app>.th.fresh>.cmp .comp')`;
const CHIP = `!!document.querySelector('.th.fresh>.cmp>.acs')`;
const REMOVE = '.th.fresh>.cmp>.acs [aria-label^="Remove"]';
/** What stands where, and whether a press on the middle of each control reaches it (`""`) or what is over it. */
const LOOK = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => {
  const q = (s) => document.querySelector('.app>.th.fresh>.cmp ' + s);
  const box = (e) => { if (!e) return null; const b = e.getBoundingClientRect(); return { t: b.top, b: b.bottom, l: b.left, r: b.right, h: b.height }; };
  const hit = (e) => { if (!e) return 'missing'; const b = e.getBoundingClientRect(), at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2); return at && (e === at || e.contains(at)) ? '' : 'under ' + (at ? at.tagName + '.' + at.getAttribute('class') : 'nothing'); };
  const p = q('.brp');
  r({
    h: innerHeight, pane: box(document.querySelector('.app>.th.fresh')), head: box(document.querySelector('.app>.th.fresh>.thh')),
    phn: document.querySelector('.scr.app').classList.contains('phn'), coarse: matchMedia('(pointer: coarse)').matches,
    title: { fill: getComputedStyle(q('.brt')).backgroundColor, radius: parseFloat(getComputedStyle(q('.brt')).borderTopLeftRadius) },
    brc: box(q('.brc')), brh: box(q('.brh')), brp: box(p), acs: box(q('.acs')), comp: box(q('.comp')), words: box(q('.comp .rte, .comp textarea')), start: box(q('.snd-start')),
    top: p.scrollTop, room: p.clientHeight, tall: p.scrollHeight, first: box(p.firstElementChild), last: box([...p.children].at(-1)),
    bre: { room: q('.bre').clientHeight, tall: q('.bre').scrollHeight },
    squashed: [...p.children].filter((e) => e.scrollHeight > e.clientHeight + 1 && getComputedStyle(e).display !== 'inline').map((e) => e.className),
    hits: { start: hit(q('.snd-start')), words: hit(q('.comp .rte, .comp textarea')), fold: hit(q('.brt')), remove: hit(q('.brh>.ib')) },
  });
})))`;

for (const d of DEVICES) {
  test(`${d.name} ${d.width}x${d.height}: an unfolded brief scrolls under its own line, the message and Start whole on the screen`, { skip, timeout: 300_000 }, async (t) => {
    const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, signal: t.signal });
    const size = (width, height) => app.send("Emulation.setDeviceMetricsOverride", { width, height, screenWidth: d.width, screenHeight: d.height, deviceScaleFactor: 0, mobile: d.phn });
    const look = () => app.run(LOOK);
    const press = async (sel) => {
      const [x, y] = await app.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
      if (d.finger) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
    };
    const fold = async (open) => {
      await press(".brc .brt");
      await app.until(`document.querySelector('.brc .brt').getAttribute('aria-expanded') === ${J(String(open))}`, 5_000);
      await wait(250);
    };
    /** Up by `by` px, from the middle of what is seen of `sel` inside the brief: a finger's drag, or a wheel. */
    const scrollOn = async (sel, by) => {
      const at = await app.run(`(() => {
        const e = document.querySelector('.brc ' + ${J(sel)}), b = e.getBoundingClientRect(), p = document.querySelector('.brc .brp').getBoundingClientRect();
        const top = Math.max(b.top, p.top), end = Math.min(b.bottom, p.bottom), x = b.left + b.width / 2, y = end - Math.min(8, (end - top) / 2);
        return { x, y, on: end - top > 4 && e.contains(document.elementFromPoint(x, y)) };
      })()`);
      assert.ok(at.on, `${sel} is under the pointer ${J(at)}`);
      if (d.finger) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y, id: 1 }] });
        for (let i = 1; i <= 10; i++) {
          await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: at.x, y: at.y - (by * i) / 10, id: 1 }] });
          await wait(16);
        }
        // Held still before it is let go: a drag, never a fling.
        await wait(120);
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: by });
      await wait(250);
    };
    const type = async (words) => {
      await app.run(`(() => { const e = document.querySelector('#msg'); e.focus(); e.value = ${J(words)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      await wait(400);
    };
    const reachable = (m, where) => {
      const say = `${where}: ${J(m)}`;
      const inside = (b) => b && b.t >= m.pane.t - 0.5 && b.b <= Math.min(m.pane.b, m.h) + 0.5;
      assert.ok(inside(m.comp), `the composer whole on the screen, ${say}`);
      assert.ok(inside(m.start), `Start whole on the screen, ${say}`);
      assert.ok(m.brh.t >= m.brc.t - 0.5 && m.brh.b <= m.brc.b + 0.5 && inside(m.brh), `the brief's line whole, ${say}`);
      assert.ok(m.brc.t >= m.head.b - 0.5 && m.brc.b <= m.comp.t + 0.5, `the brief between the head and the composer, ${say}`);
      assert.deepEqual(m.hits, { start: "", words: "", fold: "", remove: "" }, `each under the pointer, ${say}`);
    };
    try {
      if (d.finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }] });
      }
      await size(d.width, d.height);
      const project = app.world.projects[0];
      const others = rows(app.hub, "thread").filter((x) => x.state !== "archived").slice(0, 6);
      assert.ok(others.length >= 3, "threads to refer to");
      for (const [mode, theme] of [["ink", "dark"], ["paper", "light"]]) {
        const where = (what) => `${d.name} ${theme}, ${what}`;
        const shot = async (what) => SHOTS && (await wait(300), await app.shot(join(SHOTS, `${d.name}-${d.width}x${d.height}-${theme}-${what}.png`)));
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!document.querySelector('.col, .app') && __pill.the().status.caughtUp`, 30_000);
        await app.run(`document.fonts.ready.then(() => true)`);
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
        await app.until(NEW, 15_000);
        const carry = async (long, wordy = false) => {
          await app.run(`(__pill.briefs.set(null), true)`);
          await app.until(`!document.querySelector('.brc')`, 5_000);
          await app.run(`(__pill.briefs.set(${J(brief(project, { long, wordy }))}), true)`);
          await app.until(`!!document.querySelector('.th.fresh>.cmp>.brc .brt') && !!document.querySelector('.th.fresh>.cmp .snd-start')`, 5_000);
          await wait(250);
        };

        // ---- folded: one line
        await carry(true);
        const folded = await look();
        await shot("folded");
        assert.equal(folded.phn, d.phn, where("the phone's frame"));
        assert.equal(folded.coarse, d.finger, where("the pointer"));
        reachable(folded, where("folded"));
        // Its line, 36 or 44 high, in 4 over and 5 under: the composer's own top, its hairline the last of those.
        assert.ok(folded.brc.h <= 53.5 && folded.brc.h >= 44.5, where(`one line ${J(folded.brc)}`));

        // ---- unfolded
        await fold(true);
        const open = await look();
        await shot("unfolded");
        reachable(open, where("unfolded"));
        assert.ok(open.title.radius >= open.brh.h / 2, where(`the title a pill ${J(open.title)}`));
        // A finger that has left the title leaves no fill on it; a mouse on it shows one (unfolding moved it from under it).
        if (!d.finger) {
          const [x, y] = await app.run(`(() => { const b = document.querySelector('.brc .brt').getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
          await wait(250);
        }
        const title = (await look()).title;
        assert.equal(title.fill === "rgba(0, 0, 0, 0)", d.finger, where(`the title's fill ${J(title)}`));
        assert.deepEqual(open.squashed, [], where(`every part at its full height ${J(open)}`));
        assert.ok(open.first.t >= open.brp.t + FADE.top - 0.5, where(`its first words clear of the fade ${J(open)}`));
        if (d.fits !== null) assert.equal(open.tall > open.room + 1, !d.fits, where(`${d.fits ? "all of it fits, nothing scrolls" : "more than fits"} ${J(open)}`));
        if (d.fits) assert.ok(open.last.b <= open.brp.b - FADE.foot + 0.5, where(`its last words clear of the fade ${J(open)}`));
        if (d.fits === false) {
          assert.ok(open.room >= 60, where(`room to read in ${J(open)}`));
          await scrollOn(".brf", 60);
          const once = await look();
          assert.ok(once.top > 10, where(`a scroll on the facts moves them ${J(once)}`));
          assert.ok(Math.abs(once.brh.t - open.brh.t) <= 0.5, where("the brief's line stays"));
          // On down over the facts till the instruction is there, then over the instruction to the last word.
          for (let i = 0; i < 40 && !(await app.run(`(() => { const e = document.querySelector('.brc .bre').getBoundingClientRect(), p = document.querySelector('.brc .brp').getBoundingClientRect(); return p.bottom - e.top > 24; })()`)); i++) await scrollOn(".brf", 60);
          const met = await look();
          await scrollOn(".bre", 40);
          const on = await look();
          assert.ok(on.top > met.top + 10, where(`a scroll on the instruction moves it ${J({ met: met.top, on: on.top })}`));
          for (let i = 0; i < 20 && (await look()).top < on.tall - on.room - 1; i++) await scrollOn(".bre", 60);
          const end = await look();
          await shot("scrolled");
          assert.ok(end.last.b <= end.brp.b - FADE.foot + 0.5 && end.last.b > end.brp.t, where(`its last word reached, clear of the fade ${J(end)}`));
          reachable(end, where("scrolled to its end"));
          await app.run(`(document.querySelector('.brc .brp').scrollTop = ${(end.tall - end.room) / 2}, true)`);
          await shot("halfway");
        }

        // ---- folded again, the same line; a brief that fits scrolls nowhere
        await fold(false);
        if (d.finger) assert.equal((await look()).title.fill, "rgba(0, 0, 0, 0)", where("no fill left on the title by a finger"));
        assert.ok(Math.abs((await look()).brc.h - folded.brc.h) <= 0.5, where("folded again, the same line"));
        await carry(false);
        await fold(true);
        const small = await look();
        await shot("short-brief");
        reachable(small, where("a short brief unfolded"));
        if (d.height >= 560) assert.ok(small.tall <= small.room + 1, where(`a short brief whole, nothing to scroll ${J(small)}`));

        // ---- a long instruction: whole in the brief, which alone scrolls, to its last word
        await carry(true, true);
        await fold(true);
        const wordy = await look();
        await shot("long-instruction");
        reachable(wordy, where("a long instruction"));
        assert.ok(wordy.bre.room > 420, where(`longer than its cap on its own ${J(wordy.bre)}`));
        assert.ok(wordy.bre.tall <= wordy.bre.room + 1, where(`the instruction is no scroller of its own ${J(wordy.bre)}`));
        assert.ok(wordy.tall > wordy.room + 1, where(`the brief scrolls ${J(wordy)}`));
        await app.run(`(() => { const p = document.querySelector('.brc .brp'); p.scrollTop += document.querySelector('.brc .bre').getBoundingClientRect().top - p.getBoundingClientRect().top - 12; return true; })()`);
        await wait(150);
        const into = await look();
        await shot("long-instruction-read");
        await scrollOn(".bre", 60);
        const read = await look();
        assert.ok(read.top > into.top + 10, where(`a scroll on it moves the brief ${J({ into: into.top, read: read.top })}`));
        await app.run(`(document.querySelector('.brc .brp').scrollTop = 1e6, true)`);
        await wait(150);
        const foot = await look();
        assert.ok(foot.last.b <= foot.brp.b - FADE.foot + 0.5, where(`its last word reached ${J(foot)}`));
        reachable(foot, where("a long instruction, at its end"));

        // ---- the long one with chips and a long draft, then a phone's keys
        await carry(true);
        await fold(true);
        for (const x of others) await app.run(`__pill.drafts.ref(${J(`new:${project}`)}, { kind: 'thread', id: ${J(x.id)}, title: ${J(`${x.title || "A thread"} and what it came to`)} })`);
        await app.until(CHIP, 10_000);
        await type(Array(12).fill("A line of the draft").join("\n"));
        const busy = await look();
        await shot("draft-and-chips");
        reachable(busy, where("with a long draft and chips"));
        assert.ok(busy.words.h > open.words.h, where(`the draft made the box taller ${J({ open: open.words.h, busy: busy.words.h })}`));
        assert.ok(busy.acs.h >= 32, where(`the chips keep a row ${J(busy)}`));
        if (d.name === "phone") {
          await size(390, 508);
          await wait(500);
          const keys = await look();
          await shot("keys-up");
          reachable(keys, where("the keys up"));
          await size(d.width, d.height);
          await wait(300);
        }
        // The draft is the device's: put away before the next look at it.
        await type("");
        for (let i = 0; i < 20 && (await app.run(CHIP)); i++) {
          await app.run(`(document.querySelector(${J(REMOVE)})?.click(), true)`);
          await wait(80);
        }
        assert.equal(await app.run(CHIP), false, "the chips are gone");
      }
    } finally {
      await app.close();
    }
  });
}

// As it folds, the brief's line glides down from where it stood, over the folded card, to its place in it (kit/motion.ts
// `playFold`): held at its first frame, it is all there to see and to press, not cut off by the card it is above.
const MOTION = `(() => {
  globalThis.__PILL_MOTION__ = true;
  const animate = Element.prototype.animate;
  globalThis.__held = [];
  Element.prototype.animate = function (...a) {
    const m = animate.apply(this, a);
    if (globalThis.__hold) { m.pause(); m.currentTime = 1; globalThis.__held.push(m); }
    return m;
  };
})()`;
for (const d of DEVICES.filter((x) => x.name === "phone" || x.name === "desktop")) {
  test(`${d.name} ${d.width}x${d.height}: the brief's line is seen all the way as it folds`, { skip, timeout: 180_000 }, async (t) => {
    const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, signal: t.signal });
    try {
      const m = (name, value) => ({ name, value });
      if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [m("prefers-reduced-motion", "no-preference"), ...(d.finger ? [m("hover", "none"), m("any-hover", "none"), m("pointer", "coarse"), m("any-pointer", "coarse")] : [])] });
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: MOTION });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink` });
      await app.until(`globalThis.__PILL_MOTION__ === true && typeof __pill !== 'undefined' && !!document.querySelector('.col, .app') && __pill.the().status.caughtUp`, 30_000);
      const project = app.world.projects[0];
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
      await app.until(NEW, 15_000);
      await app.run(`(__pill.briefs.set(${J(brief(project, { long: true }))}), true)`);
      await app.until(`!!document.querySelector('.th.fresh>.cmp>.brc .brt')`, 5_000);
      await wait(600);
      const press = async () => {
        const [x, y] = await app.run(`(() => { const b = document.querySelector('.brc .brt').getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
        if (d.finger) {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
      };
      await press();
      await app.until(`document.querySelector('.brc .brt').getAttribute('aria-expanded') === 'true'`, 5_000);
      await wait(600);
      await app.run(`(globalThis.__hold = true)`);
      await press();
      await app.until(`document.querySelector('.brc .brt').getAttribute('aria-expanded') === 'false' && globalThis.__held.length > 0`, 5_000);
      await wait(100);
      const held = await app.run(`(() => {
        const card = document.querySelector('.th.fresh>.cmp>.brc').getBoundingClientRect();
        return { card: [card.top, card.bottom], line: ['.brk', '.brt', '.brn', '.brh>.ib'].map((s) => {
          const e = document.querySelector('.brc ' + s), b = e.getBoundingClientRect(), at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
          return { s, top: b.top, bottom: b.bottom, seen: !!at && (e === at || e.contains(at)) };
        }) };
      })()`);
      if (SHOTS) await app.shot(join(SHOTS, `${d.name}-${d.width}x${d.height}-dark-folding.png`));
      for (const p of held.line) {
        assert.ok(p.bottom <= held.card[0], `${p.s} starts from where it stood, above the folded card ${J(held)}`);
        assert.ok(p.seen, `${p.s} is not cut off as it folds ${J(held)}`);
      }
      await app.run(`(globalThis.__hold = false, globalThis.__held.forEach((a) => a.play()), true)`);
      await app.until(`(() => { const c = document.querySelector('.brc').getBoundingClientRect(), b = document.querySelector('.brc .brt').getBoundingClientRect(); return b.top >= c.top && b.bottom <= c.bottom; })()`, 5_000);
    } finally {
      await app.close();
    }
  });
}
