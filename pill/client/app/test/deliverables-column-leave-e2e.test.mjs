// A file edited in an ask's or a notice's own column, and its screen left at once (`guardInPlace`, inPlaceLeave.ts), in a
// real Chrome on the demo hub. Before, only a file open over its screen was saved as it was left: one in its column, or
// Expanded and put back there, lost what was typed in the last `AUTOSAVE_MS`. For an ask and a notice, on a desktop, a
// tablet and a phone:
// - typed in the column, or Expanded and put back, and left ahead of the file's own save: one revision, nothing asked;
// - nothing typed: left in the same turn, nothing asked, nothing saved;
// - a save that is refused: asked once a leave; a no keeps the screen and the edit, a yes leaves.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** How long after the last edit a file saves itself: read from the source so the two agree. */
const AUTOSAVE_MS = Number(/export const AUTOSAVE_MS = (\d+);/.exec(readFileSync(new URL("../src/deliverables/adapterContract.ts", import.meta.url), "utf8"))?.[1]);

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
const HOSTS = [
  { name: "ask", at: ".akpin", screen: (w) => ({ kind: "needs", ask: w.ask }) },
  { name: "notice", at: ".akn-file", screen: (w) => ({ kind: "needs", notice: w.notice }) },
];
const BROWSER_BACK = "history.back()";
const APP_BACK = "__pillRoute.back()";

