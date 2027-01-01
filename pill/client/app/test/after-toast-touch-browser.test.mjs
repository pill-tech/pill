// A finger's gestures once a toast has shown, in a real browser. The toasts' host (kit/Toast.tsx) is a popover opened over
// everything with the first toast and left open. As large as the window, or with a backdrop that is, it had Chromium let the
// first moves of a finger go past a listener on what stands under it, and pass over a `touch-action` there: a gesture that
// begins only on a move it can refuse never began. So it covers nothing (design/unified.css).
//
//   On a phone, a discussion's row, which has its swipe by `touch-action` alone (kit/swipeRow.ts), is swiped open.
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
//   So is what an agent's own page drags by `touchmove`: an HTML page in an ask (viz/HtmlView.tsx), a mini-app's card in the
//   chat (chat/InAppCard.tsx).
//
//   On a phone, a real terminal (terminal/touch.ts): dragged, its scrollback follows; held, a word is selected and dragged
//   on. Its listener is its own, none on the document, and every move may be refused.
//
//   CHROME=… node --test test/after-toast-touch-browser.test.mjs      (needs target/release/pill-hub; the terminal's also
//   the node and the stand-in node, as integrations-live-node.mjs builds them)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { cmd, liveNode, missing, withHubEnv } from "./integrations-live-node.mjs";
import { activeKey, sees, typeLine } from "./terminal-page.mjs";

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
    const covers = `(() => { const h = document.querySelector('.u-toasts'), r = h.getBoundingClientRect(); return [r.width, r.height, getComputedStyle(h, '::backdrop').display]; })()`;
    assert.deepEqual(await app.run(covers), [0, 0, "none"], "and covers none of the page, nor does its backdrop");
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

