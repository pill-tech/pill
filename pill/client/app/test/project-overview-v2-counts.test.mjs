// The numbers on a project's redesigned Overview, on a device that holds only some of what they count: one that never saw
// the project, opened on Home and moved to it. What is stuck and what is on the member are right before any outcome is opened,
// what the device never held still counts as it closes, comes back or moves, and the notices are as many as the Inbox lists.
// Against a real hub and a project as busy as outcome-ledger-world.mjs makes it.
//
//   CHROME=… node --test test/project-overview-v2-counts.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { settle, sleep } from "./outcome-ledger-hands.mjs";
import { cmd, outcomesWorld, rows } from "./outcome-ledger-world.mjs";

process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "project_overview_v2" });
const J = JSON.stringify;
const LI = (id) => `.led li[data-row-id="${id}"]`;

test("the numbers of a project's Overview on a device that never saw the project", { timeout: 900_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const { project, member, ids, threads } = await outcomesWorld(app.hub, { now: app.port });
    const words = (sel) => app.run(`document.querySelector(${J(sel)})?.textContent.trim() ?? null`);
    const flagOf = (n) => words(`${LI(ids[n - 1])} .gl-st`);
    const openOf = async (n) => Number(/of (\d+)/.exec((await words(`${LI(ids[n - 1])} .gl-of`)) ?? "")?.[1] ?? NaN);
    const becomes = async (n, want, what, ms = 10_000) => assert.ok(await settle(async () => (await openOf(n)) === want, ms), `${what}: ${await openOf(n)}, not ${want}`);
    /** The app as a device that has kept nothing opens it, on Home. */
    const newDevice = async () => {
      await app.send("Page.navigate", { url: "about:blank" });
      await app.send("Storage.clearDataForOrigin", { origin: `http://127.0.0.1:${app.port}`, storageTypes: "all" });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
      await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp && !!document.querySelector('.home-th, .gl')`, 30_000);
      assert.equal(await app.run(`__pill.the().status.workingSetActive`), true, "a working set");
      assert.match(await app.run(`location.hash`), /^#?\/?$/, "on Home");
    };
    const toProject = async () => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`document.querySelectorAll('.led li[data-ranked]').length === ${ids.length}`, 20_000);
      await app.until(`!document.querySelector('.led .gl-d[data-known=no]')`, 30_000);
    };
    /** A member's look back at the window, once one reads the lists again. */
    const lookBack = async () => (await sleep(30_100), app.run(`(window.dispatchEvent(new Event('focus')), true)`));

    await t.test("what is stuck and what is on the member, before any outcome is opened", async () => {
      await newDevice();
      await toProject();
      assert.equal(await words(".led-hs"), "3 stuck");
      assert.deepEqual([await flagOf(2), await flagOf(5), await flagOf(9), await flagOf(22)], ["2 stuck", "1 stuck", "1 on you", "1 on you"]);
      assert.match(await app.run(`location.hash`), /\/p\/[^/]+\/?$/, "none was opened");
    });

    await t.test("a list read again while the first reading is under way: four pages at once at most, and none left out", async () => {
      await newDevice();
      await app.run(`(() => { const p = __pill.the(), page = p.itemsPage.bind(p), r = window.__reads = { now: 0, most: 0, all: 0 }; p.itemsPage = async (q) => { r.all++; r.most = Math.max(r.most, ++r.now); try { await new Promise((f) => setTimeout(f, 1000)); return await page(q); } finally { r.now--; } }; return true; })()`);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`document.querySelectorAll('.led li[data-ranked]').length === ${ids.length} && __reads.all >= 4`, 20_000);
      const toCome = () => app.run(`document.querySelectorAll('.led .gl-d[data-known=no]').length`);
      // One made in the outcome read first, which is so read again with most of the others still to come.
      const made = (await cmd(app.hub, "item.file", { project, outcome: ids[0], title: "Filed while the counts come in", closes_on: { kind: "manual" }, auto_dispatch: false })).result.output;
      await sleep(1_600);
      const had = await toCome();
      assert.ok(had > 10, `the reading is under way: ${had} to come`);
      // And one more outcome: the lists are others than they were, and those still to come are asked for anew.
      const more = (await cmd(app.hub, "outcome.create", { project, title: "Made while the counts come in" })).result.output.row.id;
      await app.until(`!!document.querySelector(${J(LI(more))})`, 5_000);
      const still = await toCome();
      assert.ok(still > 4, `and still is: ${still} to come`);
      await app.until(`!document.querySelector('.led .gl-d[data-known=no]')`, 40_000);
      const { most, all } = await app.run(`({ most: __reads.most, all: __reads.all })`);
      console.log(`${had} to come, then ${still}; ${all} pages in all, ${most} at once at most`);
      await cmd(app.hub, "item.drop", { item: made.row?.id ?? made.item, note: "Only for this" });
      await cmd(app.hub, "outcome.close", { outcome: more });
      await app.until(`document.querySelectorAll('.led li[data-ranked]').length === ${ids.length}`, 10_000);
      assert.equal(most, 4);
    });

    const open = (await rows(app.hub, "item")).filter((i) => i.project === project && i.state === "open");
    /** A task of the outcome at `n` that no agent has: the device was never sent it, but the one each page of its list brings. */
    const unheld = (n, skip = 1) => open.filter((i) => i.outcome === ids[n - 1] && !i.claim && !i.stuck && i.holder?.kind !== "member").sort((a, b) => (a.rank < b.rank ? -1 : a.rank > b.rank ? 1 : a.created_rev - b.created_rev))[skip];

    await t.test("a task no agent has gets stuck, comes to the member, and closes", async () => {
      const task = unheld(7).id;
      await cmd(app.hub, "item.stuck", { item: task, reason: "Waits on a key" });
      assert.ok(await settle(async () => (await words(".led-hs")) === "4 stuck" && (await flagOf(7)) === "1 stuck"), `${await words(".led-hs")}, ${await flagOf(7)}`);
      await cmd(app.hub, "item.hold", { item: task, holder: { kind: "member", member }, auto_dispatch: false });
      assert.ok(await settle(async () => (await words(".led-hs")) === "3 stuck" && (await flagOf(7)) === "1 on you"), `${await words(".led-hs")}, ${await flagOf(7)}`);
      const had = await openOf(7);
      await cmd(app.hub, "item.drop", { item: task, note: "No longer needed" });
      assert.ok(await settle(async () => (await flagOf(7)) === null), `${await flagOf(7)}`);
      await becomes(7, had - 1, "one fewer");
    });

    await t.test("a task the device never held: closed, reopened and moved while the page is open", async () => {
      const one = unheld(1), had = await openOf(1);
      const close = (item) => cmd(app.hub, "item.close", { item, proof: { kind: "manual", by: { kind: "member", member }, note: "Checked by hand" } });
      await close(one.id);
      await lookBack();
      await becomes(1, had - 1, "closed, on a look back at the window");
      await cmd(app.hub, "item.reopen", { item: one.id, note: "Not done after all" });
      await becomes(1, had, "reopened, by itself");
      const two = unheld(3), from = await openOf(3), to = await openOf(4);
      await cmd(app.hub, "item.move", { item: two.id, outcome: ids[3] });
      await becomes(4, to + 1, "where it went, by itself");
      await lookBack();
      await becomes(3, from - 1, "where it was");
      const was = await openOf(1);
      await close(unheld(1, 2).id);
      await becomes(1, was - 1, "closed, with nobody near the window: within a minute or so", 75_000);
    });

    await t.test("the notices are the hub's count, however many of another project's came since", async () => {
      const elsewhere = app.world.projects[0];
      // The newest hundred of every project's are all a device is sent.
      const posts = Array.from({ length: 104 }, (_, i) => i);
      await Promise.all(Array.from({ length: 8 }, async () => {
        for (let i = posts.shift(); i !== undefined; i = posts.shift()) await cmd(app.hub, "notice.post", { project: elsewhere, text: `Nightly check ${i} passed`, key: `night-${i}` });
      }));
      await newDevice();
      await toProject();
      const notices = () => app.run(`[...document.querySelectorAll('.nb-seg button')].map((b) => b.getAttribute('aria-label')).find((w) => w.startsWith('Notices')) ?? null`);
      assert.ok(await settle(async () => (await notices()) === "Notices: 3"), `${await notices()}`);
      await app.run(`([...document.querySelectorAll('.nb-seg button')].at(-1).click(), true)`);
      assert.ok(await settle(() => app.run(`document.querySelectorAll('.nb .gl-r').length === 3`)), "and the three are drawn");
      await cmd(app.hub, "notice.post", { project, thread: threads[4], text: "The cache is warm again", key: "warm" }, threads[4]);
      assert.ok(await settle(async () => (await notices()) === "Notices: 4"), `one more: ${await notices()}`);
      const mine = (await rows(app.hub, "notice")).find((x) => x.project === project && !x.past);
      await cmd(app.hub, "notice.dismiss", { notice: mine.id });
      assert.ok(await settle(async () => (await notices()) === "Notices: 3"), `one fewer: ${await notices()}`);
      await sleep(1_500);
      assert.equal(await notices(), "Notices: 3", "and so it stays once it is read again");
    });
  } finally {
    await app.close();
  }
});
