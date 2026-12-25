// An ask's and a notice's pinned files against a real hub, in a real Chromium (`itm_01MAACRJ0CT8YM801VSF6G8CG4`, Step 4
// P2-3): a slow read of an ask that pins nothing draws no place at all; a pin that lands while the ask is open draws the
// place at once (`pins_rev` pushed with the ask's row) and then the file, with no reload; a second pin keeps the first
// file's surface (no remount); Notice Focus draws its head at once and its delivered file the same way, Start thread
// held while the file is read; a failed read says so with Try again, which moves focus to the place and recovers; and
// the ledger's Measured label stands at its table's top, and over it in one column (as wide as the ask is: desktop,
// iPad portrait, phone). No error the page says goes unchecked.
//
// Reads of `deliverables.pins` are slowed or failed in the page itself (the engine's `read`, wrapped), so every other
// read and the hub's own pushes are as they are.
//
// `ASKPIN_SHOTS=<folder>` also keeps a picture of each state (desktop, the demo's theme): askpin-<state>.jpg.
//
//   cargo build --release -p pill-hub --bin pill-hub && cargo build --release -p pill-sync --example stand_in_node
//   npm run build && CHROME="$(sh ../sync/bench/chrome.sh)" node --test test/askpin-loading-live-refresh-e2e.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, registerKept, rows, seedDeliverables } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const FILE = ".akpin section.dlv";
const WAIT = ".akpin-loading";
const FAIL = ".akpin-error";

const shots = process.env.ASKPIN_SHOTS ? resolve(process.env.ASKPIN_SHOTS) : null;
if (shots) mkdirSync(shots, { recursive: true });

/**
 * In the page: `deliverables.pins` reads wrapped (`__pinsHook.delay` ms late, the next `__pinsHook.fail` of them
 * refused), and every place or error the block ever drew counted (`__pinsSeen`), so a flash between two looks is seen.
 */
const HOOK = `(() => {
  const p = __pill.the();
  if (!p.__pinsWrapped) {
    const orig = p.read.bind(p);
    p.read = (name, args) => {
      if (name !== "deliverables.pins") return orig(name, args);
      const h = window.__pinsHook;
      h.calls++;
      const go = () => (h.fail > 0 ? (h.fail--, Promise.reject(new Error("test: the pins read failed"))) : orig(name, args));
      return h.delay > 0 ? new Promise((r) => setTimeout(r, h.delay)).then(go) : go();
    };
    p.__pinsWrapped = true;
  }
  window.__pinsHook = { delay: 0, fail: 0, calls: 0 };
  const seen = (window.__pinsSeen = { loading: 0, error: 0, labels: [] });
  const look = () => {
    const w = document.querySelector(${J(WAIT)});
    if (w) {
      seen.loading++;
      const t = w.textContent.trim();
      if (!seen.labels.includes(t)) seen.labels.push(t);
    }
    if (document.querySelector(${J(FAIL)})) seen.error++;
  };
  window.__pinsObs?.disconnect();
  window.__pinsObs = new MutationObserver(look);
  window.__pinsObs.observe(document.body, { subtree: true, childList: true, characterData: true });
  return true;
})()`;

