// Connecting and syncing, said on screen (`shell/InitialSync.tsx`, `shell/hub.ts`), against a real hub: a newly
// paired device's first sync covers the app in the sign-in page's frame until its first screen has come, then goes
// away for good; the rest of a sync goes on behind the app in the chrome it has (waves/active #19262, `header_chrome`):
// one 2px hairline (the window's top edge on a desktop; the foot of the screen's own header on a phone), calm words
// in the header (`Syncing 64%`) where no health mark says them, and offline one bar under the header with "Try again",
// never a strip in the column nor a floating pill; the health mark says connecting and syncing in calm words, never a
// fault's; and "Set up Pill" waits for the first screen. Every state is put up by hand (`__pill.showSync`), on a
// desktop and a phone, Dark and Light, with reduced motion too.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { seedTextDeliverable } from "./deliverables-seed.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());

const step = (what) => console.log(`step: ${what}`);
/** Notes, from a page's first moment, whether the first sync's screen or "Set up Pill" was ever in it. */
const OBSERVE = "new MutationObserver(() => { if (document.querySelector('.isg')) window.__sawGate = true; if (document.querySelector('.gs')) window.__sawSetup = true; }).observe(document, { subtree: true, childList: true });";
const show = (app, p) => app.run(`window.__pill.showSync(${JSON.stringify(p)}).then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Every colour the elements matching `sel` paint (text, background, border), as `rgb(…)` strings. */
const paints = (app, sel) =>
  app.run(`[...document.querySelectorAll(${JSON.stringify(sel)})].flatMap((e) => { const c = getComputedStyle(e); return [c.color, c.backgroundColor, c.borderTopColor]; })`);

/** Orange: a hue between 15 and 45 degrees, saturated and not near-grey. */
const orange = (rgb) => {
  const m = rgb.match(/rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?/);
  if (!m || (m[4] !== undefined && Number(m[4]) === 0)) return false;
  const [r, g, b] = [m[1], m[2], m[3]].map((v) => Number(v) / 255);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  if (max - min < 0.25 || max !== r) return false;
  const h = (60 * ((g - b) / (max - min)) + 360) % 360;
  return h >= 15 && h <= 45;
};

async function noOrange(app, sel, what) {
  const all = await paints(app, sel);
  assert.deepEqual(all.filter(orange), [], `${what}: orange painted`);
}

/** What the sync shows behind the app: every hairline, the words and offline bars drawn, and the old strip and pill. */
const CHROME = `(() => {
  const shown = (e) => e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
  const box = (e) => { const r = e.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right), width: Math.round(r.width), height: Math.round(r.height) }; };
  const head = (e) => e.closest("header") ?? e.previousElementSibling;
  const st = [...document.querySelectorAll(".sy-st")].filter(shown);
  const off = [...document.querySelectorAll(".sy-off")].filter(shown);
  return {
    bars: [...document.querySelectorAll(".syb")].map((b) => ({ ...box(b), position: getComputedStyle(b).position, pe: getComputedStyle(b).pointerEvents })),
    old: document.querySelectorAll(".csy, .syp").length,
    tracks: [...document.querySelectorAll("[role=progressbar], .syb")].filter(shown).length,
    words: st.map((e) => ({ text: e.textContent, live: e.querySelector("[role=status]")?.getAttribute("aria-live"), word: e.querySelector("[role=status]")?.textContent, box: box(e), head: head(e)?.className, headBox: head(e) && box(head(e)) })),
    off: off.map((e) => ({ text: e.querySelector("[role=status]")?.textContent, live: e.querySelector("[role=status]")?.getAttribute("aria-live"), fixed: e.classList.contains("sy-fix"), box: box(e), head: head(e)?.className, headBox: head(e) && box(head(e)), btn: [...e.querySelectorAll("button")].map((b) => [b.textContent.trim(), Math.round(b.getBoundingClientRect().height), Math.round(b.getBoundingClientRect().right)]) })),
    wide: document.documentElement.scrollWidth <= innerWidth,
  };
})()`;
/** Whether any of the header's controls or its title is under `box`. */
const covers = (app, box, scope) =>
  app.run(`[...document.querySelectorAll(${JSON.stringify(`${scope} button, ${scope} h1, ${scope} a, ${scope} [role=button]`)})].filter((e) => { const b = e.getBoundingClientRect(); const r = ${JSON.stringify(box)}; return b.width > 0 && !e.closest('.sy-st, .sy-off') && b.left < r.right - 1 && b.right > r.left + 1 && b.top < r.bottom - 1 && b.bottom > r.top + 1; }).map((e) => e.getAttribute('aria-label') || e.textContent.trim().slice(0, 24))`);
/** Pieces put into a thread as its window comes (`window.__inject[thread]`), as subagent-cards.test.mjs does. */
const INJECT = `(() => {
  if (window.__inject) return true;
  const p = __pill.the();
  const inject = (window.__inject = {});
  const add = (w) => (w && inject[w.thread] ? { ...w, pieces: [...w.pieces, ...inject[w.thread]] } : w);
  const thread = p.thread.bind(p); p.thread = (t) => add(thread(t));
  const watchThread = p.watchThread.bind(p); p.watchThread = (t, fn, l) => watchThread(t, (w) => fn(add(w)), l);
  return true;
})()`;
/** Folds the desktop's sidebar away or brings it back (Cmd or Ctrl with a backslash). */
async function foldSidebar(app, off) {
  for (const mod of [{ metaKey: true }, { ctrlKey: true }]) {
    if ((await app.run(`document.querySelector('.scr.app').classList.contains('sb-off')`)) === off) return;
    await app.run(`(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', bubbles: true, ...${JSON.stringify(mod)} })), true)`);
    await sleep(350);
  }
  assert.equal(await app.run(`document.querySelector('.scr.app').classList.contains('sb-off')`), off, "the sidebar did not fold");
}

for (const mode of ["ink", "paper"]) {
  test(`the first sync's screen and the sync behind the app, at a desktop's width (${mode})`, async (t) => {
    const app = await openApp({ width: 1440, height: 900, restartable: true, signal: t.signal });
    try {
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
      step("a real first sync on an empty copy: the screen mounts, then goes once the first screen came");
      // Loaded again from nothing (the device's copy deleted), watched from the page's first moment.
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: OBSERVE });
      await app.send("Page.navigate", { url: "about:blank" });
      await app.send("Storage.clearDataForOrigin", { origin: `http://127.0.0.1:${app.port}`, storageTypes: "indexeddb" });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
      await app.until(`!document.querySelector('.isg') && __pill.the().status.first`, 30_000);
      assert.equal(await app.run(`window.__sawGate === true`), true, "the first sync's screen never mounted on an empty copy");
      await app.until(`__pill.the().status.caughtUp`, 30_000);
      assert.equal(await app.run(`window.__sawSetup === true`), false, "Set up Pill flashed over a workspace with threads");
      assert.equal(await app.run(`getComputedStyle(document.querySelector('.scr.app')).visibility`), "visible");
      assert.equal(await app.run(`document.querySelector('.scr.app').hasAttribute('inert')`), false);

      step("a device holding a copy: loaded again, the first sync's screen never shows");
      await app.until(`__pill.the().status.caughtUp`, 30_000);
      // The copy is kept on the device a moment after it caught up (`saveSoon`).
      await new Promise((r) => setTimeout(r, 2_500));
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp`, 30_000);
      assert.equal(await app.run(`window.__sawGate === true`), false, "a returning device was held up");
      assert.equal(await app.run(`document.querySelector('.scr.app').dataset.mode`), mode);

      step("the hub goes and comes back: the catch-up after the welcome never covers the app");
      // The device keeps the health row it had before the hub went, and a redial can catch up before the new hub has
      // worked one out; only a row the hub worked out after it came back says how the fleet stands now.
      const t0 = Date.now();
      await app.restartHub();
      await app.until(`__pill.the().status.line === 'open' && __pill.the().status.caughtUp`, 30_000);
      // The demo starts its Studio server again only once the hub is back (demo/run.mjs); until it dials in, no node
      // that is up carries a harness, so the mark says the first by name ("Antigravity not working") before the Home
      // server it means to show. The health mark's step below checks the stand-in fleet as it settles: only Home away.
      await app
        .until(
          `(() => { const h = __pill.the().health(); return !!h && h.at >= ${t0} && (h.places ?? []).some((p) => p.kind === 'node' && p.name === 'Studio server' && p.up) && (h.harnesses ?? []).every((x) => x.working); })()`,
          30_000,
        )
        .catch(async () => assert.fail(`the fleet did not settle after the hub came back: ${await app.run(`JSON.stringify(__pill.the().health())`)}`));
      assert.equal(await app.run(`window.__sawGate === true`), false, "a reconnect brought the first sync's screen back");
      assert.equal(await app.run(`window.__sawSetup === true`), false, "a reconnect flashed Set up Pill");

      step("connecting: the frame of the sign-in page, a quiet sweep, the app hidden under it");
      await show(app, { phase: "connecting" });
      assert.equal(await app.run(`document.querySelector('.isg h1').textContent`), "Connecting");
      assert.ok(await app.run(`!!document.querySelector('.isg .gth .wmk')`), "the lockup in its corner");
      assert.equal(await app.run(`getComputedStyle(document.querySelector('.scr.app')).visibility`), "hidden", "the app shows through");
      assert.ok(await app.run(`!!document.querySelector('.col')`), "the app was taken down under it");
      assert.deepEqual(
        await app.run(`(() => { const g = document.querySelector('.bd > .isg'); const r = g.getBoundingClientRect(); return [getComputedStyle(g).position, r.top, r.left, Math.round(r.width) === innerWidth, Math.round(r.height) === innerHeight]; })()`),
        ["fixed", 0, 0, true, true],
        "the screen covers the window, fixed",
      );
      assert.deepEqual(await app.run(`(() => { const a = document.querySelector('.scr.app'); return [a.hasAttribute('inert'), a.getAttribute('aria-hidden')]; })()`), [true, "true"], "the app under it is out of reach");
      // Nor does a shortcut reach it: Cmd+K opens no search behind the screen.
      await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true, bubbles: true })); true`);
      await new Promise((r) => setTimeout(r, 200));
      assert.equal(await app.run(`!!document.querySelector('.pal, .srp')`), false, "Search opened under the first sync's screen");
      assert.deepEqual(await app.run(`(() => { const s = document.querySelector('.isg [role=status]'); return [s.getAttribute('aria-live'), s.textContent]; })()`), ["polite", "Connecting"]);
      assert.deepEqual(
        await app.run(`(() => { const b = document.querySelector('.isg [role=progressbar]'); return [b.hasAttribute('aria-valuenow'), b.querySelector('.sytf').classList.contains('ind'), Math.round(b.getBoundingClientRect().height)]; })()`),
        [false, true, 3],
        "no number while how much is not known, a sweep, a 3px hairline",
      );
      // One heading on screen: the app's under it is hidden from a reader too.
      assert.equal(await app.run(`[...document.querySelectorAll('h1')].filter((h) => h.checkVisibility({ visibilityProperty: true })).length`), 1);
      await noOrange(app, ".isg, .isg *:not(.wmk):not(.wmk *)", "connecting");

      step("through pill.link, then slow");
      await show(app, { phase: "connecting", viaRelay: true });
      assert.equal(await app.run(`document.querySelector('.isgd').textContent`), "Via pill.link");
      await show(app, { phase: "connecting", viaRelay: true, slow: true });
      assert.equal(await app.run(`document.querySelector('.isgd').textContent`), "Taking longer than usual");

      step("syncing: how far, in numbers and on the track");
      await show(app, { phase: "core", rows: 1420, totalRows: 10175 });
      assert.equal(await app.run(`document.querySelector('.isg h1').textContent`), "Syncing workspace");
      assert.equal(await app.run(`document.querySelector('.isgd').textContent`), "1,420 of 10,175 synced");
      assert.ok(await app.run(`document.querySelector('.isgd').classList.contains('num')`));
      assert.deepEqual(
        await app.run(`(() => { const b = document.querySelector('.isg [role=progressbar]'); return [b.getAttribute('aria-valuemin'), b.getAttribute('aria-valuemax'), b.getAttribute('aria-valuenow')]; })()`),
        ["0", "100", "13"],
      );
      await show(app, { phase: "first", rows: 5000, totalRows: 10175 });
      assert.equal(await app.run(`document.querySelector('.isg h1').textContent`), "Syncing threads");

      step("can't reach the hub: Try again, 44px tall; no Sign in again in the hub's own window");
      await show(app, { phase: "offline" });
      assert.equal(await app.run(`document.querySelector('.isg h1').textContent`), "Can't reach your Pill");
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.isgb .btn')].map((b) => [b.textContent.trim(), b.getBoundingClientRect().height >= 44])`), [["Try again", true]]);
      // As a web page draws it (not the hub's own window): Sign in again beside it, as tall.
      await show(app, { phase: "offline", web: true });
      assert.deepEqual(
        await app.run(`[...document.querySelectorAll('.isgb .btn')].map((b) => [b.textContent.trim(), b.getBoundingClientRect().height >= 44])`),
        [["Try again", true], ["Sign in again", true]],
      );
      assert.equal(await app.run(`(() => { const [a, b] = document.querySelectorAll('.isgb .btn'); return Math.round(a.getBoundingClientRect().top) === Math.round(b.getBoundingClientRect().top); })()`), true, "side by side");

      assert.equal(await app.run(`!!document.querySelector('.isg [role=progressbar]')`), false);
      await noOrange(app, ".isg, .isg *:not(.wmk):not(.wmk *)", "offline");

      step("the hub updating: said so, nothing offered that would forget the pairing");
      await show(app, { phase: "offline", web: true, updating: true });
      assert.equal(await app.run(`document.querySelector('.isg h1').textContent`), "Updating Pill");
      assert.equal(await app.run(`document.querySelectorAll('.isgb .btn').length`), 0);
      assert.equal(await app.run(`/Can't reach|Sign in again/.test(document.querySelector('.isg').innerText)`), false);

      step("the rest behind the app: one hairline at the top edge that takes no room and no pointer, no strip, no pill, calm words by the health mark");
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await show(app, { phase: "history", rows: 6512, totalRows: 10175 });
      assert.equal(await app.run(`!!document.querySelector('.isg')`), false);
      assert.equal(await app.run(`getComputedStyle(document.querySelector('.scr.app')).visibility`), "visible");
      await sleep(300);
      let c = await app.run(CHROME);
      assert.equal(c.bars.length, 1, "one hairline");
      assert.deepEqual([c.bars[0].position, c.bars[0].pe, c.bars[0].top, c.bars[0].height, c.bars[0].width], ["fixed", "none", 0, 2, 1440]);
      assert.equal(c.tracks, 1, "one progress bar on screen");
      assert.equal(c.old, 0, "no strip in the column, no floating pill");
      // The sidebar's health mark is one icon (its words in its title): the pane's header says the sync, once, whether the
      // hub is well or not (Hive's ruling on Review 1's P2-1; #38702).
      assert.equal(c.words.length, 1, `the words once, in the pane's header: ${JSON.stringify(c.words)}`);
      assert.equal(c.words[0].text, "Syncing 64%");
      assert.notEqual(c.words[0].head, "sh", "never in the sidebar's header");
      // The hub was started again above: for its first 15 s a machine that has not come back is reconnecting, no fault
      // (`STARTUP_GRACE_MS`, crates/hub/src/health.rs). Only once that is over is the Home server said to be away.
      await app
        .until(`(__pill.the().health()?.places ?? []).some((p) => p.kind === 'node' && p.name === 'Home server' && !p.up && !p.reconnecting)`, 30_000)
        .catch(async () => assert.fail(`the Home server was never said to be away: ${await app.run(`JSON.stringify(__pill.the().health())`)}`));
      // Syncing, the line is open: the hub's health row says, and a real fault in it is never hidden behind "Syncing".
      const mark = await app.run(`(() => { const m = document.querySelector('.sft .hm'); return [m.classList.contains('sync'), m.classList.contains('bad'), m.title, m.getAttribute('aria-label')]; })()`);
      // This hub's stand-in fleet keeps a machine away (demo/run.mjs): its fault stays in the mark's title. A well hub's
      // mark's title says "Syncing 64%" (the bare workspace's test below).
      assert.equal(await app.run(`__pill.the().health()?.well`), false, "the stand-in fleet's machine away is what this step checks");
      assert.deepEqual(mark, [false, true, "Home server offline", "Health: Home server offline"]);
      await noOrange(app, ".syb, .syb *, .sft .hm, .sft .hm *", "behind the app");

      step("the sidebar put away: the words in the pane's header, once, gone again as it comes back");
      await foldSidebar(app, true);
      c = await app.until(`(() => { const c = ${CHROME}; return c.words.length ? c : null; })()`, 5_000);
      assert.equal(c.words.length, 1, JSON.stringify(c.words));
      assert.deepEqual([c.words[0].text, c.words[0].word, c.words[0].live], ["Syncing 64%", "Syncing", "polite"]);
      assert.ok(c.words[0].box.right <= c.words[0].headBox.right && c.words[0].box.left >= c.words[0].headBox.left, JSON.stringify(c.words[0]));
      assert.deepEqual(await covers(app, c.words[0].box, ".scr.app header"), [], "the words over the header's controls");
      assert.equal(c.bars.length, 1);
      assert.equal(c.bars[0].top, 0);
      await noOrange(app, ".sy-st, .sy-st *", "the words");
      assert.equal(await app.run(`/[·•]/.test([...document.querySelectorAll('.sy-st')].map((e) => e.textContent).join(' '))`), false);
      await show(app, { phase: "reconnecting", initial: false });
      await sleep(300);
      assert.deepEqual((await app.run(CHROME)).words.map((w) => w.text), ["Reconnecting"]);

      step("offline: one bar under the pane's header with Try again, in its flow; nothing else said");
      await show(app, { phase: "offline", initial: false });
      c = await app.until(`(() => { const c = ${CHROME}; return c.off.length ? c : null; })()`, 5_000);
      assert.equal(c.off.length, 1, JSON.stringify(c.off));
      assert.equal(c.off[0].text, "Offline");
      assert.equal(c.off[0].live, "polite");
      assert.equal(c.off[0].btn.length, 1);
      assert.equal(c.off[0].btn[0][0], "Try again");
      assert.ok(c.off[0].btn[0][1] >= 32, JSON.stringify(c.off[0]));
      assert.ok(Math.abs(c.off[0].box.top - c.off[0].headBox.bottom) <= 1, `right under its header: ${JSON.stringify(c.off[0])}`);
      assert.ok(c.off[0].box.left >= c.off[0].headBox.left - 1 && c.off[0].box.right <= c.off[0].headBox.right + 1, `within the pane: ${JSON.stringify(c.off[0])}`);
      assert.deepEqual(c.words, []);
      assert.equal(c.bars.length, 0);
      await noOrange(app, ".sy-off, .sy-off *", "offline");
      await foldSidebar(app, false);
      c = await app.until(`(() => { const c = ${CHROME}; return c.off.length ? c : null; })()`, 5_000);
      assert.equal(c.off.length, 1, "offline with the sidebar open too");
      await show(app, { phase: "history", rows: 6512, totalRows: 10175 });
      await sleep(300);
      assert.deepEqual((await app.run(CHROME)).off, []);

      step("how much not known: Syncing alone, and the hairline's quiet sweep");
      await show(app, { phase: "history", initial: false, rows: 4200, totalRows: null });
      await sleep(300);
      c = await app.run(CHROME);
      assert.deepEqual(c.words.map((w) => w.text), ["Syncing"]);
      assert.equal(await app.run(`!!document.querySelector('.syb .sytf.ind')`), true, "the sweep");

      step("a modal over the page (the Search palette's veil) leaves the offline bar in the page's flow, under the veil");
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await show(app, { phase: "offline", initial: false });
      const flow = `(() => { const shown = (e) => e.getClientRects().length > 0 && e.checkVisibility(); const off = [...document.querySelectorAll('.sy-off')].filter(shown); return off.map((e) => ({ fixed: e.classList.contains('sy-fix'), top: Math.round(e.getBoundingClientRect().top) })); })()`;
      const before = await app.until(`(() => { const o = ${flow}; return o.length === 1 ? o : null; })()`, 5_000);
      assert.equal(before[0].fixed, false, "in flow before the palette");
      await app.run(`(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true, bubbles: true })), true)`);
      const opened = await app.until(`!!document.querySelector('.pal')`, 3_000).then(() => true, async () => (await app.run(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true })), true)`), app.until(`!!document.querySelector('.pal')`, 3_000).then(() => true, () => false)));
      assert.ok(opened, "the Search palette opened");
      await sleep(500);
      const under = await app.run(flow);
      assert.deepEqual(under, before, `the bar stays where it was, in flow, under the palette: ${JSON.stringify(under)}`);
      await app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
      await app.until(`!document.querySelector('.pal')`, 5_000).catch(() => {});

      step("Try again asks the line to come back");
      await show(app, { phase: "offline", initial: false });
      await app.until(`(() => { const c = ${CHROME}; return c.off.length === 1; })()`, 5_000);
      await app.run(`(() => { window.__tried = 0; const p = __pill.the(); const o = p.online; p.online = function () { window.__tried++; return typeof o === 'function' ? o.apply(this, arguments) : undefined; }; window.addEventListener('online', () => window.__tried++, { once: true }); return true; })()`);
      await app.run(`[...document.querySelectorAll('.sy-off')].find((e) => e.getClientRects().length > 0).querySelector('button').click()`);
      assert.ok((await app.run(`window.__tried`)) >= 1, "Try again reached the line");

      step("a screen with no slot of its own: the bar under its own header, kept to its pane, never over the sidebar");
      let tried = 0;
      // The board is a project's (App draws it only with one), the Assistant Home's.
      const boardProject = await app.run(`__pill.the().list({ kind: "project", limit: 1 })?.[0] ?? null`);
      assert.ok(boardProject, "a project for its board");
      for (const [screen, head, project] of [[{ kind: "board" }, ".ab-bar", boardProject], [{ kind: "assistant" }, ".amh", null]]) {
        await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: ${JSON.stringify(screen)} })`);
        const there = await app.until(`[...document.querySelectorAll(${JSON.stringify(`.scr.app ${head}`)})].some((e) => e.checkVisibility())`, 8_000).then(() => true, () => false);
        if (!there) continue;
        tried++;
        await sleep(500);
        const got = await app.run(`(() => { const shown = (e) => e.getClientRects().length > 0 && e.checkVisibility(); const off = [...document.querySelectorAll('.sy-off')].filter(shown); const h = [...document.querySelectorAll(${JSON.stringify(`.scr.app ${head}`)})].find(shown).getBoundingClientRect(); const col = document.querySelector('.scr.app > .col')?.getBoundingClientRect(); const sh = document.querySelector('.scr.app > .sh')?.getBoundingClientRect(); return { n: off.length, boxes: off.map((e) => { const r = e.getBoundingClientRect(); return { top: Math.round(r.top), left: Math.round(r.left), right: Math.round(r.right), fixed: e.classList.contains('sy-fix') }; }), head: { top: Math.round(h.top), bottom: Math.round(h.bottom), left: Math.round(h.left), right: Math.round(h.right) }, colRight: col ? Math.round(col.right) : 0, shBottom: sh ? Math.round(sh.bottom) : 0 }; })()`);
        assert.equal(got.n, 1, `${head}: one offline bar: ${JSON.stringify(got)}`);
        const b = got.boxes[0];
        assert.ok(Math.abs(b.top - got.head.bottom) <= 1, `${head}: right under its header: ${JSON.stringify(got)}`);
        assert.ok(b.left >= got.head.left - 1 && b.right <= got.head.right + 1, `${head}: within its pane: ${JSON.stringify(got)}`);
        assert.ok(b.left >= got.colRight - 1, `${head}: never over the sidebar: ${JSON.stringify(got)}`);
      }
      assert.equal(tried, 2, "the board and the Assistant both opened");
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await show(app, { phase: "history", rows: 6512, totalRows: 10175 });
      await sleep(300);

      step("the Health panel's Hub row: the honest word, and how far under it");
      await show(app, { phase: "history", rows: 6512, totalRows: 10175, viaRelay: true });
      await app.run(`document.querySelector('.sft .hm').click()`);
      await app.until(`!!document.querySelector('.hp [aria-label=Hub] .hl')`);
      assert.deepEqual(
        await app.run(`(() => { const r = document.querySelector('.hp [aria-label=Hub] .hl'); return [r.classList.contains('bad'), r.querySelector('.v').textContent, [...r.querySelectorAll('.hsy')].map((x) => x.textContent)]; })()`),
        [false, "Syncing", ["6,512 of 10,175 synced", "Via pill.link"]],
      );
      await app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
      await app.until(`!document.querySelector('.hp .hs')`);

      step("reconnecting: well, said calmly; offline is the fault it is");
      await show(app, { phase: "reconnecting", initial: false });
      assert.deepEqual(await app.run(`(() => { const m = document.querySelector('.sft .hm'); return [m.classList.contains('sync'), m.classList.contains('bad'), m.title]; })()`), [true, false, "Reconnecting"]);
      await show(app, { phase: "offline", initial: false });
      assert.deepEqual(await app.run(`(() => { const m = document.querySelector('.sft .hm'); return [m.classList.contains('sync'), m.classList.contains('bad'), m.title]; })()`), [false, true, "Hub offline"]);

      step("done: nothing left on screen");
      await show(app, { phase: "ready" });
      assert.equal(await app.run(`!!document.querySelector('.isg, .syb, .sy-st, .sy-off, .hm.sync')`), false);
      await show(app, null);
      assert.equal(await app.run(`!!document.querySelector('.isg, .syb, .sy-st, .sy-off, .hm.sync')`), false);
      // No mid-dot anywhere these words are.
      assert.equal(await app.run(`/[·•]/.test(document.querySelector(".sft").innerText)`), false);

      step("reduced motion: the sweep stands still");
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
      await show(app, { phase: "connecting" });
      assert.deepEqual(await app.run(`(() => { const f = getComputedStyle(document.querySelector('.isg .sytf.ind')); return [f.animationName, f.width === getComputedStyle(document.querySelector('.isg .syt')).width]; })()`), ["none", true]);
      await show(app, null);
    } finally {
      await app.close();
    }
  });
}