test("a phone: a discussion's row is swiped open whatever a toast has done", { skip, timeout: 300_000 }, async (t) => {
  const { app, refusing, toast, untoast } = await touched(t, 390, 844);
  const ROW = `document.querySelector('.col section[aria-label=Discussions] li.trw')`;
  try {
    await app.run(`(__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "none" } }), true)`);
    await app.until(`!!${ROW}`, 20_000);
    await sleep(900);
    /** Down and off at once, no move waiting for the page's answer to the last: the browser decides whose finger it is by `touch-action` alone. */
    const flick = async ([x, y], dx) => {
      const touch = (type, at) => app.send("Input.dispatchTouchEvent", { type, touchPoints: at === undefined ? [] : [{ x: Math.round(at), y: Math.round(y), id: 1 }] });
      await Promise.all([touch("touchStart", x), touch("touchMove", x + dx / 10)]);
      for (let i = 2; i <= 10; i++) await touch("touchMove", x + (dx * i) / 10), await sleep(16);
      await touch("touchEnd");
    };
    const swipe = async (state) => {
      assert.equal(await refusing(), 0, `${state}: the row asks nothing of the document`);
      const [x, y] = await app.run(`(() => { ${ROW}.scrollIntoView({ block: "center" }); const r = ${ROW}.getBoundingClientRect(); return [r.left + r.width * 0.7, r.top + r.height / 2]; })()`);
      await sleep(300);
      await flick([x, y], -150);
      await app.until(`${ROW}.dataset.sw === 'open'`, 3000).catch(() => assert.fail(`${state}: the row did not open`));
      await app.run(`(document.body.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })), true)`);
      await app.until(`${ROW}.dataset.sw === undefined`, 3000);
    };
    await swipe("no toast yet");
    await toast(false);
    for (let i = 1; i <= 3; i++) await swipe(`a toast came and went, swipe ${i}`);
    await toast(true);
    await swipe("a toast is still up");
    await untoast();
    await swipe("that one is gone too");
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

/** An agent's page with a box that takes a finger for itself, by `touchmove`, and says what came of it (`data-saw`). */
const TAKES = `<!doctype html><html lang="en"><body style="margin:0"><div id="box" style="height:180px;background:#888">Drag me</div><p>Words under it.</p><script>
let saw, y = 0;
const say = () => { document.body.dataset.saw = JSON.stringify(saw); }, box = document.getElementById("box");
const clear = () => { saw = { moves: "", by: 0, cancelled: false }; say(); };
addEventListener("probe-clear", clear);
box.addEventListener("touchstart", (e) => { y = e.touches[0].clientY; }, { passive: true });
box.addEventListener("touchmove", (e) => { if (e.cancelable) e.preventDefault(); saw.moves += e.cancelable ? 1 : 0; saw.by = Math.round(e.touches[0].clientY - y); say(); }, { passive: false });
box.addEventListener("touchcancel", () => { saw.cancelled = true; say(); });
clear();
</script></body></html>`;
const TAKES_NONE = `<!doctype html><html lang="en"><body><p>Words, and no more.</p></body></html>`;
const CARD = "crd_01MB7PG5DQ23HC182H1FKYVSQE";
/** Each: `frame`, where its page is drawn; `seed`, what it needs; gives how `html`'s page is opened. */
const PAGES = {
  "an HTML page in an ask": {
    frame: "section.pgr .pgr-c.is-html iframe.vfr",
    seed: async (app, reload) => {
      const { cmd, rows } = await import("./deliverables-seed.mjs");
      const project = app.world.projects[0];
      const thread = J(cmd(app.hub, "thread.create", { project, title: "Pages to look at" })).match(/"(thr_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
      const asks = new Map([TAKES, TAKES_NONE].map((content, i) => {
        const title = `Look at page ${i}`;
        const page = J(cmd(app.hub, "page.create", { project, title, kind: "html", content })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
        cmd(app.hub, "ask.raise", { thread, title, context: "A page.", blocks: [{ kind: "page", page }], parts: [{ kind: "sign_off", what: "The page", proofs: [{ what: "The page", version: "v1" }] }] });
        const ask = rows(app.hub, "ask").find((a) => a.title === title && a.state === "open");
        assert.ok(ask, `${title}: raised`);
        return [content, ask.id];
      }));
      await reload();
      return (html) => app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(asks.get(html))} } }), true)`);
    },
  },
  "a mini-app's card in the chat": {
    frame: `.iac [data-card="${CARD}"] .iac-frame iframe`,
    seed: async (app) => {
      const { view } = await import("./cards-fixture.mjs");
      return async (html) => {
        const card = { ...view(1, "interactive_html", null, "Drag it"), id: CARD };
        const feed = { rev: 9, thread: "thr_stand_in", typing: false, reactions: {}, messages: [{ message_id: "m0", side: "in", text: "", at: Date.now() - 60_000, card: { id: CARD, title: card.title, view: card } }] };
        await app.run(`(__pill.inApp.cards(${J({ cards: [{ card, content: { kind: "interactive_html", title: card.title, caption: "", subcaption: "", summary: "", page: html } }] })}), __pill.inApp.standIn(${J({ feed })}), true)`);
        await app.run(`(__pill.go({ project: null, screen: { kind: "in-app" } }), true)`);
      };
    },
  },
};

for (const [what, o] of Object.entries(PAGES))
  test(`an iPad upright: ${what} keeps the finger it takes whatever a toast has done`, { skip, timeout: 300_000 }, async (t) => {
    const { inFrame } = await import("./view-links-seed.mjs");
    const { app, reload, refusing, toast, untoast, drag } = await touched(t, 834, 1194, { apart: false });
    const FRAME = `document.querySelector(${J(o.frame)})`;
    try {
      const show = await o.seed(app, reload);
      const open = async (html = TAKES) => {
        await show(html);
        await app.until(`!!${FRAME}`, 30_000);
        await app.run(`(${FRAME}.scrollIntoView({ block: "center" }), true)`);
        await sleep(1500);
      };
      const leave = async () => {
        await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
        await app.until(`!${FRAME}`, 10_000);
        await sleep(400);
      };
      const at = () => app.run(`(() => { const r = ${FRAME}.getBoundingClientRect(); return [r.x, r.y]; })()`);
      const saw = async () => JSON.parse((await inFrame(app, `document.body.dataset.saw ?? "null"`)) ?? "null");
      const take = async (state) => {
        assert.equal(await refusing(), 1, `${state}: the app's document listens for the page`);
        for (const end = Date.now() + 10_000; !(await saw()); await sleep(50)) assert.ok(Date.now() < end, "the page is there");
        await inFrame(app, `(dispatchEvent(new Event("probe-clear")), true)`);
        const was = await at();
        await drag([was[0] + 120, was[1] + 40], [0, 112]);
        await sleep(300);
        const { moves, by, cancelled } = await saw();
        assert.match(moves, /^1+$/, `${state}: every move may be refused`);
        assert.ok(by >= 100 && !cancelled, `${state}: the page has the finger to its end: ${J({ by, cancelled })}`);
        assert.deepEqual(await at(), was, `${state}: and nothing scrolls under it`);
        await leave();
        assert.equal(await refusing(), 0, `${state}: left, the document has none`);
      };

      assert.equal(await app.run(HOST_OPEN), false, "no toast has shown");
      await open(TAKES_NONE);
      assert.equal(await refusing(), 0, "a page that refuses no move: nothing on the document");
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

test("a phone: the terminal scrolls and selects by a finger whatever a toast has done", { skip: missing() || false, timeout: 300_000 }, async (t) => {
  const { app, reload, refusing, toast, untoast, drag } = await withHubEnv({ PILL_HUB_FEATURES: "terminal" }, () => touched(t, 390, 844, { listen: true, webgl: true }));
  let node;
  try {
    node = await liveNode(app);
    assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true })?.ok, false);
    await reload();
    await app.run(`(addEventListener("touchcancel", () => (globalThis.__cancels = (globalThis.__cancels ?? 0) + 1), { capture: true, passive: true }), true)`);

    let key = "";
    const term = (ask) => app.run(`__pillTerminals[${J(key)}].${ask}`);
    const open = async () => {
      const [id, session] = key ? key.split("/") : [node.id];
      await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "terminal", node: id, ...(session ? { session } : {}) })} }), true)`);
      await app.until(`!!document.querySelector('.tm-view[data-active] .xterm-screen')`, 30_000);
      for (const end = Date.now() + 20_000; !/\/.+/.test((key = (await activeKey(app)) ?? "")) || !(await app.run(`!!globalThis.__pillTerminals?.[${J(key)}]`)); await sleep(100)) assert.ok(Date.now() < end, "a terminal is open");
      await typeLine(app, "clear; seq -f 'row %g alpha beta gamma delta epsilon' 1 900");
      await sees(app, /^row 900 alpha/m);
      await sleep(700);
    };
    const leave = async () => {
      await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
      await app.until(`!document.querySelector('.tm-host')`, 10_000);
      assert.equal(await refusing(), 0, "left, the document has none");
    };
    const fingered = async (state) => {
      assert.equal(await refusing(), 0, `${state}: the terminal asks nothing of the document`);
      const { x, y, line } = await app.run(`(() => { const r = document.querySelector('.tm-view[data-active] .xterm-screen').getBoundingClientRect(); return { x: r.left + r.width * 0.3, y: r.top + r.height * 0.4, line: r.height / __pillTerminals[${J(key)}].size().rows }; })()`);
      await app.run(`(globalThis.__cancels = 0, true)`);

      const was = await term("scroll()");
      assert.equal(was.at, was.end, `${state}: at the prompt`);
      const scrolled = await (await drag([x, y], [0, 200]))();
      const now = await term("scroll()");
      assert.match(scrolled, /^1+$/, `${state}: every move of a scroll may be refused`);
      assert.ok(was.at - now.at >= Math.floor(150 / line), `${state}: the scrollback follows the finger: ${J({ was, now, line })}`);

      await sleep(900);
      const selected = await (await drag([x, y], [0, 120], () => sleep(600)))();
      const { text } = await term("selected()");
      assert.match(selected, /^1+$/, `${state}: every move of a selection may be refused`);
      assert.ok(text.split("\n").length >= Math.floor(100 / line), `${state}: a word held is dragged on by the line: ${J(text.slice(0, 300))}`);
      assert.equal(await app.run(`globalThis.__cancels`), 0, `${state}: the browser takes neither for its own`);

      // A tap lets it go: its two ends sent together, or a slow machine makes a hold of it.
      await Promise.all([app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: Math.round(x), y: Math.round(y), id: 1 }] }), app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] })]);
      await app.until(`!__pillTerminals[${J(key)}].selected().text`, 3000);
      await typeLine(app, "");
      await app.until(`(({ at, end }) => at === end)(__pillTerminals[${J(key)}].scroll())`, 5000);
    };

    assert.equal(await app.run(HOST_OPEN), false, "no toast has shown");
    await open();
    await fingered("no toast yet");
    await toast(false);
    await fingered("a toast came and went over it");
    await leave();
    await open();
    await fingered("a toast came and went before it");
    await toast(true);
    await fingered("a toast is still up");
    await untoast();
    await fingered("that one is gone too");
    await leave();
  } finally {
    await app.close();
    await node?.stop();
  }
});
