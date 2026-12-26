// What the breadcrumbs' foundation changes in the app before any header draws a trail (wiki ux/structured-breadcrumbs,
// "Implementation", wave 1), in a real Chrome on the demo hub:
// - a file open in place (in its ask, in a notice, in the Deliverable Overlay) with edits not saved yet: the browser's Back,
//   and the app's, save them first, once, and only then leave (before, the screen went at once and what was typed a moment
//   ago went with it); the Overlay goes with the screen it was opened on;
// - a pick in the sidebar stands under its default parent, whatever screen it was made from;
// - Back from a helper opened with nothing behind it goes to the thread that started it, not to the project's list;
// - what an ask was opened under is kept over a reload, and Back and Forward are found in the command palette.
// And no header changed: nothing draws a trail yet.

import { test } from "node:test";
import assert from "node:assert/strict";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("live: an unsaved file open in place is saved before its screen is left; a helper's cold Back goes to its parent; the ask keeps what it was opened under", { skip: !process.env.CHROME && "CHROME is not set", timeout: 600_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { hubRead, rows, seedDeliverables } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const at = () => app.run("location.hash");
  const click = async (sel) => {
    const p = await app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; e.scrollIntoView({ block: "center" }); const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
    assert.ok(p, `${sel} is drawn`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
  };
  const key = async (key, code, vk, modifiers = 0) => {
    for (const type of [modifiers ? "rawKeyDown" : "keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers });
  };
  try {
    // A workbook open in place with a number typed a moment ago, and its screen left: where it is opened, and how it is left.
    const IN_PLACE = `.akp-file[data-placement="fullpage"] section.dlv`;
    const place = (w, more) => ({ project: w.project, screen: { kind: "needs", ...more } });
    const overlay = (w) => app.run(`__pill.canvas.overlay({ target: { kind: "deliverable", id: ${J(w.deliverable)} }, context: "ask" })`);
    const hosts = {
      ask: {
        file: IN_PLACE,
        open: async (w) => {
          await app.run(`__pill.go(${J(place(w, { ask: w.ask }))})`);
          await app.until(`!!document.querySelector(".akpin .dlv-expand") && !!document.querySelector('.akpin .dlv-grid td[data-cell="1:1"]')`, 30_000);
          await click(".akpin .dlv-expand");
        },
      },
      notice: {
        file: IN_PLACE,
        open: async (w) => {
          await app.run(`__pill.go(${J(place(w, { notice: w.notice }))})`);
          await app.until(`!!document.querySelector(".akn-file .dlv-expand") && !!document.querySelector('.akn-file .dlv-grid td[data-cell="1:1"]')`, 30_000);
          await click(".akn-file .dlv-expand");
        },
      },
      overlay: {
        file: ".dlo section.dlv",
        open: async (w) => {
          await app.run(`__pill.go(${J(place(w, { ask: w.ask }))})`);
          await app.until(`!!document.querySelector(".akpin .dlv-expand")`, 30_000);
          await overlay(w);
        },
      },
    };
    const BACK = "history.back()";
    for (const [name, host, leave] of [
      ["an ask's file, the browser's Back", hosts.ask, BACK],
      ["an ask's file, the app's Back", hosts.ask, "__pillRoute.back()"],
      ["a notice's file, the browser's Back", hosts.notice, BACK],
      ["a file in the Overlay, the browser's Back", hosts.overlay, BACK],
      ["a file in the Overlay, its Done and the browser's Back at once", hosts.overlay, `(document.querySelector(".dlo .dlo-done").click(), ${BACK})`],
    ]) {
      await t.test(name, async () => {
        const w = seedDeliverables(app.hub, { proposal: false });
        const revisions = () => hubRead(app.hub, "deliverables.revisions", { deliverable: w.deliverable }).revisions.length;
        const INPUT = `${host.file} .dlv-formula input[aria-label="Cell contents"]`;
        const CELL = `${host.file} .dlv-grid td[data-cell="1:1"]`;
        await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "needs" } })`);
        await app.until(`location.hash.endsWith("/inbox")`, 15_000);
        await host.open(w);
        const over = await at();
        await app.until(`!!document.querySelector(${J(CELL)}) && !!document.querySelector(${J(INPUT)})`, 30_000);
        await sleep(400);
        const before = revisions();
        await click(CELL);
        await app.until(`(() => { const i = document.querySelector(${J(INPUT)}); return !!i && !i.disabled && i.value.trim() !== ""; })()`, 10_000);
        await click(INPUT);
        await app.run(`(document.querySelector(${J(INPUT)}).select(), true)`);
        await app.send("Input.insertText", { text: "43210" });
        // Entered and left in one breath: well before the file saves itself.
        await app.run(`(window.__saidAtLeave = null, document.querySelector(${J(INPUT)}).addEventListener("keydown", (e) => { if (e.key === "Enter") setTimeout(() => { ${leave}; window.__saidAtLeave = !!document.querySelector(${J(host.file)}); }, 30); }), true)`);
        await key("Enter", "Enter", 13);
        await app.until(`location.hash !== ${J(over)} && !document.querySelector(${J(host.file)})`, 30_000).catch(async () => assert.fail(`still at ${await at()}, the file ${(await app.run(`!!document.querySelector(${J(host.file)})`)) ? "over it" : "gone"}`));
        assert.ok((await at()).endsWith("/inbox"), `it left for the list behind it: ${await at()}`);
        assert.equal(await app.run("window.__saidAtLeave"), true, "the file was still up as Back was pressed");
        await sleep(300);
        assert.equal(revisions(), before + 1, "what was typed is a revision, one");
        assert.equal(await app.run(`document.querySelectorAll('[role="alertdialog"], .dlo').length`), 0, "nothing left asking, nor over the screen");
        // What the file made inert behind it takes a press again.
        assert.equal(await app.run(`!!document.elementFromPoint(innerWidth / 2, innerHeight / 2)?.closest("[inert]")`), false);
      });
    }

    await t.test("a file in the Overlay with nothing unsaved goes with the screen it was opened on, at once", async () => {
      const w = seedDeliverables(app.hub, { proposal: false });
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "needs" } })`);
      await app.until(`location.hash.endsWith("/inbox")`, 15_000);
      await hosts.overlay.open(w);
      await app.until(`!!document.querySelector('.dlo .dlv-grid td[data-cell="1:1"]')`, 30_000);
      await app.run("(history.back(), true)");
      await app.until(`location.hash.endsWith("/inbox") && !document.querySelector(".dlo")`, 10_000);
    });

    await t.test("a discussion picked in the sidebar from Agent Activity stands in its project, not under that list", async () => {
      const w = seedDeliverables(app.hub, { proposal: false });
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "agent-discussions" } })`);
      const ROW = `.col li.trw[data-row-id="${w.thread}"]`;
      await app.until(`/\\/agents$/.test(location.hash) && !!document.querySelector(${J(ROW)})`, 30_000);
      await click(ROW);
      await app.until(`location.hash.endsWith(${J(`/t/${w.thread}`)})`, 10_000);
      assert.deepEqual(await app.run(`(() => { const k = JSON.parse(sessionStorage.getItem("pill.nav.stack.v1")); return (k.under.find(([i]) => i === k.cursor) ?? [0, []])[1]; })()`), []);
    });

    await t.test("a helper opened by its address: Back goes to the thread that started it", async () => {
      const all = rows(app.hub, "thread");
      const byId = new Map(all.map((r) => [r.id, r]));
      const helper = all.find((r) => r.parent?.thread && byId.get(r.parent.thread)?.project === r.project && r.project);
      assert.ok(helper, "the demo has a helper");
      const origin = await app.run("location.origin");
      // By way of a blank page: another hash alone is a step inside the page, not an address opened.
      await app.send("Page.navigate", { url: "about:blank" });
      await sleep(300);
      await app.send("Page.navigate", { url: `${origin}/#/p/${helper.project}/t/${helper.id}` });
      await app.until(`typeof __pillRoute !== "undefined" && !!document.querySelector("#th-title") && !__pillRoute.canGoBackHistory()`, 60_000);
      await sleep(500);
      await key("[", "BracketLeft", 219, 4);
      await app.until(`location.hash === ${J(`#/p/${helper.project}/t/${helper.parent.thread}`)}`, 10_000).catch(async () => assert.fail(`Back went to ${await at()}`));
    });

    await t.test("an ask opened from its thread keeps it over a reload; no header draws a trail; Back is in the palette", async () => {
      const w = seedDeliverables(app.hub, { proposal: false });
      const askRow = rows(app.hub, "ask").find((a) => a.id === w.ask);
      const thread = { project: w.project, screen: { kind: "thread", id: askRow.thread } };
      await app.run(`__pill.go(${J(thread)})`);
      await app.until(`location.hash.includes(${J(askRow.thread)}) && !!document.querySelector("#th-title")`, 30_000);
      await sleep(500);
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "needs", ask: ${J(w.ask)} } })`);
      await app.until(`location.hash.includes(${J(w.ask)})`, 15_000);
      const under = `(() => { const k = JSON.parse(sessionStorage.getItem("pill.nav.stack.v1")); return (k.under.find(([i]) => i === k.cursor) ?? [0, []])[1]; })()`;
      assert.deepEqual(await app.run(under), [`#/p/${w.project}/t/${askRow.thread}`]);
      await app.send("Page.reload", {});
      await sleep(800);
      await app.until(`typeof __pill !== "undefined" && !!document.querySelector(".akv")`, 60_000);
      assert.deepEqual(await app.run(under), [`#/p/${w.project}/t/${askRow.thread}`]);
      assert.equal(await app.run(`document.querySelectorAll("nav.u-cr, [data-trail]").length`), 0);
      await key("k", "KeyK", 75, 4);
      await app.until(`document.activeElement?.matches(".srw .pcm input")`, 10_000);
      await app.send("Input.insertText", { text: "back" });
      // Its own row, by its name alone: the keys that run it follow in the same line.
      await app.until(`(() => { const row = [...document.querySelectorAll(".srw .rr.pa")].find((e) => e.querySelector(".rn")?.textContent === "Back"); row?.setAttribute("data-e2e", "back"); return !!row; })()`, 10_000).catch(async () => assert.fail(`no Back among: ${await app.run(`[...document.querySelectorAll(".srw .rr")].map((e) => e.textContent.trim().slice(0, 40)).join(" | ")`)}`));
      await click('.srw [data-e2e="back"]');
      await app.until(`location.hash.includes(${J(askRow.thread)})`, 10_000).catch(async () => assert.fail(`Back from the palette went to ${await at()}`));
    });
  } finally {
    await app.close();
  }
});