test("on a phone: the first sync's screen with 44px targets, then one hairline under each screen's header, the words in it, offline under it", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.scr.app')`, 30_000);
    await app.until(`!document.querySelector('.isg') && __pill.the().status.first`, 30_000);
    await show(app, { phase: "core", rows: 1420, totalRows: 10175 });
    assert.ok(await app.run(`document.querySelector('.isg').classList.contains('phn')`));
    // Nothing wider than the phone.
    assert.equal(await app.run(`document.querySelector('.isg').scrollWidth <= innerWidth`), true);
    await show(app, { phase: "offline" });
    assert.ok(await app.run(`[...document.querySelectorAll('.isgb .btn')].every((b) => b.getBoundingClientRect().height >= 44)`));

    /** The words and the hairline on this screen, against its header (`head`, a selector). */
    // `out`: a header that draws its own hairline (Search laid over the frame) has it hang just under its foot, clear of
    // the field pill in it (waves/active #20332).
    const syncing = async (where, head, { out = false } = {}) => {
      await show(app, { phase: "history", initial: false, rows: 6512, totalRows: 10175 });
      const c = await app.until(`(() => { const c = ${CHROME}; return c.words.length && c.bars.length ? c : null; })()`, 8_000).catch(async () => assert.fail(`${where}: nothing said: ${JSON.stringify(await app.run(CHROME))}`));
      await sleep(350);
      const now = await app.run(CHROME);
      const h = await app.run(`(() => { const h = [...document.querySelectorAll(${JSON.stringify(head)})].find((e) => e.getClientRects().length > 0 && e.checkVisibility()); if (!h) return null; const r = h.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right) }; })()`);
      assert.ok(h, `${where}: no ${head}`);
      assert.equal(now.old, 0, `${where}: the old strip or pill`);
      assert.equal(now.bars.length, 1, `${where}: one hairline`);
      assert.equal(now.tracks, 1, `${where}: one progress bar on screen`);
      // Along the foot of the header, whatever its height: never cut through it, never a fixed 52px.
      assert.ok(Math.abs(now.bars[0].top - (out ? h.bottom : h.bottom - 2)) <= 1, `${where}: the hairline at ${now.bars[0].top}, the header's foot at ${h.bottom}`);
      assert.equal(now.words.length, 1, `${where}: the words once: ${JSON.stringify(now.words)}`);
      const w = now.words[0];
      assert.deepEqual([w.text, w.word, w.live], ["Syncing 64%", "Syncing", "polite"], where);
      assert.ok(w.box.top >= h.top && w.box.bottom <= h.bottom, `${where}: the words inside the header: ${JSON.stringify(w)}`);
      assert.ok(w.box.left >= 12 && w.box.right <= 390 - 12, `${where}: the words on the gutters: ${JSON.stringify(w.box)}`);
      // Right-aligned: past the header's middle.
      assert.ok(w.box.left > 390 / 2 - 40, `${where}: the words at the header's end: ${JSON.stringify(w.box)}`);
      assert.deepEqual(await covers(app, w.box, head), [], `${where}: the words over the header's controls`);
      assert.ok(now.wide, `${where}: wider than the phone`);
      await noOrange(app, ".syb, .syb *, .sy-st, .sy-st *", where);
      return c;
    };
    const offline = async (where, head) => {
      await show(app, { phase: "offline", initial: false });
      const c = await app.until(`(() => { const c = ${CHROME}; return c.off.length ? c : null; })()`, 8_000).catch(async () => assert.fail(`${where}: no offline bar: ${JSON.stringify(await app.run(CHROME))}`));
      await sleep(300);
      const now = await app.run(CHROME);
      assert.equal(now.off.length, 1, `${where}: one offline bar: ${JSON.stringify(now.off)}`);
      const o = now.off[0];
      assert.deepEqual([o.text, o.live, o.fixed], ["Offline", "polite", false], `${where}: ${JSON.stringify(o)}`);
      assert.deepEqual(o.btn.map(([t, ht]) => [t, ht >= 44]), [["Try again", true]], where);
      assert.ok(o.btn[0][2] <= 390 - 12, `${where}: Try again on the gutter: ${JSON.stringify(o)}`);
      const h = await app.run(`(() => { const h = [...document.querySelectorAll(${JSON.stringify(head)})].find((e) => e.getClientRects().length > 0 && e.checkVisibility()); const r = h.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), inside: !!h.querySelector('.sy-off:not([hidden])') }; })()`);
      // Right under the header: after it in the screen's flow, or (the phone's drawer) its own last row, out to its foot.
      if (h.inside) {
        assert.ok(Math.abs(o.box.bottom - h.bottom) <= 1 && o.box.top >= h.top + 40, `${where}: the header's last row (${JSON.stringify(h)}): ${JSON.stringify(o.box)}`);
        // Out to both of the phone's edges: the drawer's header pads its own rows, never this one.
        assert.ok(o.box.left <= 0 && o.box.right >= 390, `${where}: the header's last row edge to edge: ${JSON.stringify(o.box)}`);
      }
      else assert.ok(Math.abs(o.box.top - h.bottom) <= 1, `${where}: right under the header (${h.bottom}): ${JSON.stringify(o.box)}`);
      assert.ok(o.box.left >= -1 && o.box.right <= 391, `${where}: inside the phone: ${JSON.stringify(o.box)}`);
      assert.deepEqual(now.words, [], `${where}: no words while offline`);
      assert.equal(now.bars.length, 0, where);
      assert.equal(now.old, 0, where);
      assert.ok(now.wide, `${where}: wider than the phone`);
      await noOrange(app, ".sy-off, .sy-off *", where);
      assert.equal(await app.run(`/[·•]/.test([...document.querySelectorAll('.sy-off')].map((e) => e.innerText).join(' '))`), false);
    };

    /** The phone's rail clears the drawer's header (its hairline, or its offline row) by its own 8px (waves/active #20332). */
    const railClear = async (where, edge) => {
      const g = await app.run(`(() => {
        const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
        const b = [...document.querySelectorAll('.scr.app > .rail button[aria-current="page"]')].find(shown) ?? [...document.querySelectorAll('.scr.app > .rail > button')].find(shown);
        const e = [...document.querySelectorAll(${JSON.stringify(edge)})].find(shown);
        if (!b || !e) return { button: !!b, edge: !!e };
        return { gap: Math.round(b.getBoundingClientRect().top - e.getBoundingClientRect().bottom), button: true, edge: true };
      })()`);
      assert.ok(g.button && g.edge, `${where}: no rail button or no ${edge}: ${JSON.stringify(g)}`);
      assert.ok(g.gap >= 6, `${where}: the rail ${g.gap}px under ${edge}`);
      return g.gap;
    };

    step("Home, the drawer: one hairline under its header, the words across from the lockup, nothing under Home");
    await show(app, null);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.col') && document.querySelector('.col').checkVisibility()`, 10_000);
    await syncing("Home", ".scr.app > .sh");
    await railClear("Home syncing", ".scr.app > .syb");
    assert.equal(await app.run(`document.querySelector('.col').scrollWidth <= document.querySelector('.col').clientWidth + 1`), true);
    await offline("Home", ".scr.app > .sh");
    await railClear("Home offline", ".scr.app > .sh > .sy-off");

    step("a thread: the hairline under its head, the words before its tools; offline under it");
    const id = await app.run(`__pill.the().list({ kind: "thread", limit: 1 })?.[0]`);
    assert.ok(id, "a thread to open");
    // A harness sub-agent in it, so its run can be opened as a thread below (as subagent-cards.test.mjs adds one).
    await app.run(INJECT);
    const at = Date.now() - 60_000;
    const pieces = [
      { seq: 990001, at, block: 990001, turn: { mark: "started", harness: "claude-code", model: "claude-opus-5-5" } },
      { seq: 990002, at, block: 990002, open: true, entry: { kind: "action", label: "Agent: Audit the sync layer", state: "running", subagent: { id: "r0", task: "Audit the sync layer", state: "running", steps: 2, last: "Read sync/src/lists.ts" } } },
      { seq: 990003, at: at + 1000, block: 990003, turn: { mark: "ended", outcome: "done" } },
    ];
    await app.run(`(window.__inject[${JSON.stringify(id)}] = ${JSON.stringify(pieces)}, true)`);
    await show(app, null);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(id)} } })`);
    await app.until(`!!document.querySelector('.thh') && !document.querySelector('.col')?.checkVisibility()`, 10_000);
    await sleep(300);
    assert.deepEqual(await app.run(`(() => { const c = ${CHROME}; return [c.words.length, c.off.length, c.bars.length]; })()`), [0, 0, 0], "nothing said while settled");
    await syncing("Thread", ".scr.app .th > .thh");
    await show(app, { phase: "reconnecting", initial: false });
    await sleep(300);
    assert.deepEqual((await app.run(CHROME)).words.map((w) => w.text), ["Reconnecting"]);
    await offline("Thread", ".scr.app .th > .thh");

    step("a sub-agent's run opened as a thread: offline right under its own head (the thread's parts are hidden under it)");
    await show(app, null);
    await app.until(`!!document.querySelector('.th .mc.mc-link[data-kind=subagent]')`, 15_000).catch(async () => assert.fail(`no sub-agent link in the thread: ${await app.run(`document.querySelector('.th')?.innerText?.slice(0, 300)`)}`));
    await app.run(`document.querySelector('.th .mc.mc-link[data-kind=subagent]').click()`);
    await app.until(`!!document.querySelector('.th-run #th-run-title')`, 10_000);
    await sleep(300);
    await syncing("Run", ".scr.app .th > .thh.th-run");
    await offline("Run", ".scr.app .th > .thh.th-run");
    await show(app, null);
    await app.run(`document.querySelector('.th-run .u-cr-it[data-parent]>.u-cr-a').click()`);
    await app.until(`!document.querySelector('.th-run')`, 10_000);

    step("a new thread: the words in its head; offline under it");
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('.th.fresh > .thh')`, 10_000);
    await syncing("New thread", ".scr.app .th.fresh > .thh");
    await offline("New thread", ".scr.app .th.fresh > .thh");

    step("the Inbox and Settings, kit pages: the words in the bar's tools; offline between the bar and the body");
    for (const [where, screen] of [["Inbox", { kind: "needs" }], ["Settings", { kind: "settings-page" }]]) {
      await show(app, null);
      await app.run(`__pill.go({ project: null, screen: ${JSON.stringify(screen)} })`);
      await app.until(`[...document.querySelectorAll('.scr.app .u-bar')].some((e) => e.checkVisibility())`, 10_000);
      await syncing(where, ".scr.app .u-bar");
      assert.ok(await app.run(`[...document.querySelectorAll('.u-bar-tools > .sy-st')].some((e) => !e.hidden)`), `${where}: in the bar's tools`);
      await offline(where, ".scr.app .u-bar");
      // Its own row: the body starts under it, so nothing of the page is covered.
      assert.ok(
        await app.run(`(() => { const o = [...document.querySelectorAll('.u-page > .sy-off')].find((e) => !e.hidden); const b = o?.nextElementSibling; return !!o && !!b && b.classList.contains('u-body') && b.getBoundingClientRect().top >= o.getBoundingClientRect().bottom - 1; })()`),
        `${where}: the body under the offline bar`,
      );
    }

    step("a long name in a page's bar: cut 12px before the words, by the one rule every page has (sync.css); as much on the Inbox");
    const long = "Collect overnight signups by channel, region and plan";
    // Its own target: a workspace's routine turns only in a thread outside every project.
    cmd(app.hub, "thread.create", { title: "Overnight signups", harness: "claude-code" });
    const target = rows(app.hub, "thread").find((r) => r.title === "Overnight signups")?.id;
    assert.ok(target, "a thread for the routine to turn in");
    const made = cmd(app.hub, "routine.create", { scope: { kind: "workspace" }, name: long, when: { kind: "manual" }, does: { kind: "turn", text: "Go.", to: { kind: "thread", thread: target } } });
    const routine = rows(app.hub, "routine").find((r) => r.name === long)?.id;
    assert.ok(routine, `a routine with a long name: ${JSON.stringify(made)}`);
    for (const dir of ["ltr", "rtl"]) {
      await app.run(`(document.documentElement.dir = ${JSON.stringify(dir)}, true)`);
      for (const [where, screen, cut] of [["A routine", { kind: "runs", id: routine }, true], ["Files", { kind: "files" }, false], ["Settings", { kind: "settings-page" }, false], ["Inbox", { kind: "needs" }, false]]) {
        await show(app, null);
        await app.run(`__pill.go({ project: null, screen: ${JSON.stringify(screen)} })`);
        if (cut) await app.until(`[...document.querySelectorAll('.scr.app .u-bar-t')].some((e) => e.checkVisibility() && e.textContent.trim() === ${JSON.stringify(long)})`, 10_000);
        await show(app, { phase: "history", initial: false, rows: 3460, totalRows: 10175 });
        await app.until(`[...document.querySelectorAll('.scr.app .u-bar-tools > .sy-st')].some((e) => e.checkVisibility() && e.getClientRects().length > 0)`, 8_000);
        await sleep(300);
        const m = await app.run(`(() => {
          const words = [...document.querySelectorAll('.scr.app .u-bar-tools > .sy-st')].find((e) => e.checkVisibility() && e.getClientRects().length > 0);
          const bar = words.closest('.u-bar'), name = bar.querySelector('.u-bar-t'), who = bar.querySelector('.u-bar-who');
          const [w, n, b] = [words, name, who].map((e) => e.getBoundingClientRect());
          const rtl = getComputedStyle(bar).direction === 'rtl';
          const before = (r) => Math.round((rtl ? r.left - w.right : w.left - r.right) * 10) / 10;
          return { rtl, room: before(b), name: before(n), cut: name.scrollWidth > name.clientWidth, whole: words.scrollWidth <= words.clientWidth, wide: document.documentElement.scrollWidth <= innerWidth };
        })()`);
        const said = `${dir}, ${where}: ${JSON.stringify(m)}`;
        assert.equal(m.rtl, dir === "rtl", said);
        assert.ok(Math.abs(m.room - 12) <= 0.5 && m.name >= 11.5, `the name 12px before the words: ${said}`);
        assert.ok(m.whole && m.wide, `the words whole, nothing past the phone: ${said}`);
        if (cut) assert.ok(m.cut && m.name <= 12.5, `a long name, cut where its room ends: ${said}`);
      }
    }
    await app.run(`(document.documentElement.removeAttribute("dir"), true)`);

    step("Search on the phone, laid over Home and over a kit page: its own head says it, never the screen under it");
    for (const [where, screen] of [["Search over Home", { kind: "none" }], ["Search over the Inbox", { kind: "needs" }]]) {
      await show(app, null);
      await app.run(`__pill.go({ project: null, screen: ${JSON.stringify(screen)} })`);
      await sleep(400);
      await app.run(`document.querySelector('.u-dock-b[data-tab=search]').click()`);
      await app.until(`!!document.querySelector('.srp .pgh') && document.querySelector('.srp').checkVisibility()`, 10_000);
      await sleep(300);
      await syncing(where, ".srp .pgh", { out: true });
      assert.ok(await app.run(`[...document.querySelectorAll('.srp .sy-st')].some((e) => !e.hidden)`), `${where}: the words in Search's own head`);
      // Search's own hairline, never the frame's: under the field pill, over the filter chips (waves/active #20332).
      // A chip's face, not its press: each is a 44px press whose clear 8px border above its 28px face is its own
      // (#42427), and the hairline (never pressed) may lie over that border, never over the face. A fill clipped to the
      // border box runs under the border: then the border is the face's own.
      const hl = await app.run(`(() => {
        const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
        const r = (e) => e.getBoundingClientRect();
        const face = (e) => { const s = getComputedStyle(e); return r(e).top + (s.backgroundClip !== 'border-box' && /rgba\\(0, 0, 0, 0\\)|transparent/.test(s.borderTopColor) ? parseFloat(s.borderTopWidth) : 0); };
        const b = document.querySelector('.srp .pgh > .syb.syb-in');
        const pf = document.querySelector('.srp .pgh > .pf');
        const chips = [...document.querySelectorAll('.srp .sfr :is(.spj-b, .skd-k)')].filter(shown).map(face);
        return {
          inside: document.querySelectorAll('.srp .pgh > .syb.syb-in').length,
          frame: document.querySelectorAll('.scr.app > .syb').length,
          top: b && Math.round(r(b).top), bottom: b && Math.round(r(b).bottom),
          pill: pf && Math.round(r(pf).bottom),
          chips: chips.length ? Math.round(Math.min(...chips)) : null,
        };
      })()`);
      assert.equal(hl.inside, 1, `${where}: Search's own hairline: ${JSON.stringify(hl)}`);
      assert.equal(hl.frame, 0, `${where}: the frame's hairline over Search: ${JSON.stringify(hl)}`);
      assert.ok(hl.pill !== null && hl.top >= hl.pill, `${where}: the hairline over the field pill: ${JSON.stringify(hl)}`);
      assert.ok(hl.chips !== null && hl.bottom <= hl.chips, `${where}: the hairline over the filter chips: ${JSON.stringify(hl)}`);
      await offline(where, ".srp .pgh");
      assert.ok(await app.run(`[...document.querySelectorAll('.srp .sy-off')].some((e) => !e.hidden)`), `${where}: the bar in Search's own flow`);
      await show(app, null);
      await app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
      await app.until(`!document.querySelector('.srp')?.checkVisibility()`, 5_000).catch(() => {});
    }

    step("Queue, Files and a project's drawer: the words in their heads; offline under them");
    const project = await app.run(`__pill.the().list({ kind: "project", limit: 1 })?.[0] ?? null`);
    for (const [where, go, head] of [
      ["Queue", { project: null, screen: { kind: "queue" } }, ".scr.app .main > .pgh"],
      ["Files", { project: null, screen: { kind: "files" } }, ".scr.app .fx-page > .u-bar"],
      ...(project ? [["Project drawer", { project, screen: { kind: "none" } }, ".scr.app > .sh"]] : []),
    ]) {
      await show(app, null);
      await app.run(`__pill.go(${JSON.stringify(go)})`);
      await app.until(`[...document.querySelectorAll(${JSON.stringify(head)})].some((e) => e.checkVisibility())`, 10_000).catch(async () => assert.fail(`${where}: no ${head}`));
      await sleep(300);
      await syncing(where, head);
      if (where === "Project drawer") await railClear(`${where} syncing`, ".scr.app > .syb");
      await offline(where, head);
      if (where === "Project drawer") await railClear(`${where} offline`, ".scr.app > .sh > .sy-off");
    }
    assert.ok(project, "a project for its drawer");

    step("never over the first sync's screen, nor the hub's update");
    await show(app, { phase: "core" });
    assert.deepEqual(await app.run(`(() => { const c = ${CHROME}; return [c.words.length, c.off.length, c.bars.length]; })()`), [0, 0, 0]);
    await show(app, { phase: "history", initial: false, updating: true });
    await sleep(300);
    assert.deepEqual(await app.run(`(() => { const c = ${CHROME}; return [c.words.length, c.off.length]; })()`), [0, 0]);
    await show(app, null);
    await sleep(300);
    assert.deepEqual(await app.run(`(() => { const c = ${CHROME}; return [c.words.length, c.off.length, c.bars.length]; })()`), [0, 0, 0]);
  } finally {
    await app.close();
  }
});

