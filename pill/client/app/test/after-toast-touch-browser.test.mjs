// A finger's gestures once a toast has shown, in a real browser. The toasts' host (kit/Toast.tsx) is a popover as large as
// the window, opened over everything with the first toast and left open: with it there, Chromium lets the first moves of a
// finger go past a listener on what stands under it, so a gesture that begins only on a move it can refuse never began.
//
//   A full-screen file is pulled away (kit/pullAway.ts), on an iPad and a phone: with no toast yet; one come and gone while
//   it is open; one come and gone before it is opened; one still up; and opened again with no new one. Its listener is on
//   the document while the file is open, and gone with it.
//
//   On a phone, as each stands: a sheet of the kit's and the Notes of a deliverable are pulled down by their top
//   (kit/sheetDrag.ts), the scrim over a menu is held still under a finger (the same), and an archive's file is swiped
//   back to its list (deliverables/archive/ArchiveView.tsx). Every move may be refused, and closed, the document has none
//   but the file's own.
//
//   On an iPad, a card of a View's kanban, held, is dragged to another column (sidebar-pages/ui.ts), its frame in the app's
//   process: the app's document listens for it (sidebar-pages/sandbox.ts), for no View without one, and not once it is left.
//
//   CHROME=… node --test test/after-toast-touch-browser.test.mjs      (needs target/release/pill-hub)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const skip = !(existsSync(HUB) && process.env.CHROME) && "no release pill-hub or CHROME";
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const HOST_OPEN = `!!document.querySelector('.u-toasts:popover-open')`;
const TOAST = `!!document.querySelector('.u-toast-item')`;
const POSTER = `[...document.querySelectorAll('.app.r27 > .th [data-deliverable]')].find((c) => c.querySelector('img'))`;

/** An app a finger drives, moving as it does for a person. */
async function touched(t, width, height, more = {}) {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width, height, hover: false, quiet: true, signal: t.signal, ...more });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]].map(([name, value]) => ({ name, value })) });
    // A suite's page keeps still unless it asks: with less motion there is no pull at all (`pulls`).
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `globalThis.__PILL_MOTION__ = true; addEventListener('touchmove', (e) => (globalThis.__moves = (globalThis.__moves ?? '') + (e.cancelable ? 1 : 0)), { capture: true, passive: true });` });
  } catch (e) {
    await app.close();
    throw e;
  }
  const reload = async () => {
    await app.send("Page.reload");
    await sleep(500);
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 30_000);
  };
  /** The document's listeners that may refuse a scroll, as the browser has them. */
  const refusing = async () => {
    const { result } = await app.send("Runtime.evaluate", { expression: "document" });
    return (await app.send("DOMDebugger.getEventListeners", { objectId: result.objectId })).listeners.filter((l) => l.type === "touchmove" && !l.passive).length;
  };
  const toast = async (stays) => {
    await app.run(`(__pill.toast({ id: "after-toast", text: "Saved", duration: ${stays ? 600_000 : 700} }), true)`);
    await app.until(`${TOAST} && ${HOST_OPEN}`, 5000);
    if (!stays) await app.until(`!(${TOAST})`, 10_000);
    await sleep(400);
    assert.equal(await app.run(HOST_OPEN), true, "the toasts' host is open, a toast in it or not");
  };
  const untoast = async () => {
    await app.run(`(document.querySelector('.u-toast-item[data-toast="after-toast"] .u-toast-x')?.click(), true)`);
    await app.until(`!(${TOAST})`, 10_000);
  };
  /** A finger from one point to another, moving once `hold` is over; what each of its moves may do, 1 where it may be refused. */
  const drag = async ([x, y], [dx, dy], hold = async () => {}) => {
    await app.run(`(globalThis.__moves = '', true)`);
    const touch = (type, at) => app.send("Input.dispatchTouchEvent", { type, touchPoints: at ? [{ x: Math.round(at[0]), y: Math.round(at[1]), id: 1 }] : [] });
    await touch("touchStart", [x, y]);
    await hold();
    for (let i = 1; i <= 14; i++) await sleep(16), await touch("touchMove", [x + (dx * i) / 14, y + (dy * i) / 14]);
    await sleep(90);
    await touch("touchEnd");
    return () => app.run(`globalThis.__moves`);
  };
  return { app, reload, refusing, toast, untoast, drag };
}