test("live: a file edited in an ask's or a notice's column is saved before its screen is left; a clean one is left at once", { skip: !process.env.CHROME && "CHROME is not set", timeout: 900_000 }, async (t) => {
  assert.ok(AUTOSAVE_MS > 0, `AUTOSAVE_MS read from adapterContract.ts (${AUTOSAVE_MS})`);
  const { openApp } = await import("./browser.mjs");
  const { hubRead, seedDeliverables } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal, listen: true });
  const press = async (sel) => {
    const p = await app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; e.scrollIntoView({ block: "center", inline: "nearest" }); const r = e.getBoundingClientRect(), x = r.x + r.width / 2, y = r.y + r.height / 2, hit = document.elementFromPoint(x, y); return { x, y, ok: r.width > 0 && !!hit && (hit === e || e.contains(hit)), hit: String(hit?.className ?? "").slice(0, 80) }; })()`);
    assert.ok(p?.ok, `${sel} can be pressed where it is drawn (${J(p)})`);
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: type === "mouseMoved" ? "none" : "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: type === "mouseMoved" ? 0 : 1 });
  };
  const placed = (host) => `document.querySelector(${J(`${host.at} section.dlv`)})?.closest("[data-placement].akp-file")?.dataset.placement`;
  /** The list, then the ask or the notice opened on it, its file drawn in the column. Its parts, and how many revisions it has. */
  const open = async (host) => {
    const w = seedDeliverables(app.hub, { proposal: false });
    const file = `${host.at} section.dlv`;
    const s = { w, host, file, cell: `${file} .dlv-grid td[data-cell="1:1"]`, input: `${file} .dlv-formula input[aria-label="Cell contents"]`, revisions: () => hubRead(app.hub, "deliverables.revisions", { deliverable: w.deliverable }).revisions.length };
    await app.run(`(__pill.go({ project: ${J(w.project)}, screen: { kind: "needs" } }), true)`);
    await app.until(`location.hash.endsWith("/inbox")`, 15_000);
    await app.run(`(__pill.go({ project: ${J(w.project)}, screen: ${J(host.screen(w))} }), true)`);
    await app.until(`!!document.querySelector(${J(s.cell)}) && !!document.querySelector(${J(s.input)}) && !!document.querySelector(${J(`${file} .dlv-expand`)})`, 30_000);
    await sleep(400);
    assert.equal(await app.run(placed(host)), "panel", "in its column");
    s.hash = await app.run("location.hash");
    s.before = s.revisions();
    // What the page asks, by the browser's own confirm or a dialog of the app's: counted, and answered `__answer`.
    await app.run(`(() => {
      window.__asked = [];
      window.__answer = false;
      window.confirm = (words) => (window.__asked.push(String(words)), window.__answer);
      window.__dialogs?.disconnect();
      window.__dialogs = new MutationObserver((all) => { for (const m of all) for (const n of m.addedNodes) if (n instanceof Element && (n.matches('[role="alertdialog"]') || n.querySelector('[role="alertdialog"]'))) window.__asked.push("dialog: " + n.textContent.slice(0, 120)); });
      window.__dialogs.observe(document.body, { childList: true, subtree: true });
      return true;
    })()`);
    return s;
  };
  /**
   * A number typed and entered, then in one breath (`back`: put back in the column first) the screen left by `leave`, all
   * from inside the page, so it is ahead of the file's own save whatever the line to the browser costs.
   */
  const typeAndLeave = async (s, value, leave, back = false) => {
    await press(s.cell);
    await app.until(`(() => { const i = document.querySelector(${J(s.input)}); return !!i && !i.disabled && i.value.trim() !== ""; })()`, 10_000);
    await press(s.input);
    await app.run(`(() => {
      const i = document.querySelector(${J(s.input)});
      i.select();
      window.__left = null;
      i.addEventListener("keydown", (e) => {
        if (e.key !== "Enter") return;
        const t0 = performance.now();
        const go = () => {
          window.__left = { ms: Math.round(performance.now() - t0), from: ${placed(s.host)}, up: !!document.querySelector(${J(s.file)}) };
          ${leave};
        };
        setTimeout(() => {
          if (!${back}) return go();
          const drawn = (sel) => [...document.querySelectorAll(sel)].find((b) => b.getClientRects().length);
          (drawn(${J(`${s.file} .dlv-bar .dlv-beside`)}) ?? drawn(${J(`${s.file} .dlv-bar .dlv-close`)})).click();
          const look = () => (${placed(s.host)} === "panel" ? go() : setTimeout(look, 5));
          look();
        }, 30);
      }, { capture: true, once: true });
      return true;
    })()`);
    await app.send("Input.insertText", { text: value });
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
    await app.until("!!window.__left", 10_000);
    const left = await app.run("window.__left");
    assert.deepEqual({ from: left.from, up: left.up }, { from: "panel", up: true }, "left from the column");
    assert.ok(left.ms < AUTOSAVE_MS, `left ${left.ms}ms after Enter, ahead of the file's own save (${AUTOSAVE_MS}ms)`);
  };
  const gone = (s) => app.until(`location.hash.endsWith("/inbox") && !document.querySelector(${J(s.file)})`, 30_000).catch(async () => assert.fail(`still at ${await app.run("location.hash")}, asked ${J(await app.run("window.__asked"))}`));
  const asked = () => app.run("window.__asked");

  try {
    for (const d of DEVICES) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col, .scr, .app')", 30_000);
      for (const host of HOSTS) {
        for (const [how, leave] of [["the browser's Back", BROWSER_BACK], ["the app's Back", APP_BACK]])
          await t.test(`${host.name}, ${d.name}: typed in the column, left by ${how}`, async () => {
            const s = await open(host);
            await typeAndLeave(s, "43210", leave);
            await gone(s);
            // Past the file's own save too: it never saves the same edit twice.
            await sleep(AUTOSAVE_MS + 500);
            assert.equal(s.revisions(), s.before + 1, "what was typed is a revision, one");
            assert.deepEqual(await asked(), [], "nothing asked");
          });
        await t.test(`${host.name}, ${d.name}: typed Expanded, put back in the column, left`, async () => {
          const s = await open(host);
          await press(`${s.file} .dlv-expand`);
          await app.until(`${placed(host)} === "fullpage"`, 10_000);
          await sleep(700);
          await typeAndLeave(s, "43211", BROWSER_BACK, true);
          await gone(s);
          await sleep(AUTOSAVE_MS + 500);
          assert.equal(s.revisions(), s.before + 1, "what was typed is a revision, one");
          assert.deepEqual(await asked(), [], "nothing asked");
        });
        await t.test(`${host.name}, ${d.name}: nothing typed, left at once`, async () => {
          const s = await open(host);
          const list = { project: s.w.project, screen: { kind: "needs" } };
          // The app's own place, not the address: a phone's list is a root, whose address follows as its step back lands.
          // Read a microtask on, once the signal has settled: ahead of any task, so of a save or a step back landing.
          const at = await app.run(`(async () => { __pill.go(${J(list)}); await null; return __pillRoute.hashOf(__pillRoute.place()); })()`);
          assert.ok(at.endsWith("/inbox"), `left in the same turn: ${at}`);
          await gone(s);
          const again = await open(host);
          await app.run(`(${BROWSER_BACK}, true)`);
          await gone(again);
          assert.deepEqual(await asked(), [], "nothing asked");
          assert.deepEqual([s.revisions(), again.revisions()], [s.before, again.before], "nothing saved");
        });
      }
      for (const host of HOSTS)
        await t.test(`${host.name}, ${d.name}: a save refused asks once a leave; a no stays, a yes leaves`, async () => {
          const s = await open(host);
          await app.run(`(() => { const p = __pill.the(), send = p.send.bind(p); p.send = (name, args, ...rest) => (name === "deliverable.commit_revision" ? { answer: Promise.resolve({ ok: false, reason: "The hub couldn't be reached" }) } : send(name, args, ...rest)); return true; })()`);
          await typeAndLeave(s, "43212", BROWSER_BACK);
          await app.until("window.__asked.length > 0", 15_000);
          await sleep(600);
          assert.equal((await asked()).length, 1, `asked once: ${J(await asked())}`);
          assert.equal(await app.run("location.hash"), s.hash, "a no keeps the screen");
          assert.equal(await app.run(`document.querySelector(${J(s.cell)})?.textContent.replace(/[^0-9]/g, "")`), "43212", "and the edit");
          await app.run(`(window.__answer = true, ${BROWSER_BACK}, true)`);
          await gone(s);
          assert.equal((await asked()).length, 2, `asked once more: ${J(await asked())}`);
          assert.equal(s.revisions(), s.before);
        });
    }
    assert.deepEqual(app.said.filter((x) => x.level === "error").map((x) => x.text.slice(0, 300)), [], "the page said nothing wrong");
  } finally {
    await app.close();
  }
});