test("pinned files: no flash, live pins, no remount, Notice Focus, Try again and Measured, on a real hub", { timeout: 600_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, listen: true, signal: t.signal });
  const hub = app.hub;
  const hook = (o) => app.run(`(Object.assign(window.__pinsHook, ${J(o)}), true)`);
  const seen = () => app.run("({ ...window.__pinsSeen })");
  const resetSeen = () => app.run("(Object.assign(window.__pinsSeen, { loading: 0, error: 0, labels: [] }), true)");
  /** A finger, not a mouse: touch, and `pointer`/`any-pointer: coarse` with no hover, as a tablet or phone says. */
  const coarse = async (on) => {
    // Off takes no touch points (Chrome refuses 0).
    await app.send("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    await app.send("Emulation.setEmulatedMedia", { features: on ? [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-hover", value: "none" }] : [] });
  };
  const ANSWER_BAR = ".akv-a .akb";
  const shot = async (name) => {
    if (!shots) return;
    const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 75, captureBeyondViewport: false });
    const file = join(shots, `askpin-${name}.jpg`);
    writeFileSync(file, Buffer.from(g.data, "base64"));
    step(`shot ${file}`);
  };
  try {
    const w = seedDeliverables(hub);
    const second = registerKept(hub, { project: w.project, thread: w.thread, name: "Board notes.md", mime: "text/markdown", bytes: Buffer.from("# Board notes\n\nRev 2 goes in the pack.\n", "utf8") });
    const raise = (title, extra = {}) => {
      cmd(hub, "ask.raise", { thread: w.thread, title, context: "The Q4 budget is ready for sign-off before the board pack goes out on Friday.", parts: [{ id: "ok", kind: "approve", action: "Approve the Q4 budget", does: "Sends rev 2 to the board pack.", where: "Q4 budget.xlsx", undo: "Ask for changes before Friday." }], ...extra }, w.thread);
      const id = rows(hub, "ask").find((a) => a.title === title)?.id;
      assert.ok(id, `the ask ${title} was raised`);
      return id;
    };
    const pinAsk = (ask, ids) => cmd(hub, "deliverable.pin", { ask, deliverables: ids.map((d) => ({ deliverable: d })) });
    await app.run(`(window.__pageId = Math.random(), true)`);
    const pageId = await app.run("window.__pageId");
    await app.run(HOOK);

    // One ask through the first three steps, each a subtest of the run's own (never one inside another: a subtest asked
    // of the run while another of its subtests runs waits for that one to end, which never comes).
    let ask = null;
    await t.test("an ask that pins nothing: a slow read draws no place at all", async () => {
      ask = raise(`Nothing pinned ${Date.now().toString(36)}`);
      assert.equal(rows(hub, "ask").find((a) => a.id === ask)?.pinned_deliverables_count, 0, "the hub writes a known 0");
      await hook({ delay: 400 });
      await resetSeen();
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
      await app.until("!!document.querySelector('.akv-a')", 20_000);
      await app.until("window.__pinsHook.calls > 0", 10_000);
      await sleep(900);
      const s = await seen();
      step(`unpinned: ${J(s)}`);
      assert.equal(s.loading, 0, "no place drawn for an ask known to pin nothing");
      assert.equal(s.error, 0);
      assert.equal(await app.run(`document.querySelectorAll(".akpin").length`), 0);
      t.diagnostic(`ask ${ask}`);
    });

    await t.test("a pin that lands while it is open: its place at once, then the file, with no reload", async () => {
      assert.ok(ask, "the unpinned ask's step ran");
      await hook({ delay: 1500 });
      await resetSeen();
      const callsBefore = await app.run("window.__pinsHook.calls");
      pinAsk(ask, [w.deliverable]);
      await app.until(`!!document.querySelector(${J(WAIT)})`, 10_000);
      assert.equal(await app.run(`document.querySelector(${J(WAIT)}).textContent.trim()`), "Loading pinned file");
      await shot("loading");
      await app.until(`!!document.querySelector(${J(FILE)})`, 30_000);
      assert.equal(await app.run("window.__pageId"), pageId, "no reload");
      assert.equal(await app.run(`document.querySelectorAll(${J(WAIT)}).length`), 0, "the place gives way to the file");
      await sleep(500);
      // The pin's one write of the row (its count and `pins_rev` together) reads the pins once, never again on its own.
      assert.equal((await app.run("window.__pinsHook.calls")) - callsBefore, 1, "one read for the pin that landed");
      await shot("loaded");
    });

    await t.test("a second pin keeps the first file's surface: no remount, no place drawn again", async () => {
      await hook({ delay: 600 });
      await app.run(`(document.querySelector(${J(FILE)}).__askpinFirst = true, true)`);
      await resetSeen();
      pinAsk(ask, [w.deliverable, second]);
      await app.until(`document.querySelectorAll(${J(FILE)}).length === 2`, 30_000);
      const kept = await app.run(`[...document.querySelectorAll(${J(FILE)})].some((el) => el.__askpinFirst === true)`);
      assert.equal(kept, true, "the first file's own surface is still the one drawn");
      const s = await seen();
      assert.equal(s.loading, 0, "files shown are never swapped back to their place");
      assert.equal(await app.run("window.__pageId"), pageId, "no reload");
    });

    await t.test("a failed read: the error, Try again moves focus to the place and recovers", async () => {
      const ask = raise(`Failed read ${Date.now().toString(36)}`);
      pinAsk(ask, [w.deliverable]);
      // Every read refused until Try again: the ask's row synced after it opened starts a newer read, and the older
      // one's answer is dropped (as it should be), so one refused read alone may never be the one shown.
      await hook({ delay: 0, fail: 1_000_000 });
      await resetSeen();
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
      await app.until(`!!document.querySelector(${J(FAIL)}) || window.__pinsSeen.error > 0`, 20_000).catch(async (e) => {
        throw new Error(`${e.message}: ${J(await app.run("({ hook: window.__pinsHook, seen: window.__pinsSeen, pins: document.querySelectorAll('.akpin').length })"))}`);
      });
      await app.until(`!!document.querySelector(${J(FAIL)})`, 2_000);
      const fail = await app.run(`({ text: document.querySelector(${J(FAIL)}).textContent.trim(), role: document.querySelector(${J(FAIL)}).getAttribute("role"), answers: document.querySelectorAll(".akp-answers").length })`);
      step(`failed: ${J(fail)}`);
      assert.match(fail.text, /^Pinned file unavailable\s*Try again$/);
      assert.equal(fail.role, "alert");
      // M1: files known to be pinned and not read: the ask's own answer bar stays aside, so no yes goes without them.
      assert.equal(await app.run(`document.querySelectorAll(${J(ANSWER_BAR)}).length`), 0, "no answer bar under a failed read of pinned files");
      // The error is as tall as what it says (no empty frame under Try again).
      const failBox = await app.run(`(() => { const s = document.querySelector(${J(FAIL)} + " .akp-fail") ?? document.querySelector(${J(FAIL)}); const b = s.querySelector("button").getBoundingClientRect(), r = s.getBoundingClientRect(); return { below: r.bottom - b.bottom, height: r.height }; })()`);
      step(`failed box: ${J(failBox)}`);
      assert.ok(failBox.below <= 24, `no empty space under Try again (${J(failBox)})`);
      await shot("error");
      // On a coarse pointer, Try again is a finger's size.
      await coarse(true);
      await sleep(200);
      const tap = await app.run(`(() => { const r = document.querySelector(${J(FAIL)}).querySelector("button").getBoundingClientRect(); return { h: r.height, w: r.width }; })()`);
      step(`try again, coarse: ${J(tap)}`);
      assert.ok(tap.h >= 44 && tap.w >= 44, `Try again at least 44px on a coarse pointer (${J(tap)})`);
      await coarse(false);
      await sleep(100);
      await hook({ delay: 1500, fail: 0 });
      await app.run(`(document.querySelector(${J(FAIL)} + " button") ?? document.querySelector(${J(FAIL)}).querySelector("button")).click()`);
      await app.until(`!!document.querySelector(${J(WAIT)})`, 5_000);
      await app.until(`document.activeElement?.classList.contains("akp-wait") === true`, 2_000);
      await app.until(`!!document.querySelector(${J(FILE)})`, 30_000);
      assert.equal(await app.run(`document.querySelectorAll(${J(FAIL)}).length`), 0);
    });

    await t.test("Notice Focus: its head at once, its delivered file live, Start thread held while it is read", async () => {
      const key = `askpin-e2e-${Date.now().toString(36)}`;
      const text = "The Q4 budget is final.\n\nRev 2 is what goes in the board pack.";
      const posted = cmd(hub, "notice.post", { text, key, ...(w.project ? { project: w.project } : {}), thread: w.thread }, w.thread);
      // The id as the command gives it (as the seed reads it), else the row by its key or text.
      const notice = J(posted).match(/"(ntc_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1] ?? rows(hub, "notice").find((n) => n.key === key || n.text === text)?.id;
      assert.ok(notice, `the notice was posted: ${J(posted).slice(0, 400)}`);
      await hook({ delay: 1500, fail: 0 });
      await resetSeen();
      const callsBefore = await app.run("window.__pinsHook.calls");
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "needs", notice: ${J(notice)} } })`);
      // The head before the pins' (slow) read has answered: drawn while that read is still under way.
      await app.until("!!document.querySelector('.akn-focus .akv-t')", 5_000);
      await app.until(`window.__pinsHook.calls > ${callsBefore}`, 5_000);
      await sleep(1700);
      assert.equal((await seen()).loading, 0, "a notice known to deliver nothing draws no place");
      await resetSeen();
      cmd(hub, "deliverable.pin", { notice, deliverables: [{ deliverable: w.deliverable }] });
      await app.until(`!!document.querySelector(${J(WAIT)})`, 10_000);
      assert.equal(await app.run(`document.querySelector(${J(WAIT)}).textContent.trim()`), "Loading delivered file");
      const start = `[...document.querySelectorAll(".akn-actions button")].find((b) => /^Start/.test(b.textContent.trim()))`;
      assert.equal(await app.run(`${start}?.disabled`), true, "Start thread waits for the file");
      await shot("notice-loading");
      await app.until(`!!document.querySelector(${J(FILE)})`, 30_000);
      assert.equal(await app.run(`${start}?.disabled`), false, "Start thread once the file is there");
      assert.equal(await app.run("window.__pageId"), pageId, "no reload");

      // A notice whose delivered file cannot be read: it says so, with Try again, and Start thread stays held (and
      // reads as held).
      const key2 = `${key}-fail`;
      const posted2 = cmd(hub, "notice.post", { text: "The Q4 notes are final.", key: key2, ...(w.project ? { project: w.project } : {}), thread: w.thread }, w.thread);
      const failing = J(posted2).match(/"(ntc_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1] ?? rows(hub, "notice").find((n) => n.key === key2)?.id;
      assert.ok(failing, `the second notice was posted: ${J(posted2).slice(0, 400)}`);
      cmd(hub, "deliverable.pin", { notice: failing, deliverables: [{ deliverable: second }] });
      await hook({ delay: 0, fail: 1_000_000 });
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "needs", notice: ${J(failing)} } })`);
      await app.until(`!!document.querySelector(".akn-focus ${FAIL}")`, 20_000);
      assert.match(await app.run(`document.querySelector(".akn-focus ${FAIL}").textContent.trim()`), /^Delivered file unavailable\s*Try again$/);
      const held = await app.run(`(() => { const b = ${start}; return b ? { disabled: b.disabled, opacity: Number(getComputedStyle(b).opacity) } : null; })()`);
      step(`notice failed, start: ${J(held)}`);
      assert.equal(held?.disabled, true, "Start thread held while its file cannot be read");
      assert.ok(held.opacity < 1, `a held Start thread reads as held (${J(held)})`);
      await shot("notice-error");
      await hook({ delay: 0, fail: 0 });
    });

    await t.test("Measured: the label over its table, at every width", async () => {
      const ask = raise(`Measured ${Date.now().toString(36)}`, { figures: [{ label: "p50 latency", value: "182 ms" }, { label: "p95 latency", value: "412 ms", note: "EU relay" }, { label: "Error rate", value: "0.4%" }] });
      await hook({ delay: 0, fail: 0 });
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
      const MEASURE = `(() => {
        const r = [...document.querySelectorAll(".akl-r")].find((x) => x.querySelector(":scope > dt")?.textContent.trim() === "Measured");
        if (!r) return null;
        const dt = r.querySelector(":scope > dt").getBoundingClientRect();
        const box = r.querySelector(":scope > dd > .fg-w").getBoundingClientRect();
        const cell = r.querySelector(".fg-w th, .fg-w td")?.getBoundingClientRect() ?? box;
        const ask = r.closest(".akv-b")?.getBoundingClientRect().width ?? 0;
        return { ask, dtTop: dt.top, dtBottom: dt.bottom, dtLeft: dt.left, boxTop: box.top, boxBottom: box.bottom, boxLeft: box.left, cellTop: cell.top, cellBottom: cell.bottom };
      })()`;
      // Over it, at its left, never overlapping it, however wide the ask is.
      const holds = (m, where) => {
        step(`measured, ${where}: ${J(m)}`);
        assert.ok(m.dtBottom <= m.boxTop + 1, `${where}: the label over the table (${J(m)})`);
        assert.ok(Math.abs(m.dtLeft - m.boxLeft) <= 1, `${where}: at the table's left (${J(m)})`);
      };
      await app.until(`!!(${MEASURE})`, 20_000);
      await sleep(300);
      const wide = await app.run(MEASURE);
      holds(wide, "desktop");
      assert.ok(wide.ask > 620, `the premise: a desktop ask is wide (${J(wide)})`);
      await shot("measured");
      for (const [where, width, height] of [["iPad portrait", 834, 1194], ["iPad landscape", 1194, 834], ["phone", 390, 844]]) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
        await coarse(true);
        await sleep(600);
        await app.until(`!!(${MEASURE})`, 10_000);
        holds(await app.run(MEASURE), where);
        await shot(`measured-${where.replace(/\s+/g, "-").toLowerCase()}`);
      }
      await coarse(false);
      await app.send("Emulation.clearDeviceMetricsOverride", {});
    });

    const errors = app.said.filter((s) => s.level === "error" && !/test: the pins read failed/.test(s.text)).map((s) => s.text.slice(0, 300));
    step(`page errors: ${J(errors)}`);
    assert.deepEqual(errors, [], "the page said no error");
  } finally {
    await app.close();
  }
});