// "Update ready" (a toast that stays, top right; the phone's top) and the offline bar (`.sy-off`, right under the
// screen's header) up together (waves/active #20476 Note 1): the toast stands under the bar, never over "Offline" or
// "Try again", under a one-row header or a two-row one, and the bar stays when the toast is put away, for the update
// is still there (`updateAvailable` is never one of the sync's own words: `syncOfflineShown`, `syncChromeNote`).
// `SYNC_UX_SHOTS`: a folder for the Step 3 visual audit's shots (Desktop, Tablet, Phone; Dark and Light).
const SHOTS = process.env.SYNC_UX_SHOTS ?? "";
const READY = ".u-toast-item:not([data-leaving]) .u-toast-card[data-update=ready]";
/** The update's card, the offline bar on screen, its words and Try again, and whether a press at each reaches them. */
const OVERLAP = `(() => {
  const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
  const box = (e) => { const r = e.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right) }; };
  const card = document.querySelector(${JSON.stringify(READY)})?.closest('.u-toast-item') ?? null;
  const off = [...document.querySelectorAll('.sy-off')].filter(shown);
  const o = off[0] ?? null;
  const btn = o?.querySelector('.sy-offb') ?? null;
  const word = o?.querySelector('.sy-offw') ?? null;
  // Pressed at its middle and 3px in from each corner: the element there is the control itself, never the toast.
  const reach = (e) => { if (!e) return false; const r = e.getBoundingClientRect(); const xs = [r.left + 3, r.left + r.width / 2, r.right - 3]; const ys = [r.top + 3, r.top + r.height / 2, r.bottom - 3]; return xs.every((x) => ys.every((y) => { const at = document.elementFromPoint(x, y); return !!at && (e.contains(at) || at.contains(e)); })); };
  return {
    card: card && box(card),
    off: off.map(box),
    btn: btn && { ...box(btn), text: btn.textContent.trim() },
    word: word && word.textContent.trim(),
    reach: { btn: reach(btn), word: reach(word) },
    foot: document.documentElement.style.getPropertyValue('--u-sy-off-foot'),
    update: __pill.the().status.updateAvailable ?? null,
  };
})()`;
/** Whether two boxes share any area. */
const meet = (a, b) => a.left < b.right - 1 && a.right > b.left + 1 && a.top < b.bottom - 1 && a.bottom > b.top + 1;

