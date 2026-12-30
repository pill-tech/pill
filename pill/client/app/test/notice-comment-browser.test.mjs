// A comment on a notice as a whole, back to the thread that posted it (waves/active #25900, Part D), end to end in the
// app against a real hub: a notice with words only, in the Inbox's sheet, and one that delivers a file, on Notice Focus
// in its column and Expanded. Comment opens one field; Send posts it to the thread, folds it, and leaves the notice in
// the Inbox; Escape folds the field alone; a send that fails keeps the words. The file's own draft notes are never sent by it.
// A notice from no thread (the member's own, delivering the file) opens on Notice Focus by its link with no Comment and
// Start thread alone. (Only a thread's or a routine's notice is listed in the Inbox, `listedNotice`, and nothing posts one
// as a routine but the record's own tests, so the sheet's no-thread gate stays a source test.)
// A notice posted from another project's thread, about this project's file: what waits goes to the file's own thread
// (the record takes no thread of another project), and the toast names it. Expanded, Dismiss asks; Escape closes the
// question alone, never Expanded.
// There, with a mouse, Send is as tall as Dismiss, Start new thread and Comment beside it, at every density.
// On a phone (390x844, touch): with a draft waiting, the file's one Send stands in the page's foot at first paint, goes
// to the thread that posted the notice (not the file's own thread), and Dismiss asks before leaving it unsent. On a
// phone on its side (844x390, touch) the same one Send is in view at first paint.
// Through a send, Dismiss follows the tray (desktop, tablet, phone): with the read after the send held back it goes at
// once; pressed while the send is out it waits for the hub's answer, and asks when that is a refusal.

