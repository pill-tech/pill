// The offline bar under what opens over a page, in the real app on a real hub (31 Dec 2026): it stays in the page's own
// flow, under Search, a panel laid over a thread, and a pinned file Expanded or in Compare, though each makes the page
// under it `inert`. It never jumps to the window's top over what was opened, and the page under it never moves.
// The bar behind an ask made ready is ask-triage-speed-browser.test.mjs's.
//
//   CHROME="$(sh ../sync/bench/chrome.sh)" node --test test/sync-offline-under-browser.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { openAppWithRoom } from "./browser.mjs";
import { HUB } from "./deliverables-seed.mjs";
import * as L from "./ask-triage-lib.mjs";

const { J, PRIMARY, sleep, view } = L;
const skip = !(process.env.CHROME && existsSync(HUB)) && "needs CHROME and a built pill-hub";

/** Every offline bar drawn, where it is, and where the page under it starts. */
const AT = `(() => {
  const drawn = (e) => e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true }) && !e.closest('[data-parked]');
  const box = (e) => { const r = e.getBoundingClientRect(); return [r.top, r.left, r.width].map(Math.round); };
  const body = [...document.querySelectorAll('.th > .msgs, .main.akv .akv-t, .scr.app > .main > :not(header, .sy-off)')].find(drawn);
  return { bars: [...document.querySelectorAll('.sy-off')].filter(drawn).map((e) => ({ fixed: e.classList.contains('sy-fix'), box: box(e) })), body: body ? box(body)[0] : null };
})()`;

test("offline, the bar stays in the page's flow under Search, a panel over a thread, and a pinned file Expanded or in Compare", { skip, timeout: 420_000 }, async (t) => {
  const app = await openAppWithRoom({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const project = L.makeProject(app.hub, "Offline");
    const thread = L.makeThread(app.hub, project, "Offline asks");
    // One it started, for the panel of who started whom.
    L.cmd(app.hub, "thread.create", { project, title: "Its helper", harness: "claude-code" }, thread);
    const plain = L.raise(app.hub, thread, "Plain", L.APPROVE("the plain one"));
    const pinned = L.raisePinned(app.hub, project, thread, "Pinned plan");
    // One for each width: once compared, a file is not asked to be compared again.
    const moved = [1440, 834].map((w) => {
      const m = L.raisePinned(app.hub, project, thread, `Moved plan ${w}`);
      L.moveFile(app.hub, m, "# Moved plan\n\nThe dates moved to May.\n");
      return m;
    });

    const go = (screen, p = project) => app.run(`(__pill.go({ project: ${J(p)}, screen: ${J(screen)} }), true)`);
    const width = async (w, h) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: false });
      await app.until(`innerWidth === ${w}`, 5_000);
      await sleep(300);
    };
    const wrong = [];
    /** Offline on the page as it is; `up` opens something over it, `down` closes it. */
    const stays = async (what, up, down) => {
      console.log(`step: ${what}`);
      await app.run(`__pill.showSync({ phase: "offline", initial: false }).then(() => true)`);
      await app.until(`${AT}.bars.length === 1`, 5_000);
      await sleep(800);
      const before = await app.run(AT);
      await up();
      // Where the bar goes is worked out again on any change in the page, as a live one always has some: Search itself,
      // drawn outside the frame, is none.
      await app.run(`(window.dispatchEvent(new Event("resize")), true)`);
      await sleep(1000);
      const under = await app.run(AT);
      await down();
      await sleep(1000);
      const after = await app.run(AT);
      console.log(`  ${J({ before, under, after })}`);
      assert.equal(before.bars[0].fixed, false, `${what}: in the page's flow to begin with`);
      assert.notEqual(before.body, null, `${what}: a page to look at`);
      if (J(under) !== J(before)) wrong.push(`${what}: with it open ${J(under)}, not ${J(before)}`);
      if (J(after) !== J(before)) wrong.push(`${what}: closed again ${J(after)}, not ${J(before)}`);
      await app.run(`__pill.showSync(null).then(() => true)`);
      await app.until(`${AT}.bars.length === 0`, 5_000);
    };
    const search = [
      async () => {
        await app.run(`(document.activeElement?.blur?.(), true)`);
        for (const mod of ["metaKey", "ctrlKey"]) {
          if (await app.run(`!!document.querySelector('.pal')`)) break;
          await app.run(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ${mod}: true, bubbles: true })), true)`);
          await app.until(`!!document.querySelector('.pal')`, 3_000).catch(() => {});
        }
        assert.ok(await app.run(`!!document.querySelector('.pal')`), "Search opened");
      },
      async () => {
        await L.key(app, "Escape");
        await app.until(`!document.querySelector('.pal')`, 5_000);
      },
    ];
    const over = (placement) => `!!document.querySelector('.akp-file[data-placement="${placement}"]')`;
    const inert = (id) => app.run(`!!${view(id)}?.querySelector('.sy-off')?.closest('[inert]') || !!${view(id)}?.querySelector('.sy-off[inert]')`);
    const openAsk = async (id, file) => {
      await L.openFromList(app, project, id);
      if (file) await app.until(`!!${view(id)}.querySelector('.akp-file .dlv-expand')`, 20_000);
      await sleep(800);
    };

    for (const [i, [w, h]] of [[1440, 900], [834, 1194]].entries()) {
      await width(w, h);
      await go({ kind: "none" }, null);
      await app.until(`!document.querySelector('.main.akv, .main.akn')`, 10_000);
      await sleep(800);
      await stays(`${w}: Search over the start page`, ...search);

      await openAsk(plain);
      await stays(`${w}: Search over an ask`, ...search);

      await openAsk(pinned.ask, true);
      await stays(
        `${w}: a pinned file Expanded`,
        async () => {
          await app.run(`(${view(pinned.ask)}.querySelector('.dlv-expand').click(), true)`);
          await app.until(over("fullpage"), 10_000);
          assert.ok(await inert(pinned.ask), "the page round it is inert: what this looks at");
        },
        async () => {
          await L.key(app, "Escape");
          await app.until(`!${over("fullpage")}`, 10_000);
        },
      );

      await openAsk(moved[i].ask, true);
      await app.until(`/Compare/.test((${PRIMARY})?.textContent)`, 10_000);
      await stays(
        `${w}: a pinned file in Compare`,
        async () => {
          await L.clickAt(app, PRIMARY);
          await app.until(over("compare"), 10_000);
        },
        async () => {
          await L.key(app, "Escape");
          await app.until(`!${over("compare")}`, 10_000);
        },
      );
    }

    // An upright tablet has no room beside the thread: the panel lies over it.
    await go({ kind: "thread", id: thread });
    await app.until(`!!document.querySelector('.th #th-title') && !!document.querySelector('.thh .lnc')`, 20_000);
    await sleep(1000);
    const panel = `document.querySelector('.th > .lnp:not(.te-assets):not(.tf-frame)')`;
    await stays(
      "834: who started whom over a thread",
      async () => {
        await app.run(`(document.querySelector('.thh .lnc').click(), true)`);
        await app.until(`${panel}?.dataset.mode === 'over'`, 5_000);
        assert.ok(await app.run(`!!document.querySelector('.th > [inert]')`), "the thread under it is inert: what this looks at");
      },
      async () => {
        await app.run(`(document.querySelector('.th > .lnp-scrim:not(.dlp-scrim):not(.tf-scrim):not(.te-scrim)').click(), true)`);
        await app.until(`!${panel}`, 5_000);
      },
    );
    assert.deepEqual(wrong, [], wrong.join("\n"));
    assert.deepEqual(L.pageErrors(app), []);
  } finally {
    await app.close();
  }
});