for (const [label, width, height, coarse] of [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
]) {
  for (const mode of ["ink", "paper"]) {
    test(`"Update ready" and the offline bar together never overlap: ${label} ${width}x${height}${coarse ? " coarse" : ""} (${mode})`, async (t) => {
      const app = await openApp({ width, height, restartable: true, signal: t.signal });
      const tag = `${label}-${mode === "ink" ? "dark" : "light"}`;
      try {
        if (coarse) {
          await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        }
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.scr.app') && document.documentElement.dataset.mode === ${JSON.stringify(mode)}`, 30_000);
        await app.until(`!document.querySelector('.isg') && __pill.the().status.caughtUp`, 30_000);
        if (coarse) assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), true, "a finger's pointer");
        await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);

        step(`${tag}: the hub comes back serving another app: "Update ready" stays up`);
        await app.restartHub("9.9.9-upgraded");
        await app.until(`!!document.querySelector(${JSON.stringify(READY)})`, 30_000);
        await app.until(`__pill.the().status.line === 'open' && __pill.the().status.caughtUp`, 30_000);
        assert.equal(await app.run(`__pill.the().status.updateAvailable`), "9.9.9-upgraded");
        await sleep(400);
        const settled = await app.run(OVERLAP);
        assert.equal(settled.foot, "", `${tag}: no offline foot while online: ${JSON.stringify(settled)}`);
        assert.deepEqual(settled.off, [], `${tag}: no offline bar while online`);

        // Home (on the phone the drawer, its offline row its header's last), the Inbox (a kit page: offline between its
        // bar and body), and a thread (its head may take a second row).
        const id = await app.run(`__pill.the().list({ kind: "thread", limit: 1 })?.[0] ?? null`);
        assert.ok(id, "a thread to open");
        const screens = [
          ["Home", { kind: "none" }],
          ["Inbox", { kind: "needs" }],
          ["Thread", { kind: "thread", id }],
        ];
        for (const [where, screen] of screens) {
          step(`${tag} ${where}: offline under "Update ready": the toast under the bar, Try again pressable`);
          await show(app, null);
          await app.run(`__pill.go({ project: null, screen: ${JSON.stringify(screen)} })`);
          await sleep(500);
          await show(app, { phase: "offline", initial: false });
          // The deck eases down under the bar (`top`'s own move): read once it stands clear, else as it is.
          const at = await app
            .until(`(() => { const o = ${OVERLAP}; return o.card && o.off.length === 1 && o.foot && o.card.top >= o.off[0].bottom ? o : null; })()`, 6_000)
            .catch(async () => app.run(OVERLAP));
          await sleep(400);
          const now = await app.run(OVERLAP);
          assert.ok(now.card, `${tag} ${where}: "Update ready" went: ${JSON.stringify(now)}`);
          assert.equal(now.off.length, 1, `${tag} ${where}: one offline bar: ${JSON.stringify(now)}`);
          assert.deepEqual([now.word, now.btn?.text], ["Offline", "Try again"], `${tag} ${where}`);
          assert.ok(!meet(now.card, now.off[0]), `${tag} ${where}: "Update ready" ${JSON.stringify(now.card)} over the offline bar ${JSON.stringify(now.off[0])} (first read ${JSON.stringify(at)})`);
          assert.ok(now.card.top >= now.off[0].bottom, `${tag} ${where}: the toast stands under the bar's foot: ${JSON.stringify(now)}`);
          assert.ok(Math.abs(Number.parseInt(now.foot, 10) - now.off[0].bottom) <= 1, `${tag} ${where}: the foot measured at the bar's: ${JSON.stringify(now)}`);
          assert.deepEqual(now.reach, { btn: true, word: true }, `${tag} ${where}: Offline and Try again under a press: ${JSON.stringify(now)}`);
          assert.ok(now.card.bottom <= height && now.card.left >= 0 && now.card.right <= width, `${tag} ${where}: the toast on screen: ${JSON.stringify(now.card)}`);
          if (SHOTS) await app.shot(join(SHOTS, `${tag}-${where.toLowerCase()}-update-offline.png`));
        }

        step(`${tag}: Try again, pressed where it is drawn, reaches the line`);
        await app.run(`(() => { window.__tried = 0; const p = __pill.the(); const o = p.online; p.online = function () { window.__tried++; return typeof o === 'function' ? o.apply(this, arguments) : undefined; }; window.addEventListener('online', () => window.__tried++, { once: true }); return true; })()`);
        const b = (await app.run(OVERLAP)).btn;
        const [x, y] = [(b.left + b.right) / 2, (b.top + b.bottom) / 2];
        if (coarse) {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        } else {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
          await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
          await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
        }
        await app.until(`window.__tried >= 1`, 5_000).catch(() => assert.fail(`${tag}: Try again was not reached at ${x},${y}`));

        step(`${tag}: the toast put away: the offline bar stays while the update is still there`);
        await show(app, { phase: "offline", initial: false });
        await app.until(`(() => { const o = ${OVERLAP}; return o.off.length === 1 ? true : null; })()`, 5_000);
        await app.run(`(document.querySelector(${JSON.stringify(`${READY} button[aria-label=Dismiss]`)}).click(), true)`);
        await app.until(`!document.querySelector(${JSON.stringify(READY)})`, 5_000);
        await sleep(400);
        const after = await app.run(OVERLAP);
        assert.equal(after.update, "9.9.9-upgraded", `${tag}: the update is still there`);
        assert.equal(after.off.length, 1, `${tag}: the offline bar went with the toast: ${JSON.stringify(after)}`);
        assert.deepEqual([after.word, after.btn?.text], ["Offline", "Try again"], tag);
        assert.equal((await app.run(CHROME)).words.length, 0, `${tag}: no sync words beside the offline bar`);
        assert.equal(await app.run(`document.documentElement.dataset.uToastPersistent ?? null`), null, `${tag}: the page still makes room for a toast put away`);

        step(`${tag}: back online: the bar and its foot go`);
        await show(app, null);
        await app.until(`(() => { const o = ${OVERLAP}; return o.off.length === 0 && o.foot === '' ? true : null; })()`, 5_000).catch(async () => assert.fail(`${tag}: ${JSON.stringify(await app.run(OVERLAP))}`));
      } finally {
        await app.close();
      }
    });
  }
}