for (const [device, width, height, placed] of [["an iPad upright", 834, 1194, "fullpage"], ["a phone", 390, 844, "mobile"]])
  test(`${device}: a full-screen file is pulled away whatever a toast has done`, { skip, timeout: 300_000 }, async (t) => {
    const { app, reload, refusing, toast, untoast, drag } = await touched(t, width, height);
    try {
      const seeded = JSON.parse(execFileSync(process.execPath, [join(here, "../demo/polish-review.mjs"), "--dir", dirname(app.hub)]).toString().trim().split("\n").at(-1));
      await reload();
      await app.run(`__pill.go({ project: ${J(seeded.project)}, screen: { kind: "thread", id: ${J(seeded.poster)} } })`);
      await app.until(`${POSTER}?.querySelector('img')?.naturalWidth > 0`, 30_000);
      await app.until(`/holds up from across a street/.test(document.querySelector('.th .msgs')?.innerText ?? '') && !document.querySelector('.th .live :is(.tk, .arun)')`, 120_000);
      await sleep(900);

      const FILE = `!!document.querySelector('.dlv[data-placement=${placed}] .dla-stage:not([data-wait]) .dla-img')`;
      const open = async () => {
        await app.run(`${POSTER}.querySelector('img').click()`);
        await app.until(FILE, 20_000);
        await sleep(700);
      };
      const pullAway = async (state) => {
        assert.equal(await refusing(), 1, `${state}: the file's own listener, on the document`);
        const moved = await drag([width / 2, 320], [0, 308]);
        const gone = await app.until(`!!document.querySelector('.app.r27 > .th') && !document.querySelector('.dlv[data-placement=${placed}]')`, 5000).then(() => true, () => false);
        const moves = await moved();
        assert.ok(gone, `${state}: pulled away (its moves, 1 where they may be refused: ${moves})`);
        assert.match(moves, /^1+$/, `${state}: every move may be refused`);
        await sleep(900);
        assert.equal(await app.run(`document.querySelectorAll('.pull-under, .pull-cover, .pull-room, [data-pull]').length`), 0, `${state}: nothing of it left`);
        assert.equal(await refusing(), 0, `${state}: closed, the document has none`);
      };

      assert.equal(await app.run(HOST_OPEN), false, "no toast has shown");
      assert.equal(await refusing(), 0, "no file open: nothing on the document");
      await open();
      await pullAway("no toast yet");

      await open();
      await toast(false);
      await pullAway("a toast came and went over it");

      await toast(false);
      await open();
      await pullAway("a toast came and went before it");

      await open();
      await toast(true);
      await pullAway("a toast is still up");
      await untoast();

      await open();
      await pullAway("opened again, no new toast");
    } finally {
      await app.close();
    }
  });