import { test } from "node:test";
import assert from "node:assert/strict";
import { statSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const HUB = resolve(here, "../../../target/release/pill-hub");
const canDrive =
  !!process.env.CHROME &&
  (() => {
    try {
      return statSync(HUB).isFile();
    } catch {
      return false;
    }
  })();

/** Types `text` into the field `sel` as a person would (the value set, then an input event). */
const typeIn = (sel, text) =>
  `(() => { const f = document.querySelector(${J(sel)}); if (!f) return false; Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(f, ${J(text)}); f.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;

/** The page at a size of text (1 is 100%) and a density (null: the default), as Appearance sets them on its root. */
const sized = (scale, density) =>
  `(() => { const h = document.documentElement; ${density ? `h.dataset.uDensity = ${J(density)}` : "delete h.dataset.uDensity"}; h.toggleAttribute('data-u-sized', ${scale !== 1}); for (const k of ['--u-scale', '--u-read-scale']) ${scale !== 1} ? h.style.setProperty(k, '${scale}') : h.style.removeProperty(k); return true; })()`;

/** The app on a hub that offers the reply line always there in a notice (`asks_notices_ux_v2`), or on one that does not. */
async function openOn(line, opts) {
  const { openApp } = await import("./browser.mjs");
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: line ? "asks_notices_ux_v2" : "-asks_notices_ux_v2" });
  try {
    return await openApp(opts);
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}

// Through Comment, as a hub that does not offer the reply line has it (the line: test/asks-notices-gate.test.mjs).
test("a comment on a whole notice goes back to the thread that posted it, from the sheet and from Notice Focus", { skip: canDrive ? false : "needs CHROME and a built pill-hub" }, async (t) => {
  const { cmd, rows, hubRead, seedDeliverables } = await import("./deliverables-seed.mjs");
  const app = await openOn(false, { width: 1200, listen: true, signal: t.signal });
  const escape = async () => {
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  };
  try {
    const world = seedDeliverables(app.hub);
    const project = world.project;
    // A notice with words only, its thread's; and one the member posted, from no thread.
    const key = `p0-d-${Date.now().toString(36)}`;
    const posted = (args, by) => {
      const out = cmd(app.hub, "notice.post", { ...args, ...(project ? { project } : {}) }, by);
      return J(out).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.text === args.text)?.id;
    };
    const textOnly = posted({ text: "Weekly numbers are in\n\nRevenue is up 4%.", key, thread: world.thread }, world.thread);
    assert.ok(textOnly, "the notice posted");
    // A draft note on the file: never sent by a comment.
    cmd(app.hub, "deliverable.note_add", { deliverable: world.deliverable, revision: world.head, selector: { kind: "whole" }, body: "A draft that stays.", send: false });
    const draft = () => hubRead(app.hub, "deliverables.notes", { deliverable: world.deliverable }).notes.find((n) => n.body === "A draft that stays.");

    const COMMENT = (scope) => `[...document.querySelectorAll(${J(`${scope} button`)})].find((b) => b.textContent.trim() === 'Comment')`;
    const SEND = (scope) => `[...document.querySelectorAll(${J(`${scope} .nc-box button`)})].find((b) => /^Send/.test(b.textContent.trim()))`;
    // Sent, the words are in the thread: in its transcript once a turn takes them. Sent while the thread's turn for the
    // comment before still streams (the stand-in's reply takes some 20s), they wait in its queue, drawn folded
    // ("Queued 1"), until that turn ends: given 20s from when the hub last held them queued, 90s in all.
    const queuedThere = (words) => ((rows(app.hub, "thread").find((r) => r.id === world.thread)?.queued ?? []).some((q) => String(q?.text ?? "").includes(words)));
    const seenInThread = async (words) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(world.thread)} } })`);
      const shown = `!!document.querySelector('.th')?.textContent.includes(${J(words)})`;
      const end = Date.now() + 90_000;
      for (let since = Date.now(); ; await new Promise((r) => setTimeout(r, 400))) {
        if (await app.run(shown)) return;
        const queued = queuedThere(words);
        if (queued) since = Date.now();
        if (Date.now() - since > 20_000 || Date.now() > end) assert.fail(`not in the thread in time: ${J(words)} (${queued ? "still queued behind its running turn" : "not in its queue"})`);
      }
    };

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!document.querySelector('.akno-face[data-notice=${J(textOnly)}]')`, 30_000);

    // 1. The sheet, a notice its thread posted: Comment opens the field, focused; Escape folds it alone.
    await app.run(`document.querySelector('.akno-face[data-notice=${J(textOnly)}]').click()`);
    await app.until(`!!${COMMENT(".u-sheet.mbi-sheet")}`, 10_000);
    await app.run(`${COMMENT(".u-sheet.mbi-sheet")}.click()`);
    await app.until(`document.activeElement?.classList.contains('nc-input') && document.activeElement.placeholder === 'Add a comment…'`, 5_000);
    await app.run(typeIn(".u-sheet.mbi-sheet .nc-input", "Kept through Escape"));
    await escape();
    await app.until(`!document.querySelector('.nc-box') && !!document.querySelector('.u-sheet.mbi-sheet') && document.activeElement?.textContent.trim() === 'Comment'`, 5_000);

    // A send that fails keeps the words and says why in place (its thread swapped for one not there, on the wire).
    await app.run(`${COMMENT(".u-sheet.mbi-sheet")}.click()`);
    await app.until(`!!document.querySelector('.u-sheet.mbi-sheet .nc-input')`, 5_000);
    assert.equal(await app.run(`document.querySelector('.u-sheet.mbi-sheet .nc-input').value`), "Kept through Escape", "folded, never cleared");
    await app.run(typeIn(".u-sheet.mbi-sheet .nc-input", "Please split by region."));
    await app.run(
      // The page hands its commands to the sync worker (`Worker.postMessage`); the socket is the worker's own.
      `(() => { const real = Worker.prototype.postMessage; window.__ncUnbreak = () => (Worker.prototype.postMessage = real); Worker.prototype.postMessage = function (m, ...rest) { try { const j = JSON.stringify(m); if (j && j.includes('"thread.send"') && j.includes(${J(world.thread)})) m = JSON.parse(j.split(${J(world.thread)}).join('thr_00000000000000000000000000')); } catch {} return real.call(this, m, ...rest); }; return true; })()`,
    );
    await app.run(`${SEND(".u-sheet.mbi-sheet")}.click()`);
    await app.until(`!!document.querySelector('.u-sheet.mbi-sheet .nc-error')`, 15_000);
    assert.equal(await app.run(`document.querySelector('.u-sheet.mbi-sheet .nc-input').value`), "Please split by region.", "the words kept");
    await app.run(`window.__ncUnbreak()`);

    // Sent: the field folds, the toast says so, the notice stays, and the thread has it.
    await app.run(`${SEND(".u-sheet.mbi-sheet")}.click()`);
    await app.until(`!document.querySelector('.nc-box')`, 15_000);
    await app.until(`!!document.body.textContent.includes('Sent to thread')`, 5_000);
    assert.ok(rows(app.hub, "notice").find((n) => n.id === textOnly && !n.past), "the notice stays");
    await seenInThread("Please split by region.");

    // 2. Notice Focus, its column: a comment on the whole notice, the file's draft note untouched.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(world.notice)} } })`);
    await app.until(`!!${COMMENT(".akn-foot .akn-actions")}`, 30_000);
    await app.run(`${COMMENT(".akn-foot .akn-actions")}.click()`);
    await app.until(`!!document.querySelector('.akn-foot .nc-input')`, 5_000);
    await app.run(typeIn(".akn-foot .nc-input", "Looks right for the board pack."));
    await app.run(`${SEND(".akn-foot")}.click()`);
    await app.until(`!document.querySelector('.nc-box')`, 15_000);
    assert.equal(draft()?.batch_state, "draft", "the file's draft note is not sent by a comment");

    // 3. Expanded: Comment in the file's own foot; Escape folds the field, never Expanded.
    await app.until("!!document.querySelector('.akn-focus .dlv-expand')", 15_000);
    await app.run(`document.querySelector('.akn-focus .dlv-expand').click()`);
    await app.until(`!!${COMMENT(".dlv-host-foot")}`, 15_000);
    await app.run(`${COMMENT(".dlv-host-foot")}.click()`);
    await app.until(`!!document.querySelector('.dlv-host-foot .nc-input')`, 5_000);
    await escape();
    await app.until(`!document.querySelector('.nc-box') && !!document.querySelector('.dlv-host-foot')`, 5_000);
    await app.run(`${COMMENT(".dlv-host-foot")}.click()`);
    await app.until(`!!document.querySelector('.dlv-host-foot .nc-input')`, 5_000);
    await app.run(typeIn(".dlv-host-foot .nc-input", "One more from Expanded."));
    await app.run(`${SEND(".dlv-host-foot")}.click()`);
    await app.until(`!document.querySelector('.nc-box') && !!document.querySelector('.dlv-host-foot')`, 15_000);
    assert.equal(draft()?.batch_state, "draft");
    await seenInThread("One more from Expanded.");
    assert.ok(await app.run(`document.querySelector('.th').textContent.includes('Looks right for the board pack.')`));

    // 4. A notice from no thread (the member's own), delivering a file no thread made: no Comment, Start thread alone.
    // (A file a thread made gives Notice Focus that thread to send back to, whoever posted the notice.)
    const { uploadKept, workbook, VERSIONS } = await import("./deliverables-seed.mjs");
    const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
    const att = uploadKept(app.hub, "loose_figures.xlsx", XLSX, workbook(VERSIONS[0]));
    const loose = J(cmd(app.hub, "deliverable.register", { ...(project ? { project } : {}), name: "Loose figures (XLSX)", media_type: XLSX, source: { kind: "artifact", attachment: att } })).match(/del_[0-9A-HJKMNP-TV-Z]{26}/)?.[0];
    assert.ok(loose, "a file no thread made");
    const mine = posted({ text: "The loose figures, for the record", key: `${key}-mine` });
    assert.ok(mine, "the member's notice posted");
    cmd(app.hub, "deliverable.pin", { notice: mine, deliverables: [{ deliverable: loose }] });
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(mine)} } })`);
    await app.until(`[...document.querySelectorAll('.akn-foot .akn-actions button')].some((b) => b.textContent.trim() === 'Start thread') && !!document.querySelector('.akn-focus .dlv')`, 30_000);
    await new Promise((r) => setTimeout(r, 1500));
    assert.equal(await app.run(`[...document.querySelectorAll('.akn-foot .akn-actions button')].map((b) => b.textContent.trim()).join(',')`), "Dismiss,Start thread", "once the file is read, still no thread");
    assert.equal(await app.run(`!!${COMMENT(".akn-foot")}`), false, "no Comment on a notice from no thread");
    assert.equal(await app.run(`[...document.querySelectorAll('.akn-focus button')].some((b) => /^Send updates/.test(b.getAttribute('aria-label') || ''))`), false, "nothing sends back to a thread");

    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("on a phone, Notice Focus's one Send is in view at first paint, goes to the notice's thread, and Dismiss asks first", { skip: canDrive ? false : "needs CHROME and a built pill-hub" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows, hubRead, seedDeliverables } = await import("./deliverables-seed.mjs");
  const [width, height] = [390, 844];
  const app = await openApp({ width, height, listen: true, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] });
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: true });
    const world = seedDeliverables(app.hub);
    const project = world.project;
    // Another thread of the project (a Hive) delivers the worker's file: its notice, the file pinned on it.
    const title = `Hive check-in ${Date.now().toString(36)}`;
    cmd(app.hub, "thread.create", { ...(project ? { project } : { project: null }), title, harness: "claude-code" });
    const hive = rows(app.hub, "thread").find((t) => t.title === title)?.id;
    assert.ok(hive && hive !== world.thread, "a second thread");
    const key = `p0-r-${Date.now().toString(36)}`;
    const out = cmd(app.hub, "notice.post", { text: "The board pack workbook is ready for you.", key, ...(project ? { project } : {}), thread: hive }, hive);
    const notice = J(out).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.key === key)?.id;
    assert.ok(notice, "the Hive's notice posted");
    cmd(app.hub, "deliverable.pin", { notice, deliverables: [{ deliverable: world.deliverable, revision: world.head }] });
    const body = "Split the hiring line by quarter.";
    cmd(app.hub, "deliverable.note_add", { deliverable: world.deliverable, revision: world.head, selector: { kind: "whole" }, body, send: false });
    const note = () => hubRead(app.hub, "deliverables.notes", { deliverable: world.deliverable }).notes.find((n) => n.body === body);

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(notice)} } })`);
    const SEND = `[...document.querySelectorAll('.akn-focus button[aria-label="Send updates to thread"]')].filter((b) => b.offsetParent)`;
    await app.until(`${SEND}.length === 1`, 30_000);
    // First paint: the page at its top, never scrolled; the Send in the page's foot, in view and the topmost thing there.
    await app.run(`(document.scrollingElement && (document.scrollingElement.scrollTop = 0), [...document.querySelectorAll('.akn-focus, .akn-focus *')].forEach((e) => { if (e.scrollTop) e.scrollTop = 0; }), true)`);
    const seen = await app.run(
      `(() => { const b = ${SEND}[0]; const r = b.getBoundingClientRect(); const h = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { foot: !!b.closest('.akn-foot .akn-tray'), top: Math.round(r.top), bottom: Math.round(r.bottom), hit: !!h && (h === b || b.contains(h)) }; })()`,
    );
    assert.ok(seen.foot, `the Send stands in the page's foot: ${J(seen)}`);
    assert.ok(seen.top >= 0 && seen.bottom <= height && seen.hit, `in view at first paint: ${J(seen)}`);
    assert.equal(await app.run(`document.querySelectorAll('.akn-focus .dlv-tray-foot').length`), 1, "one tray, never a second in the file's foot");

    // Dismiss while the draft waits: asked first; Keep stays on the notice.
    const DISMISS = `[...document.querySelectorAll('.akn-foot .akn-actions button')].find((b) => b.textContent.trim() === 'Dismiss')`;
    await app.run(`${DISMISS}.click()`);
    await app.until(`!!document.querySelector('.u-confirm') && document.querySelector('.u-confirm').textContent.includes('Dismiss without sending?')`, 10_000);
    await app.run(`[...document.querySelectorAll('.u-confirm button')].find((b) => b.textContent.trim() === 'Keep').click()`);
    await app.until(`!document.querySelector('.u-confirm') && !!document.querySelector('.akn-focus')`, 10_000);
    // Keep gives the focus back to the Dismiss that asked.
    await app.until(`document.activeElement === ${DISMISS}`, 5_000);
    assert.ok(rows(app.hub, "notice").find((n) => n.id === notice && !n.past), "the notice stays");

    // Sent from the foot: to the thread that posted the notice, never the file's own.
    await app.run(`${SEND}[0].click()`);
    let sent = note();
    for (let i = 0; i < 60 && sent?.batch_state !== "sent"; i++) {
      await new Promise((r) => setTimeout(r, 250));
      sent = note();
    }
    assert.equal(sent?.batch_state, "sent", J(sent));
    assert.equal(sent?.thread, hive, "sent to the notice's thread");
    // Told it is sent: while the app still sends, its button reads "Sending" and Dismiss would ask. Dismiss is the primary
    // once nothing waits.
    await app.until(`${SEND}.length === 0 && !!${DISMISS}?.classList.contains('pri')`, 15_000);
    // Nothing waits now: Dismiss goes at once.
    await app.run(`${DISMISS}.click()`);
    await app.until(`!document.querySelector('.akn-focus')`, 10_000);
    assert.equal(await app.run(`!!document.querySelector('.u-confirm')`), false, "no question with nothing waiting");

    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("on a phone on its side (844x390, touch), Notice Focus's one Send is in view at first paint, and Keep gives Dismiss the focus back", { skip: canDrive ? false : "needs CHROME and a built pill-hub" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows, seedDeliverables } = await import("./deliverables-seed.mjs");
  const [width, height] = [844, 390];
  const app = await openApp({ width, height, listen: true, signal: t.signal });
  try {
    // A phone turned on its side: wider than the phone's 600px, its screen's short side a phone's (`isMobileViewport`).
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] });
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: true, screenWidth: width, screenHeight: height, screenOrientation: { type: "landscapePrimary", angle: 90 } });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
    assert.equal(await app.run(`document.documentElement.dataset.uAt`), "phone", "a phone on its side is a phone");
    const world = seedDeliverables(app.hub);
    const project = world.project;
    const title = `Hive check-in ${Date.now().toString(36)}`;
    cmd(app.hub, "thread.create", { ...(project ? { project } : { project: null }), title, harness: "claude-code" });
    const hive = rows(app.hub, "thread").find((t) => t.title === title)?.id;
    assert.ok(hive, "a second thread");
    const key = `p0-l-${Date.now().toString(36)}`;
    const out = cmd(app.hub, "notice.post", { text: "The board pack workbook is ready for you.", key, ...(project ? { project } : {}), thread: hive }, hive);
    const notice = J(out).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.key === key)?.id;
    assert.ok(notice, "the notice posted");
    cmd(app.hub, "deliverable.pin", { notice, deliverables: [{ deliverable: world.deliverable, revision: world.head }] });
    cmd(app.hub, "deliverable.note_add", { deliverable: world.deliverable, revision: world.head, selector: { kind: "whole" }, body: "Landscape: split the hiring line.", send: false });

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(notice)} } })`);
    const SEND = `[...document.querySelectorAll('.akn-focus button[aria-label="Send updates to thread"]')].filter((b) => b.offsetParent)`;
    await app.until(`${SEND}.length === 1`, 30_000);
    await app.run(`(document.scrollingElement && (document.scrollingElement.scrollTop = 0), [...document.querySelectorAll('.akn-focus, .akn-focus *, .main, .col')].forEach((e) => { if (e.scrollTop) e.scrollTop = 0; }), true)`);
    await new Promise((r) => setTimeout(r, 400));
    const seen = await app.run(
      `(() => { const b = ${SEND}[0]; const r = b.getBoundingClientRect(); const h = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { foot: !!b.closest('.akn-foot .akn-tray'), top: Math.round(r.top), bottom: Math.round(r.bottom), hit: !!h && (h === b || b.contains(h)) }; })()`,
    );
    assert.ok(seen.foot, `the Send stands in the page's foot: ${J(seen)}`);
    assert.ok(seen.top >= 0 && seen.bottom <= height && seen.hit, `in view at first paint: ${J(seen)}`);
    assert.equal(await app.run(`document.querySelectorAll('.akn-focus .dlv-tray-foot').length`), 1, "one tray");

    // Dismiss asks; Keep unmakes the question, and the kit's confirm gives the focus back to the Dismiss that asked.
    const DISMISS = `[...document.querySelectorAll('.akn-foot .akn-actions button')].find((b) => b.textContent.trim() === 'Dismiss')`;
    await app.run(`${DISMISS}.click()`);
    await app.until(`!!document.querySelector('.u-confirm')?.textContent.includes('Dismiss without sending?')`, 10_000);
    await app.run(`[...document.querySelectorAll('.u-confirm button')].find((b) => b.textContent.trim() === 'Keep').click()`);
    await app.until(`!document.querySelector('.u-confirm') && !!document.querySelector('.akn-focus')`, 10_000);
    await app.until(`document.activeElement === ${DISMISS}`, 5_000);
    assert.ok(rows(app.hub, "notice").find((n) => n.id === notice && !n.past), "the notice stays");

    // Dismissed for good: Notice Focus is left, and the confirm unmade on the way never pulls the focus back to it.
    await app.run(`${DISMISS}.click()`);
    await app.until(`!!document.querySelector('.u-confirm')`, 10_000);
    await app.run(`[...document.querySelectorAll('.u-confirm button')].find((b) => b.textContent.trim() === 'Dismiss').click()`);
    await app.until(`!document.querySelector('.akn-focus')`, 10_000);
    await new Promise((r) => setTimeout(r, 600));
    assert.equal(await app.run(`!!document.activeElement?.closest('.akn-focus') || /^Dismiss$/.test(document.activeElement?.textContent?.trim() ?? '')`), false, "no focus pulled to a Dismiss after leaving");

    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("a notice from another project's thread sends to the file's thread, named; Expanded, Escape closes Dismiss's question alone", { skip: canDrive ? false : "needs CHROME and a built pill-hub" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows, hubRead, seedDeliverables } = await import("./deliverables-seed.mjs");
  const app = await openApp({ listen: true, signal: t.signal });
  const escape = async () => {
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  };
  try {
    const world = seedDeliverables(app.hub);
    const project = world.project;
    assert.ok(project, "the file is a project's");
    const stamp = Date.now().toString(36);
    // Another project, and a thread of it that posts about this project's file.
    const made = cmd(app.hub, "project.create", { name: `Other ${stamp}` });
    const other = J(made).match(/prj_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "project").find((p) => p.name === `Other ${stamp}`)?.id;
    assert.ok(other && other !== project, "a second project");
    const title = `Elsewhere ${stamp}`;
    cmd(app.hub, "thread.create", { project: other, title, harness: "claude-code" });
    const elsewhere = rows(app.hub, "thread").find((t) => t.title === title)?.id;
    assert.ok(elsewhere, "the other project's thread");
    const key = `p0-x-${stamp}`;
    const out = cmd(app.hub, "notice.post", { text: "The Q4 budget, from the other side.", key, project, thread: elsewhere }, elsewhere);
    const notice = J(out).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.key?.endsWith(key))?.id;
    assert.ok(notice, "the notice posted");
    cmd(app.hub, "deliverable.pin", { notice, deliverables: [{ deliverable: world.deliverable, revision: world.head }] });
    const body = `From the other side (${stamp})`;
    cmd(app.hub, "deliverable.note_add", { deliverable: world.deliverable, revision: world.head, selector: { kind: "whole" }, body, send: false });
    const note = () => hubRead(app.hub, "deliverables.notes", { deliverable: world.deliverable }).notes.find((n) => n.body === body);
    const fileThread = rows(app.hub, "thread").find((t) => t.id === world.thread)?.title;

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(notice)} } })`);
    const SEND = `[...document.querySelectorAll('.akn-focus button[aria-label="Send updates to thread"]')].filter((b) => b.offsetParent)`;
    await app.until(`${SEND}.length === 1`, 30_000);

    // Expanded: Dismiss asks; the question takes presses (never inert behind the frame); Escape closes it alone.
    await app.until("!!document.querySelector('.akn-focus .dlv-expand')", 15_000);
    await app.run(`document.querySelector('.akn-focus .dlv-expand').click()`);
    await app.until(`!!document.querySelector('.akn-focus .dlv-host-foot.has-tray')`, 15_000);
    // With a mouse, Send is as tall as the notice's buttons in its row, at every density and the largest text offered.
    assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), false, "a mouse, not a finger");
    for (const [scale, density, tall] of [[1, null, 32], [1, "compact", 32], [1.25, null, 33], [1, "comfortable", 36], [1.25, "comfortable", 36]]) {
      await app.run(sized(scale, density));
      const row = await app.run(`(() => { const f = document.querySelector('.akn-focus .dlv-host-foot.has-tray'); return [f.querySelector('.dlv-tray-foot .dlv-btn.is-primary'), ...f.querySelectorAll('.akn-actions .btn')].map((b) => { const r = b.getBoundingClientRect(); return { said: b.textContent.trim(), top: r.top, h: r.height }; }); })()`);
      const at = `${scale * 100}%${density ? `, ${density}` : ""}: ${J(row)}`;
      assert.deepEqual(row.map((b) => b.said), ["Send updates to thread", "Dismiss", "Start new thread", "Comment"], at);
      assert.ok(row.every((b) => Math.abs(b.h - tall) <= 0.5 && Math.abs(b.top - row[0].top) <= 0.5), `each ${tall}px tall, on one line, at ${at}`);
    }
    await app.run(sized(1, null));
    const HOST_DISMISS = `[...document.querySelectorAll('.dlv-host-foot .akn-actions button')].find((b) => b.textContent.trim() === 'Dismiss')`;
    await app.run(`${HOST_DISMISS}.click()`);
    await app.until(`!!document.querySelector('.u-confirm')`, 10_000);
    const live = await app.run(`(() => { const c = document.querySelector('.u-confirm'); const keep = [...c.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Keep'); keep?.focus(); return { inert: !!c.closest('[inert]'), focused: document.activeElement === keep }; })()`);
    assert.deepEqual(live, { inert: false, focused: true }, "the question takes presses over Expanded");
    await escape();
    await app.until(`!document.querySelector('.u-confirm')`, 10_000);
    await new Promise((r) => setTimeout(r, 500));
    assert.ok(await app.run(`!!document.querySelector('.akn-focus .dlv-host-foot') && !!document.querySelector('.akp-file:not([data-placement="panel"])')`), "still Expanded");
    // Escape gives the focus back to the Dismiss that asked, in the Expanded foot.
    await app.until(`document.activeElement === ${HOST_DISMISS}`, 5_000);
    assert.ok(rows(app.hub, "notice").find((n) => n.id === notice && !n.past), "the notice stays");

    // Sent: to the file's own thread, the toast naming it; never refused for a thread of another project.
    await app.run(`${SEND}[0].click()`);
    let sent = note();
    for (let i = 0; i < 60 && sent?.batch_state !== "sent"; i++) {
      await new Promise((r) => setTimeout(r, 250));
      sent = note();
    }
    assert.equal(sent?.batch_state, "sent", J(sent));
    assert.equal(sent?.thread, world.thread, "sent to the file's thread");
    const words = fileThread ? `Sent to ${fileThread}` : "Sent to file's thread";
    await app.until(`document.body.textContent.includes(${J(words)})`, 10_000);
    assert.equal(await app.run(`document.body.textContent.includes('not found')`), false, "no refusal");

    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

// Dismiss follows the file's tray, never the hub's next read (itm_01MAN066YJGYM09FG551K2GBWM). The page's own messages
// to the sync worker are held on the way: the notes' reads, so a send is confirmed while the read after it is still out;
// and the send itself, so Dismiss is pressed while it is on the wire, then let go as it was or refused by the hub.
const HOLD = `(() => {
  const real = Worker.prototype.postMessage;
  const held = [];
  const holding = new Set();
  window.__hold = {
    on: (word) => void holding.add(word),
    count: (word) => held.filter((h) => h.word === word).length,
    // Lets what was held go, each message through \`change\` first.
    off: (word, change = (j) => j) => {
      holding.delete(word);
      for (const h of held.splice(0)) h.word === word ? real.call(h.to, JSON.parse(change(JSON.stringify(h.m))), ...h.rest) : held.push(h);
    },
  };
  Worker.prototype.postMessage = function (m, ...rest) {
    let j = "";
    try { j = JSON.stringify(m) ?? ""; } catch {}
    const word = [...holding].find((w) => j.includes('"' + w + '"'));
    if (word) return void held.push({ word, to: this, m, rest });
    return real.call(this, m, ...rest);
  };
  return true;
})()`;
const DISMISS_DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false },
  { name: "tablet", width: 834, height: 1194, touch: true },
  { name: "phone", width: 390, height: 844, touch: true },
];
for (const d of DISMISS_DEVICES) {
  test(`${d.name}: Dismiss follows the tray through a send: at once when sent, asked about when refused`, { skip: canDrive ? false : "needs CHROME and a built pill-hub" }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { cmd, rows, hubRead, seedDeliverables } = await import("./deliverables-seed.mjs");
    const app = await openApp({ width: d.width, height: d.height, listen: true, signal: t.signal });
    try {
      if (d.touch) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] });
        await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: true });
      }
      const world = seedDeliverables(app.hub);
      const project = world.project;
      const NOTES = "deliverables.notes";
      const BATCH = "deliverable.note_send_batch";
      const TRAY = `document.querySelector('.akn-focus .dlv-tray-foot')`;
      const SEND = `document.querySelector('.akn-focus button[aria-label="Send updates to thread"]')`;
      const DISMISS = `[...document.querySelectorAll('.akn-foot .akn-actions button')].find((b) => b.textContent.trim() === 'Dismiss')`;
      const CONFIRM = `document.querySelector('.u-confirm')`;
      const primary = () => app.run(`${DISMISS}.classList.contains('pri')`);
      const past = (id) => !rows(app.hub, "notice").some((n) => n.id === id && !n.past);
      const batchState = (body) => hubRead(app.hub, "deliverables.notes", { deliverable: world.deliverable }).notes.find((n) => n.body === body)?.batch_state;
      /** A notice of its own with one draft waiting on its file, opened, its tray drawn. */
      const opened = async (what) => {
        const key = `dsr-${what}-${Date.now().toString(36)}`;
        const text = `The budget is ready (${key})`;
        cmd(app.hub, "notice.post", { text, key, ...(project ? { project } : {}), thread: world.thread }, world.thread);
        const id = rows(app.hub, "notice").find((n) => n.text === text)?.id;
        assert.ok(id, "the notice posted");
        cmd(app.hub, "deliverable.pin", { notice: id, deliverables: [{ deliverable: world.deliverable, revision: world.head }] });
        const body = `Draft for ${key}`;
        cmd(app.hub, "deliverable.note_add", { deliverable: world.deliverable, revision: world.head, selector: { kind: "whole" }, body, send: false });
        await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(id)} } }), true)`);
        await app.until(`!!document.querySelector('.akn-focus[data-notice=${J(id)}]') && !!${SEND} && !!${DISMISS}`, 30_000);
        assert.equal(await primary(), false, `${what}: beside the tray's Send, Dismiss steps back`);
        return { id, body };
      };
      await app.run(HOLD);

      // 1. Sent and confirmed, the read after it still out: Dismiss is the primary, and goes with no question.
      const sent = await opened("sent");
      await app.run(`__hold.on(${J(NOTES)})`);
      await app.run(`${SEND}.click()`);
      await app.until(`document.body.textContent.includes('Sent to thread') && !${TRAY}`, 15_000);
      await app.until(`__hold.count(${J(NOTES)}) > 0`, 5_000);
      assert.equal(await primary(), true, "nothing waits: Dismiss is the primary before the notes are read again");
      await app.run(`${DISMISS}.click()`);
      await app.until(`!!${CONFIRM} || !document.querySelector('.akn-focus[data-notice=${J(sent.id)}]')`, 10_000);
      assert.equal(await app.run(`!!${CONFIRM}`), false, "no question about what was sent");
      assert.ok((await app.run(`__hold.count(${J(NOTES)})`)) > 0, "the read was still out");
      await app.run(`__hold.off(${J(NOTES)})`);

      // 2. Pressed while the send is on the wire, which the hub then refuses: Dismiss waits, then asks. Nothing is lost.
      const refused = await opened("refused");
      await app.run(`__hold.on(${J(BATCH)})`);
      await app.run(`${SEND}.click()`);
      await app.until(`!${TRAY} && __hold.count(${J(BATCH)}) > 0`, 10_000);
      assert.equal(await primary(), true, "drawn as sent: Dismiss follows the tray");
      await app.run(`${DISMISS}.click()`);
      await new Promise((r) => setTimeout(r, 500));
      assert.deepEqual(await app.run(`({ here: !!document.querySelector('.akn-focus[data-notice=${J(refused.id)}]'), asked: !!${CONFIRM} })`), { here: true, asked: false }, "neither gone nor asked while the send is out");
      await app.run(`__hold.off(${J(BATCH)}, (j) => j.replace(/dnt_[0-9A-HJKMNP-TV-Z]{26}/g, 'dnt_00000000000000000000000000'))`);
      await app.until(`${CONFIRM}?.textContent.includes('Dismiss without sending?')`, 15_000);
      assert.equal(past(refused.id), false, "not dismissed");
      assert.equal(batchState(refused.body), "draft", "the refused note is still a draft");
      await app.run(`[...${CONFIRM}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Keep').click()`);
      await app.until(`!${CONFIRM} && !!${TRAY}`, 10_000);
      assert.equal(await primary(), false, "the draft is back in the tray: Dismiss steps back again");

      // 3. Pressed with Send, the tray still there (Send reads Sending), and the hub takes it: Dismiss goes once it has,
      // with no question.
      await app.run(`__hold.on(${J(BATCH)})`);
      await app.until(`!!${SEND}`, 10_000);
      assert.equal(await app.run(`(${SEND}.click(), ${DISMISS}.click(), !!${TRAY})`), true, "the tray had not gone yet");
      await app.until(`!${TRAY} && __hold.count(${J(BATCH)}) > 0`, 10_000);
      assert.equal(await app.run(`!!${CONFIRM}`), false, "not asked while the send is out");
      await app.run(`__hold.off(${J(BATCH)})`);
      await app.until(`!!${CONFIRM} || !document.querySelector('.akn-focus[data-notice=${J(refused.id)}]')`, 15_000);
      assert.equal(await app.run(`!!${CONFIRM}`), false, "no question once it was sent");
      assert.equal(batchState(refused.body), "sent", "sent before the notice went");

      const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