test("Set up Pill waits for the first whole catch-up: a newly paired device syncing a workspace never flashes it", async (t) => {
  const app = await openApp({ bare: true, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.gs')`, 20_000);
    // Before the first screen has come, an empty list is not yet a new workspace.
    for (const phase of ["connecting", "core", "first"]) {
      await show(app, { phase });
      assert.equal(await app.run(`!!document.querySelector('.gs')`), false, phase);
    }
    // After it, still not: the first screen at Home holds no thread of a workspace that has many. Only once caught up.
    await show(app, { phase: "history" });
    assert.equal(await app.run(`!!document.querySelector('.gs')`), false, "history");
    // Once caught up, said a moment later (the lists catch up with the status that says so).
    await show(app, { phase: "ready" });
    await app.until(`!!document.querySelector('.gs')`, 5_000);
    await show(app, null);
    await app.until(`!!document.querySelector('.gs')`, 5_000);

    step("a well hub, syncing: the health mark's title says so, calmly, and the pane's header says it once");
    // The stand-in's machine kept away is revoked, so the hub is well and the mark says the sync, not a fault.
    for (const n of rows(app.hub, "node").filter((n) => n.name === "Home server" && !n.revoked)) assert.equal(cmd(app.hub, "node.revoke", { node: n.id }).ok, true);
    await app.until(`__pill.the().health()?.well === true`, 30_000).catch(async () => assert.fail(`the hub is not well: ${await app.run(`JSON.stringify(__pill.the().health())`)}`));
    await show(app, { phase: "history", rows: 6512, totalRows: 10175 });
    assert.deepEqual(
      await app.run(`(() => { const m = document.querySelector('.sft .hm'); return [m.classList.contains('sync'), m.classList.contains('bad'), m.title, m.getAttribute('aria-label')]; })()`),
      [true, false, "Syncing 64%", "Health: Syncing 64%"],
    );
    // The mark is one icon, its words its title: the pane's header says the sync, once, and one hairline runs along the top.
    assert.equal(await app.run(`document.querySelector('.sft .hm').textContent.trim()`), "", "no words beside the mark");
    await sleep(300);
    const c = await app.until(`(() => { const c = ${CHROME}; return c.words.length ? c : null; })()`, 5_000);
    assert.deepEqual(c.words.map((w) => w.text), ["Syncing 64%"], `the words once, in the pane's header: ${JSON.stringify(c.words)}`);
    assert.notEqual(c.words[0].head, "sh", "never in the sidebar's header");
    assert.equal(c.bars.length, 1);
    assert.equal(c.tracks, 1);
    await show(app, null);
  } finally {
    await app.close();
  }
});

// The In-app chat (`#/in-app`, `.main.iac > .iac-h`, `chat/InAppChat.tsx`) and a channel's chat (`.main.s10k > .ccbar`,
// `chat/ChannelChat.tsx`) under the sync and a paid cloud session's chrome pill (#36967 follow-up, M1 and M2), on a
// desktop (a mouse), an iPad (a finger) and a phone, Dark and Light: syncing, one hairline (the window's top edge on the
// wide frame, the In-app bar's foot on a phone), the words inside the bar before its tools and over none of its controls;
// offline, one bar flush under the In-app bar, inside its pane, with Try again. The sidebar put away on the wide frame,
// the session's pill (an iPhone simulator in Dark, a cloud browser in Light; never a vault, #38702) sits in each bar
// right after its name block and before its tools, snug against them, settled and syncing alike (then just before the
// words): the chats (`.iac-who`, `.ccwho`), a kit page (Routines, `.u-bar-who` before `.u-bar-tools`, the words inside
// those tools) and an ask's trail row (`.u-cr` before `.akv-end`, the words between) (#40600 N1); one pill on screen,
// its drawn capsule 6px clear of a 44px bar's edges under a mouse and a finger alike.
/**
 * In the page: where the pill, the name block, the words and the tools stand among the bar's children (indexes), their
 * boxes, the pill's drawn capsule (a finger's is its body's `::before`, 6px in), the box of what stands right after the
 * pill, and what the pill says and holds.
 */
const PILL_PLACE = (head, who, tools) => `(() => {
  const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
  const box = (e) => { if (!shown(e)) return null; const r = e.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right) }; };
  const h = [...document.querySelectorAll(${JSON.stringify(head)})].find(shown);
  if (!h) return null;
  const kids = [...h.children];
  const at = (sel) => kids.findIndex((e) => e.matches(sel));
  const mount = h.querySelector(':scope > .scp-at');
  const scp = mount?.querySelector(':scope > .scp[data-at=head]') ?? null;
  const body = scp?.querySelector('.scp-b') ?? null;
  const bf = body && getComputedStyle(body, '::before');
  const inset = bf && bf.content !== 'none' && bf.content !== 'normal' ? parseFloat(bf.top) || 0 : 0;
  const pb = box(scp);
  let next = mount?.nextElementSibling ?? null;
  while (next && !shown(next)) next = next.nextElementSibling;
  return {
    kids: kids.map((e) => (e.getAttribute('class') || e.tagName.toLowerCase()).split(' ').slice(0, 2).join('.')),
    pillAt: at('.scp-at'), whoAt: at(${JSON.stringify(who)}), toolsAt: at(${JSON.stringify(tools)}), wordsAt: at('.sy-st'),
    wordsInTools: !!h.querySelector(${JSON.stringify(`:scope > ${tools} > .sy-st`)}),
    head: box(h),
    pill: pb,
    drawn: pb && { top: pb.top + inset, bottom: pb.bottom - inset },
    edge: scp ? [parseFloat(getComputedStyle(scp).borderTopWidth) || 0, (bf && parseFloat(bf.borderTopWidth)) || 0] : null,
    next: box(next),
    text: scp?.textContent ?? '',
    buttons: scp ? [...scp.querySelectorAll('button')].map((b) => b.getAttribute('aria-label') || b.textContent.trim()) : [],
    pills: [...document.querySelectorAll('.scp')].filter(shown).length,
    who: box(h.querySelector(${JSON.stringify(`:scope > ${who}`)})),
    tools: box(h.querySelector(${JSON.stringify(`:scope > ${tools}`)})),
    toolsEmpty: (() => { const t = h.querySelector(${JSON.stringify(`:scope > ${tools}`)}); return !!t && t.matches(':empty'); })(),
    words: box(h.querySelector(':scope > .sy-st')),
    toolsDisplay: (() => { const t = h.querySelector(${JSON.stringify(`:scope > ${tools}`)}); return t ? getComputedStyle(t).display : null; })(),
    end: Math.round(h.getBoundingClientRect().right - parseFloat(getComputedStyle(h).paddingRight)),
    wide: document.documentElement.scrollWidth <= innerWidth,
  };
})()`;
/**
 * In the page: the words of the element `sel` broken across two lines (a word's letters on more than one line top),
 * read letter by letter from its text; letters not drawn (a hidden part) are passed over.
 */
const TITLE_BREAKS = (sel) => `(() => {
  const el = [...document.querySelectorAll(${JSON.stringify(sel)})].find((e) => e.checkVisibility());
  if (!el) return ['(no title)'];
  const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  const out = [];
  let word = [];
  const top = ([n, i]) => { const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + 1); const b = r.getClientRects()[0]; return b && b.width > 0 ? Math.round(b.top) : null; };
  const flush = () => { const tops = new Set(word.map(top).filter((t) => t !== null)); if (tops.size > 1) out.push(word.map(([n, i]) => n.data[i]).join('')); word = []; };
  for (let n; (n = w.nextNode()); ) for (let i = 0; i < n.data.length; i++) /\\s/.test(n.data[i]) ? flush() : word.push([n, i]);
  flush();
  return out;
})()`;
/**
 * In the page, for a header laid out on its own (an outcome's grid, the Assistant's bar, the Board's, a file's): where
 * the pill stands among its children against what it must follow (`after`) and precede (`before`), their boxes, the
 * pill's drawn capsule, and the vertical centre of `line`, a control on the header's first line it must sit level with.
 */
const PILL_AT = (head, after, before, line) => `(() => {
  const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
  const box = (e) => { if (!shown(e)) return null; const r = e.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right) }; };
  const h = [...document.querySelectorAll(${JSON.stringify(head)})].find(shown);
  if (!h) return null;
  const kids = [...h.children];
  const at = (sel) => (sel ? kids.findIndex((e) => e.matches(sel)) : -1);
  const scp = h.querySelector(':scope > .scp-at > .scp[data-at=head]');
  const body = scp?.querySelector('.scp-b') ?? null;
  const bf = body && getComputedStyle(body, '::before');
  const inset = bf && bf.content !== 'none' && bf.content !== 'normal' ? parseFloat(bf.top) || 0 : 0;
  const pb = box(scp);
  const one = (sel) => (sel ? kids.find((e) => e.matches(sel) && shown(e)) ?? null : null);
  const ln = [...h.querySelectorAll(${JSON.stringify(line)})].find(shown) ?? null;
  return {
    kids: kids.map((e) => (e.getAttribute('class') || e.tagName.toLowerCase()).split(' ').slice(0, 2).join('.')),
    pillAt: at('.scp-at'), afterAt: at(${JSON.stringify(after)}), beforeAt: at(${JSON.stringify(before)}),
    head: box(h),
    pill: pb,
    drawn: pb && { top: pb.top + inset, bottom: pb.bottom - inset },
    edge: scp ? [parseFloat(getComputedStyle(scp).borderTopWidth) || 0, (bf && parseFloat(bf.borderTopWidth)) || 0] : null,
    after: box(one(${JSON.stringify(after)})),
    before: box(one(${JSON.stringify(before)})),
    line: box(ln),
    words: box(h.querySelector(':scope > .sy-st')),
    text: scp?.textContent ?? '',
    buttons: scp ? [...scp.querySelectorAll('button')].map((b) => b.getAttribute('aria-label') || b.textContent.trim()) : [],
    pills: [...document.querySelectorAll('.scp')].filter(shown).length,
    start: Math.round(h.getBoundingClientRect().left + parseFloat(getComputedStyle(h).paddingLeft)),
    end: Math.round(h.getBoundingClientRect().right - parseFloat(getComputedStyle(h).paddingRight)),
    lastRight: Math.round(kids.filter(shown).at(-1)?.getBoundingClientRect().right ?? 0),
    wide: document.documentElement.scrollWidth <= innerWidth,
  };
})()`;
/**
 * In the page, a finger's first row in an outcome's head (#51430 Step 4): Copy ID's 44 square with its
 * edges (a clear 6px border, the background clipped inside it, so their hover is a 32 circle as More's is), More's
 * square and its own margins, and the icons' boxes.
 */
const ROW1 = (head) => `(() => {
  const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
  const h = [...document.querySelectorAll(${JSON.stringify(head)})].find(shown);
  if (!h) return null;
  const one = (sel) => [...h.querySelectorAll(sel)].find(shown) ?? null;
  const box = (e) => { if (!shown(e)) return null; const r = e.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right), width: Math.round(r.width), height: Math.round(r.height) }; };
  const ring = (e) => { const b = box(e); if (!b) return null; const cs = getComputedStyle(e); return { ...b, border: [cs.borderTopWidth, cs.borderRightWidth, cs.borderBottomWidth, cs.borderLeftWidth].map(parseFloat), color: cs.borderTopColor, clip: cs.backgroundClip, sizing: cs.boxSizing }; };
  const margins = (e) => e && [parseFloat(getComputedStyle(e).marginInlineStart) || 0, parseFloat(getComputedStyle(e).marginInlineEnd) || 0];
  const omc = one(':scope > .omc'), omb = one(':scope > .omb');
  const ib = omb && (omb.matches('.ib') ? omb : omb.querySelector('.ib'));
  return { omc: ring(omc), omcM: margins(omc), omb: box(ib), ombM: margins(omb), omcIc: box(omc?.querySelector('svg')), ombIc: box(ib?.querySelector('svg')) };
})()`;
/** Asserts a finger's first row (`ROW1`): Copy ID a 44 square, a clear 6px edge with its ground clipped
 * inside it; Copy ID and More edge to edge, More with no margin either side, neither over the other's press. */
const row1Holds = (r, what) => {
  const J = JSON.stringify(r);
  assert.ok(r && r.omc && r.omb, `${what}: Copy ID and More drawn: ${J}`);
  for (const k of ["omc"]) {
    const b = r[k];
    if (!b) continue;
    assert.deepEqual([b.width, b.height], [44, 44], `${what}: ${k} a 44 square: ${J}`);
    assert.deepEqual([b.border, b.color, b.clip, b.sizing], [[6, 6, 6, 6], "rgba(0, 0, 0, 0)", "padding-box", "border-box"], `${what}: ${k} a clear 6px edge, its ground clipped inside it (a 32 circle): ${J}`);
  }
  assert.deepEqual(r.ombM, [0, 0], `${what}: More with no margin either side: ${J}`);
  assert.equal(r.omcM[1], 0, `${what}: Copy ID no end margin: ${J}`);
  assert.ok(Math.abs(r.omb.left - r.omc.right) <= 1, `${what}: Copy ID and More edge to edge, never over each other (${r.omb.left - r.omc.right}px): ${J}`);
  // The icons where the circles are drawn: Copy ID's in the middle of its square, More's dots 7px in from its end, level.
  const mid = (b, x) => (x ? b.left + b.right : b.top + b.bottom) / 2;
  assert.ok(r.omcIc && Math.abs(mid(r.omcIc, true) - mid(r.omc, true)) <= 1 && Math.abs(mid(r.omcIc) - mid(r.omc)) <= 1, `${what}: Copy ID's icon in the middle of its circle: ${J}`);
  assert.ok(r.ombIc && Math.abs(r.omb.right - r.ombIc.right - 7) <= 1 && Math.abs(mid(r.ombIc) - mid(r.omb)) <= 1, `${what}: More's dots 7px in from its end, level with its circle: ${J}`);
};
/**
 * In the page: the head of the task open beside an outcome's list (`.tkd>.ih`): its Find, Copy ID and More (each press,
 * its clear edge, its icon), the pane's content edge, and where the outcome's own More holds its dots above it.
 */
const TASK_HEAD = `(() => {
  const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
  const box = (e) => { if (!shown(e)) return null; const r = e.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right), width: Math.round(r.width), height: Math.round(r.height) }; };
  const ctl = (e) => { const b = box(e); if (!b) return null; const cs = getComputedStyle(e), i = e.querySelector('svg').getBoundingClientRect(); return { ...b, border: parseFloat(cs.borderTopWidth) || 0, clip: cs.backgroundClip, dotsX: (i.left + i.right) / 2, dotsY: (i.top + i.bottom) / 2 }; };
  const h = document.querySelector('.scr.app .main.s10e.tko .tkd > .ih');
  if (!shown(h)) return null;
  const top = [...document.querySelectorAll('.scr.app .main.s10e.tko > .mh.lh.omh > .omb')].find(shown);
  return { find: ctl(h.querySelector(':scope > .tf-open')), copy: ctl(h.querySelector(':scope > .cpi')), more: ctl(h.querySelector(':scope > .mw > .ib')), close: ctl(document.querySelector('.scr.app .main.s10e.tko .tkbar > .xb')), over: h.scrollWidth - h.clientWidth, end: Math.round(h.getBoundingClientRect().right), headMore: ctl(top && (top.matches('.ib') ? top : top.querySelector('.ib'))) };
})()`;
/** In the page: every control the Assistant's bar draws, its press and its face (what its background is clipped to). */
const ASX_BAR = `(() => {
  const h = [...document.querySelectorAll('.scr.app .main.asx .amh')].find((e) => e.checkVisibility());
  if (!h) return null;
  return [...h.querySelectorAll('.atabs [data-slot=tabs-tab], .amm .u-mp-chip, .apreb')].filter((e) => e.checkVisibility()).map((e) => {
    const r = e.getBoundingClientRect(), cs = getComputedStyle(e), t = parseFloat(cs.borderTopWidth) || 0, b = parseFloat(cs.borderBottomWidth) || 0;
    return { is: e.matches('.apreb') ? 'pre-approve' : e.matches('.u-mp-chip') ? 'model' : 'tab', press: Math.round(r.height), face: Math.round(r.height - t - b), top: Math.round(r.top + t), bottom: Math.round(r.bottom - b), left: Math.round(r.left), right: Math.round(r.right), end: Math.round(h.getBoundingClientRect().right), icon: e.matches('.ib'), clip: cs.backgroundClip, line: cs.borderTopColor };
  });
})()`;
/** Asserts the Assistant's bar under a finger (`ASX_BAR`): every control a 44 press with a 32 face, as the pill's; those
 * on the pill's own row level with its drawn capsule (`drawn`). */
const asxBarHolds = (bar, drawn, what) => {
  const J = JSON.stringify({ bar, drawn });
  assert.ok(["tab", "model", "pre-approve"].every((k) => bar?.some((c) => c.is === k)), `${what}: the tabs, the model and Pre-approve drawn: ${J}`);
  for (const c of bar) {
    assert.deepEqual([c.press, c.face, c.clip, c.line], [44, 32, "padding-box", "rgba(0, 0, 0, 0)"], `${what}: ${c.is} a 44 press, its face 32 tall (a clear 6px edge): ${J}`);
    if (c.top < drawn.bottom && c.bottom > drawn.top) assert.ok(Math.abs(c.top - drawn.top) <= 1 && Math.abs(c.bottom - drawn.bottom) <= 1, `${what}: ${c.is}'s face level with the pill's: ${J}`);
    else assert.ok(Math.abs(Math.abs(c.top > drawn.top ? c.top - drawn.bottom : drawn.top - c.bottom) - 12) <= 1, `${what}: ${c.is} on the next row, 12px from the pill's face: ${J}`);
  }
  // Pre-approve never leaves the model's side, wrapped or not: 8px after it face to face (its icon's square has a clear 6px
  // edge, and reaches that far past the bar), its face at the bar's end, never a plus alone at the start of a row.
  const model = bar.find((c) => c.is === "model"), pre = bar.find((c) => c.is === "pre-approve");
  assert.equal(pre.top, model.top, `${what}: Pre-approve on the model's row: ${J}`);
  assert.ok(Math.abs(pre.left + (pre.icon ? 6 : 0) - model.right - 8) <= 1, `${what}: Pre-approve 8px after the model (${pre.left + (pre.icon ? 6 : 0) - model.right}px): ${J}`);
  const short = pre.end - (pre.right - (pre.icon ? 6 : 0));
  assert.ok(Math.abs(short) <= 1, `${what}: Pre-approve's face at the bar's end (${short}px short): ${J}`);
};
/** In the page: Find's box in an outcome's head and the top of what is drawn next under it (a later row of the head,
 * else the next thing drawn after the head), so the room under Find is read. */
const FIND_NEXT = (head) => `(() => {
  const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true }) && e.getBoundingClientRect().height > 0;
  const h = [...document.querySelectorAll(${JSON.stringify(head)})].find(shown);
  const s = h?.querySelector(':scope > .srch');
  if (!shown(s)) return null;
  const sr = s.getBoundingClientRect();
  const later = [...h.children].filter((e) => e !== s && shown(e) && e.getBoundingClientRect().top >= sr.bottom - 1);
  let nx = h.nextElementSibling;
  while (nx && !shown(nx)) nx = nx.nextElementSibling;
  const next = later.sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top)[0] ?? nx;
  return { top: Math.round(sr.top), bottom: Math.round(sr.bottom), next: next ? Math.round(next.getBoundingClientRect().top) : null, nextIs: next ? (next.getAttribute('class') || next.tagName).split(' ').slice(0, 3).join('.') : null };
})()`;
/** In the page: the head's first row's right end against its pane's (`.main`): the rightmost of what stands level with
 * More (never a row of its own under it, as Find's is, which only says where the head ends), and the pane's edge. */
const HEAD_END = (head) => `(() => {
  const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true }) && e.getBoundingClientRect().width > 0;
  const h = [...document.querySelectorAll(${JSON.stringify(head)})].find(shown);
  if (!h) return null;
  const m = h.closest('.main');
  const more = [...h.querySelectorAll(':scope > .omb')].find(shown)?.getBoundingClientRect();
  if (!more) return null;
  const y = (more.top + more.bottom) / 2;
  const kids = [...h.children].filter((e) => { const r = e.getBoundingClientRect(); return shown(e) && r.top <= y && r.bottom >= y; });
  const last = kids.reduce((a, e) => (e.getBoundingClientRect().right > (a?.getBoundingClientRect().right ?? -1) ? e : a), null);
  // The pane's inner edge: its scrollbar (a mouse's, if drawn) is no part of the gutter.
  return { pane: Math.round(m.getBoundingClientRect().left + m.clientLeft + m.clientWidth), last: last ? Math.round(last.getBoundingClientRect().right) : null, lastIs: last ? (last.getAttribute('class') || last.tagName).split(' ').slice(0, 3).join('.') : null, pad: parseFloat(getComputedStyle(h).paddingInlineEnd) || 0 };
})()`;
/** A line of measured geometry for the Step 4 handoff (`SYNC_UX_SHOTS/geometry.jsonl`). */
const geom = (o) => {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  appendFileSync(join(SHOTS, "geometry.jsonl"), `${JSON.stringify(o)}\n`);
};
/** The stand-in conversation the In-app chat draws (inAppData.ts `standIn`). */
const IAC_FEED = (() => {
  const at = (min) => Date.now() - min * 60_000;
  return {
    rev: 3,
    thread: "thr_stand_in",
    messages: [
      { message_id: "m1", side: "out", text: "Can you move my 2pm with Tariq to Thursday afternoon?", at: at(9), read_at: at(8.5) },
      { message_id: "m2", side: "in", text: "Done. Moved to Thursday 15:00, and Tariq confirmed.", at: at(8) },
    ],
  };
})();

for (const [label, width, height, coarse] of [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
]) {
  test(`the In-app chat (#/in-app) and a channel's chat: the hairline, the words and the offline bar against their bars; the session's pill before their tools: ${label} ${width}x${height}${coarse ? " coarse" : ""}`, { timeout: 600_000 }, async (t) => {
    const app = await openApp({ width, height, plugins: true, signal: t.signal });
    const phn = label === "phone";
    const IAC = ".scr.app > .main.iac > .iac-h";
    const CC = ".scr.app > .main.s10k > .ccbar";
    const headBox = (sel) => app.run(`(() => { const h = [...document.querySelectorAll(${JSON.stringify(sel)})].find((e) => e.getClientRects().length > 0 && e.checkVisibility()); if (!h) return null; const r = h.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right) }; })()`);
    try {
      if (coarse) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      }
      const noor = rows(app.hub, "contact").find((c) => c.name === "Noor");
      assert.ok(noor, "the demo's contact Noor");
      for (const mode of ["ink", "paper"]) {
        const tag = `${label}-${mode === "ink" ? "dark" : "light"}`;
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && !!__pill.inApp && !!__pill.sessions && !!document.querySelector('.scr.app') && document.documentElement.dataset.mode === ${JSON.stringify(mode)}`, 30_000);
        await app.until(`!document.querySelector('.isg') && __pill.the().status.caughtUp`, 30_000);
        if (coarse) assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), true, `${tag}: a finger's pointer`);
        assert.equal(await app.run(`document.querySelector('.app.r27')?.classList.contains('phn') ?? false`), phn, `${tag}: the ${phn ? "phone's" : "wide"} frame`);

        step(`${tag} #/in-app syncing: one hairline ${phn ? "along the bar's foot" : "at the window's top edge"}, the words in the bar before its tools`);
        await show(app, null);
        await app.run(`(__pill.inApp.standIn(${JSON.stringify({ feed: IAC_FEED })}), true)`);
        await app.run(`__pill.go({ project: null, screen: { kind: "in-app" } })`);
        await app.until(`location.hash.startsWith('#/in-app') && [...document.querySelectorAll(${JSON.stringify(IAC)})].some((e) => e.checkVisibility())`, 15_000);
        // The wide frame's words want the sidebar's health mark out of sight (a well hub's mark says them instead).
        if (!phn) await foldSidebar(app, true);
        await sleep(300);
        assert.deepEqual(await app.run(`(() => { const c = ${CHROME}; return [c.words.length, c.off.length, c.bars.length]; })()`), [0, 0, 0], `${tag} #/in-app: nothing said while settled`);
        await show(app, { phase: "history", initial: false, rows: 6512, totalRows: 10175 });
        const c = await app.until(`(() => { const c = ${CHROME}; return c.bars.length && (${phn} || c.words.length) ? c : null; })()`, 8_000).catch(async () => assert.fail(`${tag} #/in-app: nothing said: ${JSON.stringify(await app.run(CHROME))}`));
        await sleep(350);
        const now = await app.run(CHROME);
        const h = await headBox(IAC);
        assert.ok(h, `${tag}: no ${IAC}`);
        assert.equal(now.old, 0, `${tag} #/in-app: the old strip or pill`);
        assert.equal(now.bars.length, 1, `${tag} #/in-app: one hairline: ${JSON.stringify(now.bars)}`);
        assert.equal(now.tracks, 1, `${tag} #/in-app: one progress bar on screen`);
        assert.deepEqual([now.bars[0].position, now.bars[0].pe, now.bars[0].height], ["fixed", "none", 2], `${tag} #/in-app: a 2px hairline that takes no room and no pointer`);
        if (phn) assert.ok(Math.abs(now.bars[0].top - (h.bottom - 2)) <= 1, `${tag} #/in-app: the hairline at ${now.bars[0].top}, the In-app bar's foot at ${h.bottom}`);
        else assert.deepEqual([now.bars[0].top, now.bars[0].width], [0, width], `${tag} #/in-app: the hairline along the window's top edge`);
        // Wherever the words are drawn (the phone's In-app bar keeps no room for them), they sit inside this bar, over
        // none of its controls.
        if (!phn) assert.equal(now.words.length, 1, `${tag} #/in-app: the words once: ${JSON.stringify(now.words)}`);
        for (const w of now.words) {
          assert.deepEqual([w.text, w.word, w.live], ["Syncing 64%", "Syncing", "polite"], tag);
          assert.equal(w.head, "iac-h", `${tag} #/in-app: the words in the In-app bar: ${JSON.stringify(w)}`);
          assert.ok(w.box.top >= h.top && w.box.bottom <= h.bottom && w.box.left >= h.left && w.box.right <= h.right, `${tag} #/in-app: the words inside the bar: ${JSON.stringify({ w, h })}`);
          assert.deepEqual(await covers(app, w.box, IAC), [], `${tag} #/in-app: the words over the bar's controls`);
        }
        if (!phn) assert.equal(await app.run(`document.querySelector(${JSON.stringify(`${IAC} > .sy-st`)})?.nextElementSibling?.classList.contains('iac-tools') ?? false`), true, `${tag} #/in-app: the words just before the tools`);
        assert.ok(now.wide, `${tag} #/in-app: nothing wider than the window`);
        await noOrange(app, ".syb, .syb *, .sy-st, .sy-st *", `${tag} #/in-app`);
        if (SHOTS) await app.shot(join(SHOTS, `${tag}-in-app-syncing.png`));

        step(`${tag} #/in-app offline: one bar flush under the In-app bar, in its pane, Try again; nothing else said`);
        await show(app, { phase: "offline", initial: false });
        await app.until(`(() => { const c = ${CHROME}; return c.off.length ? c : null; })()`, 8_000).catch(async () => assert.fail(`${tag} #/in-app: no offline bar: ${JSON.stringify(await app.run(CHROME))}`));
        await sleep(300);
        const o = await app.run(CHROME);
        const oh = await headBox(IAC);
        assert.equal(o.off.length, 1, `${tag} #/in-app: one offline bar: ${JSON.stringify(o.off)}`);
        const ob = o.off[0];
        assert.deepEqual([ob.text, ob.live, ob.fixed], ["Offline", "polite", false], `${tag} #/in-app offline: ${JSON.stringify(ob)}`);
        assert.equal(await app.run(`!!document.querySelector('.scr.app > .main.iac > .iac-h + .sy-off:not([hidden])')`), true, `${tag} #/in-app offline: the In-app pane's own bar, right after its header`);
        assert.ok(Math.abs(ob.box.top - oh.bottom) <= 1, `${tag} #/in-app offline: flush under the bar (${oh.bottom}): ${JSON.stringify(ob.box)}`);
        assert.ok(ob.box.left >= oh.left - 1 && ob.box.right <= oh.right + 1, `${tag} #/in-app offline: within the pane: ${JSON.stringify({ ob, oh })}`);
        assert.deepEqual(ob.btn.map(([t]) => t), ["Try again"], tag);
        assert.ok(ob.btn[0][1] >= (coarse ? 44 : 32), `${tag} #/in-app offline: Try again a ${coarse ? "finger's" : "pointer's"} target: ${JSON.stringify(ob)}`);
        assert.ok(ob.btn[0][2] <= width - 12, `${tag} #/in-app offline: Try again on the gutter: ${JSON.stringify(ob)}`);
        assert.ok(Math.abs(oh.top - h.top) <= 1, `${tag} #/in-app offline: the bar stays put (${oh.top}, was ${h.top})`);
        assert.deepEqual(o.words, [], `${tag} #/in-app offline: no words`);
        assert.equal(o.bars.length, 0, `${tag} #/in-app offline: no hairline`);
        await noOrange(app, ".sy-off, .sy-off *", `${tag} #/in-app offline`);
        if (SHOTS) await app.shot(join(SHOTS, `${tag}-in-app-offline.png`));
        await show(app, null);

        if (!phn) {
          // The sidebar put away, a paid cloud session left running: the pill in each bar, after its name, before its
          // tools, snug against what follows it.
          const [fixture, says] = mode === "ink" ? ["ios", "iOS Sim"] : ["browser", "Cloud Browser"];
          await app.run(`__pill.sessions.fixture(${JSON.stringify(fixture)}).then(() => true)`);
          const ask = rows(app.hub, "ask").find((a) => a.state === "open")?.id;
          assert.ok(ask, `${tag}: an open ask in the demo`);
          for (const [where, short, head, who, tools, screen, ready] of [
            ["#/in-app", "in-app", IAC, ".iac-who", ".iac-tools", { kind: "in-app" }, `${IAC} > .iac-who`],
            ["Noor's chat", "chat", CC, ".ccwho", ".cctools", { kind: "chat", channel: "iMessage", contact: noor.id }, `${CC} > .ccwho`],
            ["Routines", "page", ".scr.app .rt-listpg > .u-bar", ".u-bar-who", ".u-bar-tools", { kind: "runs" }, ".scr.app .rt-listpg > .u-bar > .u-bar-tools > *"],
            ["an ask", "ask", `.scr.app .main.akv[data-ask="${ask}"] > .akv-nav`, ".u-cr", ".akv-end", { kind: "needs", ask }, `.scr.app .main.akv[data-ask="${ask}"] > .akv-a`],
          ]) {
            step(`${tag} ${where}: the ${fixture} session's pill after the name, before the tools, settled and syncing`);
            await app.run(`__pill.go({ project: null, screen: ${JSON.stringify(screen)} })`);
            await app.until(`[...document.querySelectorAll(${JSON.stringify(ready)})].some((e) => e.checkVisibility())`, 20_000).catch(async () => assert.fail(`${tag} ${where}: not drawn (${ready})`));
            await foldSidebar(app, true);
            for (const sync of [null, { phase: "history", initial: false, rows: 6512, totalRows: 10175 }]) {
              const what = `${tag} ${where} ${sync ? "syncing" : "settled"}`;
              await show(app, sync);
              const p = await app
                .until(`(() => { const p = ${PILL_PLACE(head, who, tools)}; return p && p.pill && (${!sync} || p.wordsAt >= 0 || p.wordsInTools) ? p : null; })()`, 8_000)
                .catch(async () => assert.fail(`${what}: no pill in the bar: ${JSON.stringify(await app.run(PILL_PLACE(head, who, tools)))}`));
              await sleep(350);
              const q = (await app.run(PILL_PLACE(head, who, tools))) ?? p;
              const J = JSON.stringify(q);
              assert.equal(q.pills, 1, `${what}: one pill on screen: ${J}`);
              assert.ok(q.text.includes(says), `${what}: the ${fixture} session's pill (${says}): ${J}`);
              assert.deepEqual(q.buttons.filter((b) => /\b(stop|lock)\b/i.test(b)), [], `${what}: no Stop or Lock on the pill's face: ${J}`);
              assert.ok(q.whoAt >= 0 && q.toolsAt >= 0, `${what}: the bar's ${who} and ${tools}: ${J}`);
              assert.equal(q.pillAt, q.whoAt + 1, `${what}: the pill right after ${who}: ${J}`);
              assert.ok(q.toolsAt > q.pillAt, `${what}: the pill before ${tools}, never after them: ${J}`);
              if (!sync) assert.deepEqual([q.wordsAt, q.wordsInTools], [-1, false], `${what}: no words while settled: ${J}`);
              else if (q.wordsInTools) assert.equal(q.toolsAt, q.pillAt + 1, `${what}: the pill just before the tools that hold the words: ${J}`);
              else assert.equal(q.wordsAt, q.pillAt + 1, `${what}: the pill just before the words: ${J}`);
              assert.ok(q.pill.top >= q.head.top && q.pill.bottom <= q.head.bottom && q.pill.left >= q.head.left && q.pill.right <= q.head.right, `${what}: the pill inside the bar: ${J}`);
              // A flat tone step, never a hairline round it: the capsule's own edge and a finger's drawn one (#51430).
              assert.deepEqual(q.edge, [0, 0], `${what}: no border on the pill (capsule, drawn): ${J}`);
              assert.ok(q.pill.left >= q.who.right - 1, `${what}: the pill past the name: ${J}`);
              if (q.tools) assert.ok(q.pill.right <= q.tools.left + 1, `${what}: the pill ends before the tools start: ${J}`);
              // An ask's end holds its keys, however it was opened, drawn for a mouse that hovers alone. With none it is gone,
              // taking no gap (#43050 m-b), and what stands last (the pill settled, the words syncing) ends on the bar's end
              // (M3, M4).
              if (short === "ask") {
                const mouse = await app.run(`matchMedia('(hover:hover) and (pointer:fine)').matches`);
                assert.equal(q.toolsDisplay, mouse ? "flex" : "none", `${what}: its ${tools} drawn for a mouse alone (${mouse}): ${J}`);
                if (!mouse && sync && !q.wordsInTools) assert.ok(q.words && Math.abs(q.end - q.words.right) <= 1, `${what}: the words last in the bar, on its end (${q.words && q.end - q.words.right}px short): ${J}`);
              }
              if (q.toolsEmpty) assert.equal(q.toolsDisplay, "none", `${what}: the empty ${tools} drawn: ${J}`);
              // Snug: what follows it (the words or the tools) a gap and a margin away, never the room split between them;
              // with nothing drawn after it, on the bar's end.
              if (q.next) assert.ok(q.next.left - q.pill.right >= 0 && q.next.left - q.pill.right <= 24, `${what}: the pill snug against what follows it (${q.next.left - q.pill.right}px): ${J}`);
              else assert.ok(Math.abs(q.end - q.pill.right) <= 1, `${what}: the pill last in the bar, on its end (${q.end - q.pill.right}px short): ${J}`);
              // A 44px bar (and its hairline): the drawn capsule 32 tall, 6px clear of its top and bottom.
              if (q.head.bottom - q.head.top >= 44) {
                assert.ok(Math.abs(q.drawn.bottom - q.drawn.top - 32) <= 1, `${what}: the drawn capsule 32 tall: ${J}`);
                assert.ok(q.drawn.top - q.head.top >= 5 && q.head.bottom - q.drawn.bottom >= 5, `${what}: the drawn capsule 6px clear of the bar's edges: ${J}`);
              }
              assert.ok(q.wide, `${what}: nothing wider than the window`);
              if (SHOTS) await app.shot(join(SHOTS, `${tag}-${short}-pill-${sync ? "syncing" : "settled"}.png`));
            }
            await show(app, null);
          }
          // #43050 N1/N2: the headers laid out on their own. An outcome's list (`.mh.omh`, a grid) and its list beside a
          // task (`.mh.lh.omh`): the pill in a column of its own after the title, before Find, Copy ID and More, on
          // their line (never auto-placed under them); the Assistant's bar: right before the model and Pre-approve,
          // after the tabs (never floating mid-bar); the Board's: after its spacer, before its buttons; a file
          // Expanded: before its right slot.
          const outcome = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1");
          assert.ok(outcome?.project, `${tag}: the demo's outcome Companion app v1`);
          const task = rows(app.hub, "item").find((i) => i.outcome === outcome.id);
          assert.ok(task, `${tag}: a task of Companion app v1, for its list beside a task`);
          // A task a thread has claimed, the only kind whose head has Find (Task.tsx `claimThread`).
          const paths = rows(app.hub, "outcome").find((o) => o.title === "Release paths tested end to end" && o.project === outcome.project);
          const held = paths && rows(app.hub, "item").find((i) => i.outcome === paths.id && i.claim?.thread);
          assert.ok(held, `${tag}: a claimed task of Release paths tested end to end, for its head's Find`);
          const file = seedTextDeliverable(app.hub, { name: `Pill notes ${tag}.md`, mime: "text/markdown", text: "# Launch notes\n\nWhat ships on Thursday, and what waits.\n", title: `Pill file ${tag}` });
          const OMH = ".scr.app .main.s10e.ocl > .mh.omh";
          const LH = ".scr.app .main.s10e.tko > .mh.lh.omh";
          const AMH = ".scr.app .main.asx .amh";
          const AB = ".scr.app .main.s10m > .ab-bar";
          const DLV = ".scr.app .dlv-bar";
          // More's right edge on the outcome's list, settled and syncing: where it stays when a task opens (#51430 Fix 1).
          const moreAt = {};
          for (const [where, short, project, screen, head, after, before, line, single, wraps = false, gap = null] of [
            ["an outcome's list", "outcome", outcome.project, { kind: "outcome", id: outcome.id }, OMH, "h1.tt", ".srch", ".omb", false, false, 8],
            ["an outcome's list beside a task", "outcome-task", outcome.project, { kind: "outcome", id: paths.id, item: held.id }, LH, ".tt", ".omc", ".omb", false, false, 8],
            ["the Assistant", "assistant", null, { kind: "assistant", tab: "approved" }, AMH, ".atabs", ".amm, .apreb", ".amm, .apreb", false, coarse],
            ["the Board", "board", app.world.projects[0], { kind: "board" }, AB, ".ab-grow", ".ab-seg, .ab-new-ch", ".ab-new-ch", true],
            ["a file Expanded", "file", file.project, { kind: "deliverable", id: file.deliverable }, DLV, ".dlv-bar-slot[data-slot=center]", ".dlv-bar-slot[data-slot=right]", ".dlv-bar-slot[data-slot=right] button", true],
          ]) {
            step(`${tag} ${where}: the ${fixture} session's pill after ${after}, before ${before}, settled and syncing`);
            await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: ${JSON.stringify(screen)} })`);
            await app.until(`[...document.querySelectorAll(${JSON.stringify(`${head} > :is(${before})`)})].some((e) => e.checkVisibility())`, 30_000).catch(async () => assert.fail(`${tag} ${where}: not drawn (${head} > ${before})`));
            await foldSidebar(app, true);
            for (const sync of [null, { phase: "history", initial: false, rows: 6512, totalRows: 10175 }]) {
              const what = `${tag} ${where} ${sync ? "syncing" : "settled"}`;
              await show(app, sync);
              await app
                .until(`(() => { const p = ${PILL_AT(head, after, before, line)}; return p && p.pill ? p : null; })()`, 8_000)
                .catch(async () => assert.fail(`${what}: no pill in the bar: ${JSON.stringify(await app.run(PILL_AT(head, after, before, line)))}`));
              await sleep(350);
              const q = await app.run(PILL_AT(head, after, before, line));
              const J = JSON.stringify(q);
              assert.equal(q.pills, 1, `${what}: one pill on screen: ${J}`);
              assert.ok(q.text.includes(says), `${what}: the ${fixture} session's pill (${says}): ${J}`);
              assert.deepEqual(q.buttons.filter((b) => /\b(stop|lock)\b/i.test(b)), [], `${what}: no Stop or Lock on the pill's face: ${J}`);
              // In the reading and tab order: after what it follows, right before the header's own tools.
              assert.ok(q.afterAt >= 0 && q.beforeAt >= 0, `${what}: the bar's ${after} and ${before}: ${J}`);
              assert.ok(q.pillAt > q.afterAt, `${what}: the pill after ${after}: ${J}`);
              assert.equal(q.beforeAt, q.pillAt + 1, `${what}: the pill right before ${before}: ${J}`);
              // Drawn there too: inside the bar, past what it follows, ending before the tools, snug against them.
              assert.ok(q.pill.top >= q.head.top - 6 && q.pill.bottom <= q.head.bottom + 6 && q.pill.left >= q.head.left && q.pill.right <= q.head.right, `${what}: the pill inside the bar: ${J}`);
              if (q.after) assert.ok(q.pill.left >= q.after.right - 1, `${what}: the pill past ${after}: ${J}`);
              assert.ok(q.before, `${what}: ${before} drawn: ${J}`);
              assert.ok(q.line, `${what}: ${line} drawn: ${J}`);
              assert.deepEqual(q.edge, [0, 0], `${what}: no border on the pill (capsule, drawn; #51430): ${J}`);
              const mid = (b) => (b.top + b.bottom) / 2;
              // A finger's Find in an outcome's head is a 44 press, inline or on its own row (#51430 n-5).
              if (short === "outcome" && coarse) assert.ok(q.before.bottom - q.before.top >= 44, `${what}: Find a finger's 44 (${q.before.bottom - q.before.top}px): ${J}`);
              // An outcome's head, Find on its own row (the 834 tablet) or inline: the title never broken inside a word
              // (P2-A, the 834 tablet syncing among them), the words level with More, whatever the title's lines (M-a,
              // #48732 m-2).
              if (short.startsWith("outcome")) {
                assert.deepEqual(await app.run(TITLE_BREAKS(`${head} > .tt`)), [], `${what}: a word of the title broken in two: ${J}`);
                if (sync && q.words) assert.ok(Math.abs(mid(q.words) - mid(q.line)) <= 2, `${what}: the words level with More (M-a): ${J}`);
                // The head's 16px end gutter, the list's alone and beside a task alike: what it draws last (More, or the
                // sync's words) ends 16px inside the pane, never on its edge, and More stays put when a task opens
                // (#51430 Fix 1).
                const e = await app.run(HEAD_END(head));
                geom({ at: `${tag} ${short} ${sync ? "syncing" : "settled"}`, width, end: e, more: q.line });
                assert.ok(e && Math.abs(e.pane - e.last - 16) <= 1, `${what}: the head's last (${e && e.lastIs}) 16px inside the pane (${e && e.pane - e.last}px): ${JSON.stringify({ e, q })}`);
                assert.match(e.lastIs, sync && q.words ? /^sy-st/ : /\bomb\b/, `${what}: that last is ${sync && q.words ? "the words" : "More"}: ${JSON.stringify(e)}`);
                const k = sync ? "syncing" : "settled";
                if (short === "outcome") moreAt[k] = q.line.right;
                else if (moreAt[k] != null) assert.ok(Math.abs(q.line.right - moreAt[k]) <= 1, `${what}: More where the list alone keeps it (${q.line.right} vs ${moreAt[k]}): ${J}`);
                // A finger's first row: Back and Copy ID a 32 circle in their 44s, Copy ID and More edge to edge.
                if (coarse) row1Holds(await app.run(ROW1(head)), what);
              }
              // The open task's own head, under the outcome's: its More holds its dots on the line the outcome's More
              // keeps (settled; syncing, the words stand after that one), a finger's as a mouse's; its Find and Copy ID a
              // 32 circle in their 44s, Copy ID and More edge to edge (itm_01MAFNVVV9HYK9BG1X1F2BHRJ1); and Close task over
              // them on that same line, its circle theirs.
              if (short === "outcome-task") {
                const t = await app.until(`(() => { const t = ${TASK_HEAD}; return t?.find ? t : null; })()`, 8_000).catch(async () => assert.fail(`${what}: no Find in a claimed task's head: ${JSON.stringify(await app.run(TASK_HEAD))}`));
                const T = JSON.stringify(t);
                geom({ at: `${what} task head`, t });
                assert.ok(t?.more && t.copy && t.headMore, `${what}: the task's Copy ID and More, and the outcome's More: ${T}`);
                if (!sync) assert.ok(Math.abs(t.more.dotsX - t.headMore.dotsX) <= 1, `${what}: the task's More under the outcome's (${t.more.dotsX} vs ${t.headMore.dotsX}): ${T}`);
                assert.ok(t.more.right <= t.end + 1 && t.over <= 0, `${what}: the task's More inside its head: ${T}`);
                if (coarse) {
                  assert.deepEqual([t.more.width, t.more.height], [44, 44], `${what}: the task's More a 44 square: ${T}`);
                  assert.ok(Math.abs(t.more.left - t.copy.right) <= 1, `${what}: the task's Copy ID and More edge to edge (${t.more.left - t.copy.right}px): ${T}`);
                  assert.ok(t.close, `${what}: Close task drawn: ${T}`);
                  assert.ok(Math.abs(t.close.dotsX - t.more.dotsX) <= 1, `${what}: Close task over the task's More (${t.close.dotsX} vs ${t.more.dotsX}): ${T}`);
                  for (const k of ["find", "copy", "close"]) assert.deepEqual([t[k].width, t[k].height, t[k].border, t[k].clip], [44, 44, 6, "padding-box"], `${what}: the task's ${k} a 32 circle in its 44: ${T}`);
                }
              }
              // The Assistant's bar under a finger: every control's face the pill's own 32, on its line.
              if (short === "assistant" && coarse) {
                const bar = await app.run(ASX_BAR);
                geom({ at: `${what} bar`, bar, drawn: q.drawn });
                asxBarHolds(bar, q.drawn, what);
              }
              if (q.before.top >= q.pill.bottom - 1 && short === "outcome") {
                // An outcome's head with a finger under 800px of pane (an iPad in portrait): Find on a row of its own,
                // edge to edge; the pill on the first, level with More.
                assert.ok(coarse, `${what}: Find under the pill with a mouse at this width: ${J}`);
                assert.ok(Math.abs(q.before.left - q.start) <= 1 && Math.abs(q.before.right - q.end) <= 1, `${what}: Find edge to edge on its own row: ${J}`);
                assert.ok(Math.abs(mid(q.drawn) - mid(q.line)) <= 2, `${what}: the pill's capsule level with ${line}: ${J}`);
                // Its row 12px under the first (the first row's floor: the title's, the pill's drawn capsule's), and room
                // under it before what follows, never 4px (#51430 Fix 2).
                const f = await app.run(FIND_NEXT(head));
                const above = q.before.top - Math.max(q.after?.bottom ?? 0, q.drawn.bottom);
                geom({ at: `${tag} ${short} ${sync ? "syncing" : "settled"} find`, width, above, below: f && f.next != null ? f.next - f.bottom : null, f });
                assert.ok(Math.abs(above - 12) <= 1, `${what}: Find's row 12px under the first (${above}px): ${JSON.stringify({ f, q })}`);
                assert.ok(f && f.next != null && f.next - f.bottom >= 7, `${what}: room under Find before ${f && f.nextIs} (${f && f.next - f.bottom}px), never 4: ${JSON.stringify({ f, q })}`);
              } else if (q.before.top >= q.pill.bottom - 1) {
                // Wrapped (the Assistant's bar on a tablet, a long session name): the tools on the next row, the pill
                // and they each at their row's end, never one stranded at its start.
                assert.ok(wraps, `${what}: ${before} wrapped under the pill: ${J}`);
                assert.ok(Math.abs(q.end - q.pill.right) <= 1, `${what}: the pill at its row's end (${q.end - q.pill.right}px short): ${J}`);
                // Read at the plus's face: its 44 square reaches 6px past the bar (tablet-touch.css).
                assert.ok(Math.abs(q.end - (q.lastRight - 6)) <= 1, `${what}: the wrapped tools at their row's end (${q.end - (q.lastRight - 6)}px short): ${J}`);
              } else {
                assert.ok(q.before.left - q.pill.right >= 0 && q.before.left - q.pill.right <= 24, `${what}: the pill snug against ${before} (${q.before.left - q.pill.right}px): ${J}`);
                if (gap !== null) assert.ok(Math.abs(q.before.left - q.pill.right - gap) <= 1, `${what}: the pill ${gap}px from ${before} (${q.before.left - q.pill.right}px): ${J}`);
                // Level with the header's controls (an outcome's grid: its first line, never a row of its own under it).
                assert.ok(Math.abs(mid(q.drawn) - mid(q.line)) <= 2, `${what}: the pill's capsule level with ${line} (${mid(q.drawn)} vs ${mid(q.line)}): ${J}`);
              }
              if (single && q.head.bottom - q.head.top >= 44) {
                assert.ok(Math.abs(q.drawn.bottom - q.drawn.top - 32) <= 1, `${what}: the drawn capsule 32 tall: ${J}`);
                assert.ok(q.drawn.top - q.head.top >= 5 && q.head.bottom - q.drawn.bottom >= 5, `${what}: the drawn capsule 6px clear of the bar's edges: ${J}`);
              }
              assert.ok(q.wide, `${what}: nothing wider than the window`);
              if (SHOTS) await app.shot(join(SHOTS, `${tag}-${short}-pill-${sync ? "syncing" : "settled"}.png`));
            }
            await show(app, null);
          }
          // P2-1, P2-2, P2-A, M-a, M-b: an outcome's list in a narrowed pane (a split, a narrow window), the pill on, with
          // a mouse and a finger. Under 720px of pane Find takes a row of its own, edge to edge; above, it stays on the
          // first row 8px after the pill. Either way the title keeps its floor and never breaks inside a word (the pill
          // gives up its name's room instead, ellipsized), the sync's words stay whole and level with More, and nothing
          // is wider than the pane. The pane is narrowed as a split narrows it (its own width), the window left as is.
          {
            await app.run(`__pill.go({ project: ${JSON.stringify(outcome.project)}, screen: ${JSON.stringify({ kind: "outcome", id: outcome.id })} })`);
            await app.until(`[...document.querySelectorAll(${JSON.stringify(`${OMH} > .srch`)})].some((e) => e.checkVisibility())`, 30_000);
            await foldSidebar(app, true);
            for (const pane of [790, 760, 600, 520, 440]) {
              const PANE = `(() => { const m = document.querySelector('.scr.app.r27 > .main.ocl'); if (!m) return null; m.style.width = m.style.maxWidth = '${pane}px'; m.style.justifySelf = 'start'; m.style.flex = 'none'; return Math.round(m.getBoundingClientRect().width); })()`;
              assert.equal(await app.run(PANE), pane, `${tag}: the outcome's pane narrowed to ${pane}px`);
              for (const sync of [null, { phase: "history", initial: false, rows: 6512, totalRows: 10175 }]) {
                const what = `${tag} an outcome's list in a ${pane}px pane ${sync ? "syncing" : "settled"}`;
                step(what);
                await show(app, sync);
                await app.until(`(() => { const p = ${PILL_AT(OMH, "h1.tt", ".srch", ".omb")}; return p && p.pill ? p : null; })()`, 8_000).catch(async () => assert.fail(`${what}: no pill: ${JSON.stringify(await app.run(PILL_AT(OMH, "h1.tt", ".srch", ".omb")))}`));
                await sleep(350);
                const q = await app.run(PILL_AT(OMH, "h1.tt", ".srch", ".omb"));
                const n = await app.run(`(() => {
                  const h = [...document.querySelectorAll(${JSON.stringify(OMH)})].find((e) => e.checkVisibility());
                  const m = document.querySelector('.scr.app.r27 > .main.ocl'), ms = getComputedStyle(m);
                  const b = (e) => { if (!e || !e.checkVisibility()) return null; const r = e.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right), width: Math.round(r.width), height: Math.round(r.height) }; };
                  const cs = getComputedStyle(h), r = h.getBoundingClientRect();
                  return { cw: Math.round(m.clientWidth - parseFloat(ms.paddingLeft) - parseFloat(ms.paddingRight)), pane: b(m), start: Math.round(r.left + parseFloat(cs.paddingLeft)), end: Math.round(r.right - parseFloat(cs.paddingRight)), over: h.scrollWidth - h.clientWidth, title: b(h.querySelector(':scope > h1.tt')), srch: b(h.querySelector(':scope > .srch')), omc: b(h.querySelector(':scope > .omc')), trail: b(m.querySelector(':scope > .u-cr')), more: b(h.querySelector(':scope > .ib.omb')), moreIc: b(h.querySelector(':scope > .ib.omb > svg')), words: b(h.querySelector(':scope > .sy-st')), name: b(h.querySelector(':scope > .scp-at .scp-b > .scp-n')), wordsCut: (() => { const w = h.querySelector(':scope > .sy-st'); return !!w && w.scrollWidth > w.clientWidth + 1; })(), breaks: ${TITLE_BREAKS(`${OMH} > h1.tt`)} };
                })()`);
                const J = JSON.stringify({ q, n });
                const mid = (b) => (b.top + b.bottom) / 2;
                assert.equal(q.pills, 1, `${what}: one pill on screen: ${J}`);
                assert.equal(q.beforeAt, q.pillAt + 1, `${what}: the pill still right before Find in the reading order: ${J}`);
                // The title keeps its floor and never breaks inside a word (P2-A); the pill keeps its name (ellipsized at
                // worst, never to nothing) and stays inside the header.
                if (pane === 600 && !sync) assert.ok(n.title.width >= 180, `${what}: the title keeps its room (${n.title.width}px): ${J}`);
                assert.ok(n.title.width >= 139, `${what}: the title keeps its floor (${n.title.width}px): ${J}`);
                assert.deepEqual(n.breaks, [], `${what}: a word of the title broken in two: ${J}`);
                assert.ok(n.name && n.name.width >= 24, `${what}: the pill keeps some of its name (${n.name && n.name.width}px): ${J}`);
                assert.ok(q.pill.left >= n.start - 1 && q.pill.right <= n.end + 1, `${what}: the pill inside the header: ${J}`);
                assert.deepEqual(q.edge, [0, 0], `${what}: no border on the pill (capsule, drawn; #51430): ${J}`);
                if (coarse) {
                  // A finger's Find a 44 press, inline or on its own row (#51430 n-5); on a row of its own, under every
                  // press of the rows above it (Copy ID, More, the pill), never over them.
                  assert.ok(n.srch && n.srch.height >= 44, `${what}: Find a finger's 44 (${n.srch && n.srch.height}px): ${J}`);
                  if (n.cw < 800) assert.ok(n.srch.top >= Math.max(n.omc.bottom, q.line.bottom, q.pill.bottom), `${what}: Find's press under the rows above, never over them (${n.srch.top - Math.max(n.omc.bottom, q.line.bottom, q.pill.bottom)}px): ${J}`);
                  // The trail over the head, on its start line, its press clear of the first row's; More's dots held 7px in from its end,
                  // its square inside the head.
                  assert.ok(n.trail && Math.abs(n.trail.left - n.start) <= 1 && n.trail.bottom <= n.omc.top + 1, `${what}: the trail over the head, on its start line: ${J}`);
                  assert.ok(n.more && n.moreIc && Math.abs(n.more.right - n.moreIc.right - 7) <= 1 && n.more.right <= n.end + 1, `${what}: More's dots 7px in from its end, its square inside the head: ${J}`);
                  // Copy ID a 32 circle in its 44, Copy ID and More edge to edge; Find on a row of its own
                  // 12px under the row above it (#51430 Fix 2, 3, 4).
                  row1Holds(await app.run(ROW1(OMH)), what);
                  if (n.cw < 800) {
                    const f = await app.run(FIND_NEXT(OMH));
                    const above = n.srch.top - Math.max(n.title.bottom, q.drawn.bottom);
                    geom({ at: `${tag} outcome ${pane} ${sync ? "syncing" : "settled"} find`, cw: n.cw, above, below: f && f.next != null ? f.next - f.bottom : null, f });
                    assert.ok(Math.abs(above - 12) <= 1, `${what}: Find's row 12px under the row above it (${above}px): ${JSON.stringify({ f, J })}`);
                    if (f && f.next != null) assert.ok(f.next - f.bottom >= 7, `${what}: room under Find before ${f.nextIs} (${f.next - f.bottom}px), never 4: ${JSON.stringify({ f, J })}`);
                  }
                }
                if (sync) {
                  assert.ok(n.words, `${what}: the words drawn: ${J}`);
                  assert.equal(n.wordsCut, false, `${what}: the words whole, never cut: ${J}`);
                  assert.ok(n.words.right <= n.end + 1, `${what}: the words inside the header: ${J}`);
                }
                if (n.cw < (coarse ? 600 : 480)) {
                  // A narrow pane: the first row the title, Copy ID and More; the pill on the second at its start, the
                  // words (syncing) at its end, level with it and clear of it; Find on the third, edge to edge.
                  assert.ok(q.drawn.top >= q.line.bottom - 6 && Math.abs(q.pill.left - n.start) <= 1, `${what}: the pill on a row of its own at its start (${n.cw}px of pane): ${J}`);
                  assert.ok(n.title.right <= n.omc.left + 1, `${what}: the title before Copy ID: ${J}`);
                  assert.ok(n.srch && n.srch.top >= q.drawn.bottom && Math.abs(n.srch.left - n.start) <= 1 && Math.abs(n.srch.right - n.end) <= 1, `${what}: Find on the row under the pill, edge to edge: ${J}`);
                  if (sync) assert.ok(Math.abs(n.words.right - n.end) <= 1 && Math.abs(mid(n.words) - mid(q.drawn)) <= 2 && n.words.left >= q.pill.right + 8, `${what}: the words at the pill's row's end, level with it, clear of it: ${J}`);
                  // Every press its own (#48732 m-1): the pill's 44px press (a finger's reaches 6px past its row) under
                  // the first row's presses (Copy ID, More, a finger's 6px past theirs too), never over them, and
                  // Find under the pill's. The row gap (12px under a finger) keeps them edge to edge at closest.
                  assert.ok(n.trail, `${what}: the trail drawn (the sidebar folded away): ${J}`);
                  assert.ok(q.pill.top >= n.omc.bottom && q.pill.top >= q.line.bottom, `${what}: the pill's press under Copy ID's and More's, never over them (${q.pill.top - Math.max(n.omc.bottom, q.line.bottom)}px): ${J}`);
                  assert.ok(n.srch.top >= q.pill.bottom, `${what}: Find under the pill's press, never over it (${n.srch.top - q.pill.bottom}px): ${J}`);
                } else {
                  assert.ok(Math.abs(mid(q.drawn) - mid(q.line)) <= 2, `${what}: the pill level with More: ${J}`);
                  assert.ok(n.title.right <= q.pill.left + 1, `${what}: the title before the pill: ${J}`);
                  if (sync) assert.ok(n.words.left >= q.line.right && Math.abs(mid(n.words) - mid(q.line)) <= 2, `${what}: the words on the first row after More, level with it (M-a): ${J}`);
                  if (n.cw < (coarse ? 800 : 720)) {
                    // Find on a row of its own, under the first, edge to edge (no indent); the pill 8px from Copy ID.
                    assert.ok(n.srch && n.srch.top >= q.pill.bottom - 6, `${what}: Find on its own row under the pill (${n.cw}px of pane): ${J}`);
                    assert.ok(Math.abs(n.srch.left - n.start) <= 1 && Math.abs(n.srch.right - n.end) <= 1, `${what}: Find edge to edge (${n.srch.left - n.start}px in, ${n.end - n.srch.right}px short): ${J}`);
                    assert.ok(n.omc && Math.abs(n.omc.left - q.pill.right - 8) <= 1, `${what}: the pill 8px from Copy ID (${n.omc && n.omc.left - q.pill.right}px): ${J}`);
                  } else {
                    // Find on the first row, 8px after the pill, level with More.
                    assert.ok(n.srch && Math.abs(mid(n.srch) - mid(q.line)) <= 6 && Math.abs(n.srch.left - q.pill.right - 8) <= 1, `${what}: Find on the first row, 8px after the pill (${n.cw}px of pane): ${J}`);
                  }
                }
                assert.ok(n.over <= 0 && q.wide, `${what}: nothing wider than the header (${n.over}px) or the window: ${J}`);
                if (SHOTS) await app.shot(join(SHOTS, `${tag}-outcome-${pane}-pill-${sync ? "syncing" : "settled"}.png`));
              }
              await show(app, null);
            }
            await app.run(`(() => { const m = document.querySelector('.scr.app.r27 > .main.ocl'); if (m) for (const k of ['width', 'maxWidth', 'justifySelf', 'flex']) m.style[k] = ''; return true; })()`);
          }
          // #51168 mi-2: the list beside a task (`.mh.lh.omh`) in a pane under 600px with a finger, where its head is the
          // task's (the task's title, its Copy ID and menu): the pill on a row of its own at its start, the sync's
          // words at its end level with its capsule, every press its own (the pill's under the first row's, the list's
          // panes under the pill's), the title at its floor and never broken inside a word, nothing wider than the head.
          if (coarse) {
            const TKO = ".scr.app.r27 > .main.tko";
            await app.run(`__pill.go({ project: ${JSON.stringify(outcome.project)}, screen: ${JSON.stringify({ kind: "outcome", id: outcome.id, item: task.id })} })`);
            await app.until(`[...document.querySelectorAll(${JSON.stringify(LH)})].some((e) => e.checkVisibility())`, 30_000);
            await foldSidebar(app, true);
            for (const pane of [520, 440]) {
              const PANE = `(() => { const m = document.querySelector(${JSON.stringify(TKO)}); if (!m) return null; m.style.width = m.style.maxWidth = '${pane}px'; m.style.justifySelf = 'start'; m.style.flex = 'none'; return Math.round(m.getBoundingClientRect().width); })()`;
              assert.equal(await app.run(PANE), pane, `${tag}: the task's pane narrowed to ${pane}px`);
              await app.until(`[...document.querySelectorAll(${JSON.stringify(`${LH} > .omc.tbc`)})].some((e) => e.checkVisibility())`, 8_000).catch(async () => assert.fail(`${tag} ${pane}px: the task's Copy ID not in the list's head`));
              for (const sync of [null, { phase: "history", initial: false, rows: 6512, totalRows: 10175 }]) {
                const what = `${tag} the list beside a task in a ${pane}px pane ${sync ? "syncing" : "settled"}`;
                step(what);
                await show(app, sync);
                const AT = PILL_AT(LH, ".tt", ".omc.tbc", ".omb.tbm .ib");
                await app.until(`(() => { const p = ${AT}; return p && p.pill && (${!sync} || p.words) ? p : null; })()`, 8_000).catch(async () => assert.fail(`${what}: no pill: ${JSON.stringify(await app.run(AT))}`));
                await sleep(350);
                const q = await app.run(AT);
                const n = await app.run(`(() => {
                  const h = [...document.querySelectorAll(${JSON.stringify(LH)})].find((e) => e.checkVisibility());
                  const m = document.querySelector(${JSON.stringify(TKO)}), ms = getComputedStyle(m);
                  const b = (e) => { if (!e || !e.checkVisibility()) return null; const r = e.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right), width: Math.round(r.width), height: Math.round(r.height) }; };
                  const cs = getComputedStyle(h), r = h.getBoundingClientRect();
                  return { cw: Math.round(m.clientWidth - parseFloat(ms.paddingLeft) - parseFloat(ms.paddingRight)), pane: b(m), start: Math.round(r.left + parseFloat(cs.paddingLeft)), end: Math.round(r.right - parseFloat(cs.paddingRight)), over: h.scrollWidth - h.clientWidth, title: b(h.querySelector(':scope > .tt')), omc: b(h.querySelector(':scope > .omc.tbc')), trail: b(m.querySelector(':scope > .u-cr')), more: b(h.querySelector(':scope > .omb.tbm > .ib')), moreIc: b(h.querySelector(':scope > .omb.tbm > .ib > svg')), sp: b(m.querySelector(':scope > .sp')), words: b(h.querySelector(':scope > .sy-st')), name: b(h.querySelector(':scope > .scp-at .scp-b > .scp-n')), wordsCut: (() => { const w = h.querySelector(':scope > .sy-st'); return !!w && w.scrollWidth > w.clientWidth + 1; })(), breaks: ${TITLE_BREAKS(`${LH} > .tt`)} };
                })()`);
                const J = JSON.stringify({ q, n });
                const mid = (b) => (b.top + b.bottom) / 2;
                assert.ok(n.cw < 600, `${what}: a pane under 600px (${n.cw}px): ${J}`);
                assert.equal(q.pills, 1, `${what}: one pill on screen: ${J}`);
                assert.ok(q.afterAt >= 0 && q.pillAt > q.afterAt && q.beforeAt === q.pillAt + 1, `${what}: the pill after the title, right before the task's Copy ID in the reading order: ${J}`);
                assert.deepEqual(q.edge, [0, 0], `${what}: no border on the pill (capsule, drawn; #51430): ${J}`);
                assert.ok(n.title && n.title.width >= 139, `${what}: the title keeps its floor (${n.title && n.title.width}px): ${J}`);
                assert.deepEqual(n.breaks, [], `${what}: a word of the title broken in two: ${J}`);
                assert.ok(n.name && n.name.width >= 24, `${what}: the pill keeps some of its name (${n.name && n.name.width}px): ${J}`);
                // Row 2: the pill at its start, the words (syncing) at its end, level with its capsule and clear of it.
                assert.ok(q.drawn.top >= q.line.bottom - 6 && Math.abs(q.pill.left - n.start) <= 1, `${what}: the pill on a row of its own at its start: ${J}`);
                assert.ok(q.pill.right <= n.end + 1, `${what}: the pill inside the head: ${J}`);
                if (sync) {
                  assert.ok(n.words, `${what}: the words drawn: ${J}`);
                  assert.equal(n.wordsCut, false, `${what}: the words whole, never cut: ${J}`);
                  assert.ok(Math.abs(n.words.right - n.end) <= 1 && Math.abs(mid(n.words) - mid(q.drawn)) <= 2 && n.words.left >= q.pill.right + 8, `${what}: the words at the pill's row's end, level with it, clear of it: ${J}`);
                }
                // Every press its own: the pill's 44 under Copy ID's and the menu's (each 6px past the first row),
                // and the list's panes under the pill's.
                assert.ok(n.trail && n.omc && n.more, `${what}: the trail, Copy ID and the menu drawn: ${J}`);
                assert.ok(q.pill.top >= Math.max(n.omc.bottom, n.more.bottom), `${what}: the pill's press under the first row's, never over them (${q.pill.top - Math.max(n.omc.bottom, n.more.bottom)}px): ${J}`);
                assert.ok(n.sp && n.sp.top >= q.pill.bottom, `${what}: the panes under the pill's press (${n.sp && n.sp.top - q.pill.bottom}px): ${J}`);
                // The trail over the head, on its start line, its press clear of the first row's; the menu's
                // dots 7px in from its end, its square inside the head.
                assert.ok(Math.abs(n.trail.left - n.start) <= 1 && n.trail.bottom <= Math.min(n.omc.top, n.more.top) + 1, `${what}: the trail over the head, on its start line: ${J}`);
                assert.ok(n.moreIc && Math.abs(n.more.right - n.moreIc.right - 7) <= 1 && n.more.right <= n.end + 1, `${what}: the menu's dots 7px in from its end, its square inside the head: ${J}`);
                // The head's 16px end gutter (#51430 Fix 1): the menu (settled) or the words (syncing) end 16px inside
                // the pane, never on its edge; Back and Copy ID a 32 circle in their 44s, Copy ID and the menu edge to
                // edge (Fix 3, 4).
                const e = await app.run(HEAD_END(LH));
                geom({ at: `${tag} outcome-task ${pane} ${sync ? "syncing" : "settled"}`, cw: n.cw, end: e, more: n.more, words: n.words });
                assert.ok(e && Math.abs(e.pane - e.last - 16) <= 1 && Math.abs(e.pane - n.end - 16) <= 1, `${what}: the head's last (${e && e.lastIs}) 16px inside the pane (${e && e.pane - e.last}px): ${JSON.stringify({ e, J })}`);
                assert.ok(Math.abs(e.pane - (sync ? n.words.right : n.more.right) - 16) <= 1, `${what}: ${sync ? "the words" : "the menu"} 16px inside the pane: ${J}`);
                row1Holds(await app.run(ROW1(LH)), what);
                assert.ok(n.over <= 0 && q.wide, `${what}: nothing wider than the head (${n.over}px) or the window: ${J}`);
                if (SHOTS) await app.shot(join(SHOTS, `${tag}-outcome-task-${pane}-pill-${sync ? "syncing" : "settled"}.png`));
              }
              await show(app, null);
            }
            await app.run(`(() => { const m = document.querySelector(${JSON.stringify(TKO)}); if (m) for (const k of ['width', 'maxWidth', 'justifySelf', 'flex']) m.style[k] = ''; return true; })()`);
          }
          // #51430 Step 4 (Review 1 M-3, Opus #4): an iPad in landscape (1194x834, a finger): the outcome's list with the
          // sidebar folded away (the pill and Find inline on the first row, settled and syncing) and out (the pill in the
          // sidebar's foot, `.sft`); and More's menu open on a finger's outcome head, its 32 circle round its dots, in
          // portrait and in landscape.
          if (coarse) {
            const HEAD_MORE = `${OMH} > .ib.omb`;
            const menuShown = `[...document.querySelectorAll('[data-slot=menu-content] .mi')].some((m) => m.checkVisibility())`;
            // The task's own More (`item`), its menu opened the same, beside the outcome's list.
            const TASK_MORE = `.scr.app .main.s10e.tko .tkd > .ih > .mw > .ib`;
            const moreOpen = async (at, item = null) => {
              const MORE = item ? TASK_MORE : HEAD_MORE;
              const what = `${tag} ${at}: the ${item ? "task" : "outcome"}'s More open`;
              step(what);
              await show(app, null);
              await app.run(`__pill.go({ project: ${JSON.stringify(outcome.project)}, screen: ${JSON.stringify({ kind: "outcome", id: outcome.id, ...(item ? { item } : {}) })} })`);
              await app.until(`[...document.querySelectorAll(${JSON.stringify(MORE)})].some((e) => e.checkVisibility())`, 30_000);
              await foldSidebar(app, true);
              await app.run(`(document.querySelector(${JSON.stringify(MORE)}).click(), true)`);
              await app.until(menuShown, 5_000).catch(() => assert.fail(`${what}: the menu not open`));
              await sleep(350);
              const o = await app.run(`(() => {
                const b = document.querySelector(${JSON.stringify(MORE)}), a = getComputedStyle(b, '::after');
                const r = b.getBoundingClientRect(), i = b.querySelector('svg').getBoundingClientRect();
                return { expanded: b.getAttribute('aria-expanded'), content: a.content, w: parseFloat(a.width), h: parseFloat(a.height), radius: parseFloat(a.borderTopLeftRadius), ground: getComputedStyle(b).backgroundColor, press: [Math.round(r.width), Math.round(r.height)], ring: [r.right - parseFloat(a.right) - parseFloat(a.width) / 2, r.top + parseFloat(a.top) + parseFloat(a.height) / 2], at: [a.top, a.right], icon: [(i.left + i.right) / 2, (i.top + i.bottom) / 2] };
              })()`);
              const J = JSON.stringify(o);
              geom({ at: what, more: o });
              assert.equal(o.expanded, "true", `${what}: More open: ${J}`);
              assert.deepEqual(o.press, [44, 44], `${what}: More's press a 44 square: ${J}`);
              assert.ok(o.content !== "none" && o.w === 32 && o.h === 32 && o.radius >= 16, `${what}: its open circle drawn 32 round: ${J}`);
              assert.equal(o.ground, "rgba(0, 0, 0, 0)", `${what}: no square ground behind the circle: ${J}`);
              assert.ok(Math.abs(o.icon[0] - o.ring[0]) <= 1 && Math.abs(o.icon[1] - o.ring[1]) <= 1, `${what}: the circle round the dots: ${J}`);
              if (SHOTS) await app.shot(join(SHOTS, `${tag}-${at.split(" ")[0]}-${item ? "task" : "outcome"}-more-open.png`));
              await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
              await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
              await app.until(`!(${menuShown})`, 5_000).catch(async () => { await app.run(`(document.querySelector(${JSON.stringify(MORE)}).click(), true)`); await app.until(`!(${menuShown})`, 5_000); });
            };
            await moreOpen("portrait 834x1194");
            await moreOpen("portrait 834x1194", task.id);
            await app.send("Emulation.setDeviceMetricsOverride", { width: 1194, height: 834, deviceScaleFactor: 2, mobile: true });
            try {
              await app.until(`innerWidth === 1194 && matchMedia('(pointer: coarse)').matches`, 5_000);
              await app.run(`__pill.go({ project: ${JSON.stringify(outcome.project)}, screen: ${JSON.stringify({ kind: "outcome", id: outcome.id })} })`);
              await app.until(`[...document.querySelectorAll(${JSON.stringify(`${OMH} > .srch`)})].some((e) => e.checkVisibility())`, 30_000);
              for (const fold of [true, false]) {
                await foldSidebar(app, fold);
                for (const sync of [null, { phase: "history", initial: false, rows: 6512, totalRows: 10175 }]) {
                  const what = `${tag} an iPad in landscape (1194x834), the outcome's list, the sidebar ${fold ? "folded away" : "out"}, ${sync ? "syncing" : "settled"}`;
                  step(what);
                  await show(app, sync);
                  const mid = (b) => (b.top + b.bottom) / 2;
                  if (fold) {
                    const AT = PILL_AT(OMH, "h1.tt", ".srch", ".omb");
                    await app.until(`(() => { const p = ${AT}; return p && p.pill && (${!sync} || p.words) ? p : null; })()`, 8_000).catch(async () => assert.fail(`${what}: no pill: ${JSON.stringify(await app.run(AT))}`));
                    await sleep(350);
                    const q = await app.run(AT);
                    const e = await app.run(HEAD_END(OMH));
                    const J = JSON.stringify({ q, e });
                    geom({ at: what, find: q.before, pill: q.pill, more: q.line, end: e });
                    assert.equal(q.pills, 1, `${what}: one pill on screen: ${J}`);
                    assert.deepEqual(q.edge, [0, 0], `${what}: no border on the pill: ${J}`);
                    assert.equal(q.beforeAt, q.pillAt + 1, `${what}: the pill right before Find: ${J}`);
                    // The first row: the title, the pill, Find 8px after it (a finger's 44, level with More), Copy ID, More.
                    assert.ok(q.before.top < q.drawn.bottom && Math.abs(mid(q.before) - mid(q.line)) <= 1, `${what}: Find inline on the first row, level with More: ${J}`);
                    assert.ok(q.before.bottom - q.before.top >= 44, `${what}: Find a finger's 44: ${J}`);
                    assert.ok(Math.abs(q.before.left - q.pill.right - 8) <= 1, `${what}: Find 8px after the pill (${q.before.left - q.pill.right}px): ${J}`);
                    assert.ok(Math.abs(mid(q.drawn) - mid(q.line)) <= 2, `${what}: the pill's capsule level with More: ${J}`);
                    assert.ok(e && Math.abs(e.pane - e.last - 16) <= 1, `${what}: the head's last (${e && e.lastIs}) 16px inside the pane: ${J}`);
                    row1Holds(await app.run(ROW1(OMH)), what);
                    assert.ok(q.wide, `${what}: nothing wider than the window: ${J}`);
                  } else {
                    // The sidebar out: the one pill in its foot (`.sft`), flat, none in the head; Find still a finger's 44.
                    const FOOT = `(() => {
                      const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
                      const all = [...document.querySelectorAll('.scp')].filter(shown);
                      const f = document.querySelector('.scr.app .sft > .scp[data-at=side]');
                      const s = [...document.querySelectorAll(${JSON.stringify(`${OMH} > .srch`)})].find(shown);
                      return { pills: all.length, foot: shown(f), edge: f ? parseFloat(getComputedStyle(f).borderTopWidth) || 0 : null, head: !!document.querySelector(${JSON.stringify(`${OMH} .scp`)}), srch: s ? Math.round(s.getBoundingClientRect().height) : null };
                    })()`;
                    const f = await app.until(`(() => { const f = ${FOOT}; return f.foot ? f : null; })()`, 8_000).catch(async () => assert.fail(`${what}: no pill in the sidebar's foot: ${JSON.stringify(await app.run(FOOT))}`));
                    const J = JSON.stringify(f);
                    geom({ at: what, foot: f });
                    assert.deepEqual([f.pills, f.foot, f.head, f.edge], [1, true, false, 0], `${what}: the one pill in the sidebar's foot, flat, none in the head: ${J}`);
                    assert.ok(f.srch >= 44, `${what}: Find a finger's 44: ${J}`);
                  }
                  if (SHOTS) await app.shot(join(SHOTS, `${tag}-ipad-landscape-outcome-${fold ? "folded" : "sidebar"}-pill-${sync ? "syncing" : "settled"}.png`));
                }
                await show(app, null);
              }
              await moreOpen("landscape 1194x834");
              await moreOpen("landscape 1194x834", task.id);
              // The Assistant's bar with its list and page side by side (Pre-approve with its word), all on the pill's row.
              {
                const what = `${tag} an iPad in landscape (1194x834), the Assistant's bar`;
                step(what);
                await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "approved" } })`);
                await app.until(`!!document.querySelector('.scr.app .main.asx:not(.astk) .amh > .btn.apreb')`, 30_000);
                await foldSidebar(app, true);
                const AT = PILL_AT(AMH, ".atabs", ".amm, .apreb", ".amm, .apreb");
                await app.until(`(() => { const p = ${AT}; return p && p.pill ? p : null; })()`, 8_000).catch(async () => assert.fail(`${what}: no pill: ${JSON.stringify(await app.run(AT))}`));
                await sleep(350);
                const q = await app.run(AT);
                const bar = await app.run(ASX_BAR);
                geom({ at: what, bar, drawn: q.drawn });
                asxBarHolds(bar, q.drawn, what);
                assert.ok(q.wide, `${what}: nothing wider than the window`);
                if (SHOTS) await app.shot(join(SHOTS, `${tag}-ipad-landscape-assistant-pill-settled.png`));
              }
            } finally {
              await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
              await app.until(`innerWidth === ${width}`, 5_000).catch(() => {});
            }
          } else {
            // A narrow desktop window (834, a mouse), the Assistant under 832px of pane: Pre-approve's plus stays beside the
            // model, 8px after it at the bar's end, also when the pill's longer name wraps the two (assistant.css).
            const what = `${tag} a narrow window (834x900, a mouse), the Assistant's bar`;
            step(what);
            await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 900, deviceScaleFactor: 2, mobile: false });
            try {
              await app.until(`innerWidth === 834`, 5_000);
              assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), false, `${what}: a mouse's pointer`);
              await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "approved" } })`);
              await app.until(`!!document.querySelector('.scr.app .main.asx.astk .amh > .ib.apreb')`, 30_000);
              await foldSidebar(app, true);
              const AT = PILL_AT(AMH, ".atabs", ".amm, .apreb", ".amm, .apreb");
              await app.until(`(() => { const p = ${AT}; return p && p.pill ? p : null; })()`, 8_000).catch(async () => assert.fail(`${what}: no pill: ${JSON.stringify(await app.run(AT))}`));
              await sleep(350);
              const bar = await app.run(ASX_BAR);
              const J = JSON.stringify({ bar, q: await app.run(AT) });
              geom({ at: what, bar });
              const model = bar?.find((c) => c.is === "model"), pre = bar?.find((c) => c.is === "pre-approve");
              assert.ok(model && pre?.icon, `${what}: the model and Pre-approve's plus drawn: ${J}`);
              assert.ok(Math.abs(pre.top + pre.bottom - model.top - model.bottom) <= 2, `${what}: the plus on the model's row: ${J}`);
              assert.ok(Math.abs(pre.left - model.right - 8) <= 1, `${what}: the plus 8px after the model (${pre.left - model.right}px): ${J}`);
              assert.ok(Math.abs(pre.end - pre.right) <= 1, `${what}: the plus at the bar's end (${pre.end - pre.right}px short): ${J}`);
              if (SHOTS) await app.shot(join(SHOTS, `${tag}-narrow-assistant-pill-settled.png`));
            } finally {
              await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
              await app.until(`innerWidth === ${width}`, 5_000).catch(() => {});
            }
          }
          await app.run(`__pill.sessions.clear().then(() => true)`);
          await foldSidebar(app, false);
        }
        await app.run(`(__pill.inApp.standIn(null), true)`);
      }
    } finally {
      await app.close();
    }
  });
}