const D = "section.dlv:not([data-placement=inline])";
/** Each: `under`, the document's listeners before it is open (a full-screen file's own pull, 1; else none); `seed` puts there what it needs and shows it; `open`; `from` and `by`, its finger; `shown`; `ends`, whether the finger puts it away; `close`. */
const THINGS = {
  "a sheet of the kit's": {
    shown: `!!document.querySelector('.u-sheet.u-sheet-in')`,
    seed: async (app, reload) => {
      await reload();
      await app.run(`(__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "none" } }), true)`);
      await app.until(`!!document.querySelector('.u-dock-b[data-tab=more]')`, 15_000);
    },
    open: `document.querySelector('.u-dock-b[data-tab=more]').click()`,
    from: `(() => { const r = document.querySelector('.u-sheet.u-sheet-in').getBoundingClientRect(); return [195, r.top + 8]; })()`,
    by: [4, 300],
    ends: true,
  },
  "a deliverable's Notes": {
    under: 1,
    shown: `!!document.querySelector('${D} .dlv-notes')`,
    seed: async (app, reload) => {
      const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
      const w = await seedShowcase(app.hub, { log: () => {} });
      await reload();
      await app.run(`(__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.files.xlsx.deliverable)} } }), true)`);
      await app.until(`!!document.querySelector('${D} .dlv-grid td')`, 45_000);
      await sleep(800);
      await app.run(`(document.querySelector('${D} .dlv-notes .dlv-notes-hide')?.click(), true)`);
      await app.until(`!document.querySelector('${D} .dlv-notes')`, 8000);
    },
    open: `document.querySelector('${D} .dlv-notes-btn').click()`,
    from: `(() => { const r = document.querySelector('${D} .dlv-notes').getBoundingClientRect(); return [195, r.top + 8]; })()`,
    by: [4, 300],
    ends: true,
  },
  "the scrim over a menu": {
    shown: `!!document.querySelector('.u-menu')`,
    seed: async (app, reload) => {
      const { cmd } = await import("./deliverables-seed.mjs");
      const project = app.world.projects[0];
      cmd(app.hub, "wiki.write", { project, slug: "runbooks/d0", title: "Doc 0", summary: "s", body: "# Doc 0\n\nWords.", expected_version: 0, change_summary: "New" });
      await reload();
      await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "wiki", slug: "runbooks/d0" } }), true)`);
      await app.until(`!!document.querySelector('.wk .wk-bar .wk-more')`, 20_000);
    },
    open: `document.querySelector('.wk .wk-bar .wk-more').click()`,
    from: `[195, 130]`,
    by: [0, 300],
    // Where its sheet stands: a finger on the scrim neither shuts it nor scrolls it away.
    still: `(() => { const m = document.querySelector('.u-menu'); return m && [Math.round(m.parentElement.scrollTop), Math.round(m.getBoundingClientRect().top)].join(); })()`,
    ends: false,
    close: async (app) => {
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    },
  },
  "a file in an archive": {
    under: 1,
    env: { PILL_HUB_FEATURES: "deliverable_archive_browser" },
    shown: `!!document.querySelector('${D} .dlva[data-covered] .dlva-card')`,
    seed: async (app, reload) => {
      const { seedArchives } = await import("./deliverables-archive-seed.mjs");
      const w = await seedArchives(app.hub);
      await reload();
      await app.run(`(__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.files.kit.id)} } }), true)`);
      await app.until(`!!document.querySelector('${D} .dlva[data-layout=one] .dlva-row')`, 30_000);
    },
    open: `[...document.querySelectorAll('${D} .dlva-row')].find((r) => r.querySelector('.dlva-name').textContent === 'firmware.bin').click()`,
    from: `[6, 640]`,
    by: [200, 6],
    ends: true,
  },
};

for (const [what, o] of Object.entries(THINGS))
  test(`a phone: ${what} keeps its finger whatever a toast has done`, { skip, timeout: 300_000 }, async (t) => {
    const env = process.env.PILL_DEMO_HUB_ENV;
    if (o.env) process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(env || "{}"), ...o.env });
    const { app, reload, refusing, toast, untoast, drag } = await touched(t, 390, 844).finally(() => (env === undefined ? delete process.env.PILL_DEMO_HUB_ENV : (process.env.PILL_DEMO_HUB_ENV = env)));
    const under = o.under ?? 0;
    try {
      await o.seed(app, reload);
      await sleep(800);
      const open = async () => {
        await app.run(`(${o.open}, true)`);
        await app.until(o.shown, 10_000);
        await sleep(1200);
      };
      const take = async (state) => {
        assert.equal(await refusing(), under + 1, `${state}: its own listener, on the document`);
        const was = o.still && (await app.run(o.still));
        const moved = await drag(await app.run(o.from), o.by);
        if (o.ends) await app.until(`!(${o.shown})`, 5000);
        else await sleep(700);
        const moves = await moved();
        assert.match(moves, /^1+$/, `${state}: every move may be refused`);
        if (!o.ends) {
          assert.equal(await app.run(o.still), was, `${state}: it stands where it stood`);
          await o.close(app);
          await app.until(`!(${o.shown})`, 5000);
        }
        await sleep(700);
        assert.equal(await refusing(), under, `${state}: closed, the document has none of its own`);
      };

      assert.equal(await app.run(HOST_OPEN), false, "no toast has shown");
      assert.equal(await refusing(), under, "not open: nothing of its own on the document");
      await open();
      await take("no toast yet");

      await open();
      await toast(false);
      await take("a toast came and went over it");

      await toast(false);
      await open();
      await take("a toast came and went before it");

      await open();
      await toast(true);
      await take("a toast is still up");
      await untoast();

      await open();
      await take("opened again, no new toast");

      await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
      await sleep(900);
      assert.equal(await refusing(), 0, "its screen left: nothing on the document");
    } finally {
      await app.close();
    }
  });

/** A View with a kanban of five columns, that says what became of a finger on it (`data-saw`): `held` once the board's own
 *  hold (350 ms) is surely over, by the frame's clock, however busy the machine. */
const BOARD = `<main class="u-page"><p>Board</p><div class="u-kanban" id="b">${["a", "b", "c", "d", "e"].map((c) => `<section class="u-kcol" data-col="${c}" data-label="${c}"><header>${c}</header>${[0, 1, 2, 3, 4, 5].map((i) => `<article class="u-kcard" data-id="${c}${i}">Card ${c}${i}<br>words</article>`).join("")}</section>`).join("")}</div></main><script>
let saw = { moves: "", to: [], held: false };
const say = () => { document.body.dataset.saw = JSON.stringify(saw); };
addEventListener("probe-clear", () => { saw = { moves: "", to: [], held: false }; say(); });
addEventListener("pointerdown", () => setTimeout(() => { saw.held = true; say(); }, 400), true);
addEventListener("touchmove", (e) => { saw.moves += e.cancelable ? 1 : 0; say(); }, { capture: true, passive: true });
pill.ui.kanban(document.getElementById("b"), { onMove: (id, to) => { saw.to.push(id + ">" + to); say(); } });
say();
pill.ready();</script>`;

test("an iPad upright: a View's card, held, is dragged to another column whatever a toast has done", { skip, timeout: 300_000 }, async (t) => {
  const { cmd } = await import("./deliverables-seed.mjs");
  const { openLinks } = await import("./view-links-seed.mjs");
  const { app, reload, refusing, toast, untoast, drag } = await touched(t, 834, 1194, { apart: false });
  try {
    const project = app.world.projects[0];
    for (const [slug, html] of [["cards", BOARD], ["words", `<main class="u-page"><p>Words</p></main><script>pill.ready();</script>`]]) cmd(app.hub, "sidebar_page.upsert", { project, slug, title: slug, icon: "kanban", layout: "full", html });
    await reload();
    const leave = async () => {
      await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
      await app.until(`!document.querySelector('.vw-canvas > iframe')`, 10_000);
      await sleep(400);
    };
    const open = async () => {
      await openLinks(app, project, "cards", "Board");
      await sleep(900);
    };
    const saw = async () => JSON.parse(await app.inFrame(`document.body.dataset.saw`));
    const held = async () => {
      for (const end = Date.now() + 10_000; !(await saw()).held; await sleep(20)) assert.ok(Date.now() < end, "the card is held");
    };
    const take = async (state) => {
      assert.equal(await refusing(), 1, `${state}: the app's document listens for the View`);
      await app.inFrame(`(dispatchEvent(new Event("probe-clear")), true)`);
      const f = await app.run(`(() => { const r = document.querySelector('.vw-canvas > iframe').getBoundingClientRect(); return [r.x, r.y]; })()`);
      const [x, y, dx] = await app.inFrame(`(() => { const [a, b] = ["a1", "b1"].map((id) => document.querySelector('[data-id=' + id + ']').getBoundingClientRect()); return [a.x + a.width / 2, a.y + a.height / 2, b.x + 40 - (a.x + a.width / 2)]; })()`);
      await drag([f[0] + x, f[1] + y], [dx, 4], held);
      await sleep(300);
      const { moves, to } = await saw();
      assert.match(moves, /^1+$/, `${state}: every move may be refused`);
      assert.deepEqual(to, ["a1>b"], `${state}: the card is moved, once`);
      await leave();
      assert.equal(await refusing(), 0, `${state}: left, the document has none`);
    };

    assert.equal(await app.run(HOST_OPEN), false, "no toast has shown");
    await openLinks(app, project, "words", "Words");
    assert.equal(await refusing(), 0, "a View that refuses no move: nothing on the document");
    await leave();
    await open();
    await take("no toast yet");

    await open();
    await toast(false);
    await take("a toast came and went over it");

    await toast(false);
    await open();
    await take("a toast came and went before it");

    await open();
    await toast(true);
    await take("a toast is still up");
    await untoast();

    await open();
    await take("opened again, no new toast");
  } finally {
    await app.close();
  }
});