// Another notice arriving while a comment is typed on the open one (itm_01MAFC1M08XW22YTQH21RJPXGB): the notices list
// syncs, the open notice's row is read again, and its sheet must keep the field open with the words as typed. The
// comment is reset only when the notice open changes: closed and another opened, its Comment starts empty. Solid 2
// effects never compare what their compute returns, so the reset is keyed on a memo of the notice's id
// (`NoticeDetailSheet`). On the desktop's Inbox (`NeedsYou`, 1200x900, a mouse) and the phone's (`MobileInbox`,
// 390x844, a finger); the tablet draws `NeedsYou`'s same sheet. From 1240 the notice opens beside the list instead
// (`NoticeView` in the reading pane, `shell/inboxSplit.ts`): held there too, at 1440x900. The same for the reply line
// always there, where the hub offers it: nothing opens it, and Escape leaves it with its words.
const SYNC_DEVICES = [
  { name: "desktop", width: 1200, height: 900, touch: false },
  { name: "reading pane", width: 1440, height: 900, touch: false, pane: true },
  { name: "phone", width: 390, height: 844, touch: true },
];
for (const d of SYNC_DEVICES.flatMap((d) => [d, { ...d, line: true }])) {
  test(`${d.name}${d.line ? ", the reply line" : ""}: another notice syncing in never wipes the comment typed on the open notice; another notice opened starts empty`, { skip: canDrive ? false : "needs CHROME and a built pill-hub" }, async (t) => {
    const { cmd, rows } = await import("./deliverables-seed.mjs");
    const app = await openOn(!!d.line, { width: d.width, height: d.height, listen: true, signal: t.signal });
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
    const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;
    try {
      if (d.touch) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
        await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: true });
      }
      const tag = Date.now().toString(36);
      const name = `Comment sync ${d.name} ${tag}`;
      const project = made(cmd(app.hub, "project.create", { name })) ?? rows(app.hub, "project").find((x) => x.name === name)?.id;
      assert.ok(project, "project made");
      const title = `Comment sync thread ${tag}`;
      const thread = made(cmd(app.hub, "thread.create", { project, title, harness: "claude-code" })) ?? rows(app.hub, "thread").find((x) => x.title === title)?.id;
      assert.ok(thread, "thread made");
      const post = (text, key) => {
        cmd(app.hub, "notice.post", { project, thread, text, key }, thread);
        const n = rows(app.hub, "notice").find((x) => x.text === text);
        assert.ok(n, `${key} posted`);
        return n.id;
      };
      const firstTitle = `Quarterly plan drafted ${tag}`;
      const first = post(`${firstTitle}\n\nThe plan is in the shared folder.`, `ncs-a-${tag}`);

      const phone = d.name === "phone";
      const face = (id) => (phone ? `document.querySelector('.main.mbi li.mbi-no[data-notice-id=${J(id)}] > .mbi-face')` : `document.querySelector('.main.akn li.akno[data-notice-id=${J(id)}] > .akno-face')`);
      // What the notice opens in: its sheet, or the pane beside the list.
      const SHEET = d.pane ? ".app.ib-on > .main.akv.akn-focus" : ".u-sheet.mbi-sheet";
      const HEAD = d.pane ? ".akv-h .akv-t" : ".u-sheet-h";
      const COMMENT = `[...document.querySelectorAll(${J(`${SHEET} ${d.pane ? ".akn-foot" : ".u-sheet-f"} button`)})].find((b) => b.textContent.trim() === 'Comment')`;
      const INPUT = `${SHEET} .${d.line ? "nc-lt" : "nc-input"}`;
      const state = `(() => { const s = document.querySelector(${J(SHEET)}); const f = s?.querySelector('.nc-input, .nc-lt'); return { sheet: !!s, head: s?.querySelector(${J(HEAD)})?.textContent.trim() ?? null, box: !!s?.querySelector('.nc-box'), value: f ? f.value : null, focused: !!f && document.activeElement === f }; })()`;

      await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "needs" } }), true)`);
      if (phone) {
        await app.until(`!!document.querySelector('.main.mbi #mbi-tab-notices')`, 20_000);
        await app.run(`(document.querySelector('.main.mbi #mbi-tab-notices').click(), true)`);
      }
      await app.until(`!!${face(first)}`, 30_000);

      // The first notice open, its Comment pressed or its line taken, words typed.
      const FIELD = d.line ? `document.querySelector(${J(INPUT)})` : COMMENT;
      const write = async () => {
        await app.run(d.line ? `(${FIELD}.focus(), true)` : `(${FIELD}.click(), true)`);
        await app.until(`document.activeElement?.matches(${J(INPUT)})`, 5_000);
      };
      await app.run(`${face(first)}.click()`);
      await app.until(`!!${FIELD}`, 10_000);
      if (d.line) assert.equal(await app.run(`!!${COMMENT}`), false, "no Comment beside the line");
      if (d.pane) assert.equal(await app.run(`!!document.querySelector('.app.ib-on > .main.akn') && !document.querySelector('.u-sheet.mbi-sheet')`), true, "beside the list, no sheet");
      await write();
      const words = "Please add the hiring line by quarter";
      assert.ok(await app.run(typeIn(INPUT, words)), "typed");
      assert.equal(await app.run(`document.querySelector(${J(INPUT)}).value`), words);

      // Another notice posted from the hub: it syncs into the list under the sheet, or beside the pane.
      const second = post(`Backups finished ${tag}\n\nNothing else to do.`, `ncs-b-${tag}`);
      await app.until(`!!${face(second)}`, 30_000);
      // A beat for anything the sync set running to settle.
      await sleep(800);
      const kept = await app.run(state);
      assert.ok(kept.sheet && kept.head?.includes(firstTitle), `it stays open on the first notice: ${J(kept)}`);
      assert.ok(kept.box, `the comment field stays open: ${J(kept)}`);
      assert.equal(kept.value, words, `the words typed are kept: ${J(kept)}`);
      assert.ok(kept.focused, `the field keeps the focus: ${J(kept)}`);

      // Closed (the field folded or left by Escape, then the sheet or the pane) and the second notice opened: its Comment starts empty.
      await app.run(`(document.querySelector(${J(INPUT)}).focus(), true)`);
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
      await app.until(`${d.line ? `document.activeElement !== ${FIELD}` : `!document.querySelector('.nc-box')`} && !!document.querySelector(${J(SHEET)})`, 5_000);
      if (d.line) assert.equal(await app.run(`${FIELD}.value`), words, "left, never emptied");
      await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true`);
      await app.until(`!document.querySelector(${J(SHEET)})`, 5_000);
      await sleep(300);
      await app.run(`${face(second)}.click()`);
      await app.until(`!!${FIELD} && document.querySelector(${J(`${SHEET} ${HEAD}`)})?.textContent.includes(${J(`Backups finished ${tag}`)})`, 10_000);
      await write();
      assert.equal(await app.run(`document.querySelector(${J(INPUT)}).value`), "", "another notice's Comment starts empty");

      const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}
