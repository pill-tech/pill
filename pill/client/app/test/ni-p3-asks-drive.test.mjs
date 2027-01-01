// NI-P3's typed parts, driven (NI-P3-A follow-up, Review 2b's Minors 1 and 3, waves/active #33830): the real parts
// (`asks/OutwardDraftPart.tsx`, `asks/SecretLeasePart.tsx`) drawn by the NI-P3 asks lab (test/ni-p3-asks-lab.mjs: the
// app's components and stylesheets, the hub stood in by `globalThis.__nip`) in a headless Chrome, and pressed as the
// member presses them.
//
// Pinned here:
// - NI-W5 (the envelope): recipients are words until their row is pressed, and words again once it is left;
// - NI-W5 (one press): Send with edits sends exactly one `ask.edit` (at the revision the edit began on), then the yes at
//   that edit's revision; Reset edits draws the hub's draft again and sends nothing;
// - NI-W5 (no `field-sizing`, WebKit before 26): the title and the message are fitted to their words as the card opens, as
//   they change, at any width, and again once a web font that came in late is drawn, with a reader at the page's end
//   left there;
// - NI-W5 (a card gone mid-press): its row waits for no press after it;
// - Minor 1: `data-verifier` is said only where the part is answerable: a lease read alone (settled) leaves it out, so
//   no selector reads a stale "checking" there; a live one says how this device proves its owner.
// - NI-W4 (single-item leases): locked, one borderless field for the vault's credential (Master password, or Unlock
//   token for OpenBao) with Show and Unlock inside it; Unlock waits for a credential; Enter unlocks; the credential
//   goes in `integration.secret_lease_unlock` alone, and the field is empty at once (a refusal too), with nothing left
//   in storage, the address or the page; a native shell still proves its owner (Face ID); approved, `Vault locked`
//   beside the lease's countdown and Revoke; settled, its one word.
// - NI-P3-C: a lease's unlock, Approve and Lock are drawn for the workspace's owner alone (the hub refuses anyone
//   else's); a member who is not the owner reads the lease and who approves it (`Approver`), and may deny it, and a
//   press of Deny is what is sent. Until this member's own row is in, an open vault's Approve keeps its place, disabled:
//   Deny never moves out from under a press as the row comes in.
// - A lab that never draws says why (`openLab`): the page's state, its requests, its server and its browser.
//
//   CHROME=/path/to/chrome node --test test/ni-p3-asks-drive.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { freePort } from "./browser.mjs";
import { labPage, labServer, openLab } from "./ni-p3-asks-lab.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");

let server;
let b;
let base;

/** How long Chrome may take to start listening, and its socket to open. */
const LAUNCH_MS = 60_000;

/** A headless Chrome at desktop size, spoken to over its own protocol. One that does not start is stopped. */
async function browser() {
  const profile = await mkdtemp(join(tmpdir(), "pill-nip-drive-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  let late;
  try {
    const started = (async () => {
      const url = await new Promise((res, rej) => {
        let text = "";
        proc.stderr.on("data", (d) => {
          text += d;
          const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
          if (m) res(m[1]);
        });
        proc.on("error", rej);
        proc.on("exit", (c, signal) => rej(new Error(`the browser stopped (${c ?? signal})`)));
      });
      const ws = new WebSocket(url);
      await new Promise((res, rej) => {
        ws.addEventListener("open", res, { once: true });
        ws.addEventListener("error", () => rej(new Error(`the browser's debugging socket ${url} did not open`)), { once: true });
      });
      return ws;
    })();
    const ws = await Promise.race([started, new Promise((_, rej) => (late = setTimeout(() => rej(new Error(`the browser did not start in ${LAUNCH_MS} ms`)), LAUNCH_MS)))]);
    const page = await labPage(ws);
    proc.on("exit", (c, signal) => (page.watch.ended ??= `the browser stopped (${c ?? signal})`));
    return { ...page, ws, close: (signal) => proc.kill(signal) };
  } catch (e) {
    proc.kill("SIGKILL");
    throw e;
  } finally {
    clearTimeout(late);
  }
}

/** Opens the lab at `params` and waits for it to draw (and to make any edit its state makes). */
const open = (params) => openLab(b, `${base}?${new URLSearchParams({ mode: "ink", ...params })}`, { what: J(params) });

/** Waits until `expr` is true in the page. */
async function until(expr, ms = 10_000) {
  const t0 = Date.now();
  const left = () => Math.max(1, ms - (Date.now() - t0));
  while (!(await b.run(`!!(${expr})`, { timeoutMs: left() }).catch(() => false))) {
    if (b.gone() || Date.now() - t0 >= ms) throw new Error(`timed out waiting for ${expr}: ${[b.gone(), ...b.said].filter(Boolean).join(" | ").slice(0, 800)}`);
    await sleep(50);
  }
}

/** Presses the part's button that reads `words`. */
const press = (words) => b.run(`(() => { const x = [...document.querySelectorAll(".nip .nip-acts button")].find((x) => x.textContent.trim() === ${J(words)}); if (!x) throw new Error("no " + ${J(words)}); if (x.disabled) throw new Error(${J(words)} + " is disabled"); x.click(); return true; })()`);
/** Types `text` into the draft's field `sel`, as the browser says it. */
const type = (sel, text) => b.run(`(() => { const f = document.querySelector(".nip-od " + ${J(sel)}); f.value = ${J(text)}; f.dispatchEvent(new InputEvent("input", { bubbles: true })); })()`);
/** The commands the part sent the hub stand-in, in order: `[name, args]`. */
const sent = () => b.run("globalThis.__nip.sent");
const buttons = () => b.run(`[...document.querySelectorAll(".nip .nip-acts button")].map((x) => x.textContent.trim())`);

before(async () => {
  const port = await freePort();
  server = await labServer({ port });
  await server.listen();
  base = `http://127.0.0.1:${port}/test/fixtures/ni-p3-asks-lab/index.html`;
  b = await browser();
});

after(async () => {
  b?.close();
  await server?.close();
});

test("NI-W5: one press sends the edit, then the yes; Reset edits puts the draft back as the hub holds it", async () => {
  for (const surface of ["inbox", "card"]) {
    // The lab's edit, made as the member makes it: an attachment taken off, a recipient added, the subject changed.
    await open({ surface, state: "od-edited" });
    assert.deepEqual(await sent(), [], `${surface}: nothing sent before a press`);
    const offered = await buttons();
    assert.ok(offered.includes("Reset edits") && offered.includes("Send email"), `${surface}: edits offer Reset edits beside Send: ${J(offered)}`);
    assert.ok(!offered.includes("Save edits") && !offered.includes("Discard"), `${surface}: one press sends; no separate save: ${J(offered)}`);

    await press("Send email");
    await until(`globalThis.__nip.sent.some(([c]) => c === "ask.answer")`);
    await sleep(200);
    const all = await sent();
    const edits = all.filter(([c]) => c === "ask.edit");
    const answers = all.filter(([c]) => c === "ask.answer");
    assert.equal(edits.length, 1, `${surface}: exactly one ask.edit: ${J(all)}`);
    assert.equal(answers.length, 1, `${surface}: one answer: ${J(all)}`);
    // The edit goes at the revision it began on; only what changed, attachments by their 0-based place.
    const [, edit] = edits[0];
    assert.equal(edit.ask, "ask_lab");
    assert.equal(edit.part, "p1");
    assert.equal(edit.expect_rev, 40, `${surface}: the edit at the revision it was made over`);
    assert.deepEqual(edit.patch.remove_attachments, [0], `${surface}: the attachment taken off`);
    assert.equal(edit.patch.subject, "Q4 renewal: signed order form");
    // answerOnce: the answer at the edit's revision (41), never the part's stale one (40) nor none.
    const [, answer] = answers[0];
    assert.deepEqual({ ask: answer.ask, part: answer.part, value: answer.value, through: answer.through, expect_rev: answer.expect_rev }, { ask: "ask_lab", part: "p1", value: { kind: "yes" }, through: "web", expect_rev: 41 }, surface);
    assert.ok(all.findIndex(([c]) => c === "ask.edit") < all.findIndex(([c]) => c === "ask.answer"), `${surface}: edited before it is answered`);
    assert.equal(await b.run(`document.querySelector(".nip .nip-why")?.textContent.trim() ?? ""`), "", `${surface}: no refusal said`);
    assert.deepEqual(b.said, [], `${surface}: nothing went wrong on the page`);

    // Reset edits: the hub's draft again, nothing sent.
    await open({ surface, state: "od-edited" });
    await press("Reset edits");
    await until(`!document.querySelector(".nip-od").hasAttribute("data-dirty")`);
    assert.equal(await b.run(`document.querySelectorAll(".nip-od .od-file").length`), 2, `${surface}: the attachment back`);
    assert.ok(!(await buttons()).includes("Reset edits"), `${surface}: nothing left to reset`);
    assert.deepEqual(await sent(), [], `${surface}: Reset sends nothing`);
  }
});

test("NI-W5: a settled draft says how its outward action went, never Sent for one that failed", async () => {
  const said = () => b.run(`[...document.querySelectorAll(".nip-od .nip-done .u-chip")].map((x) => x.textContent.trim())`);
  for (const surface of ["inbox", "card"]) {
    for (const [state, words] of [
      ["od-approved", ["Approved"]],
      ["od-sending", ["Sending"]],
      ["od-sent", ["Sent", "Edited", "Logged"]],
      ["od-failed", ["Not sent"]],
      ["od-unsure", ["Not confirmed"]],
    ]) {
      await open({ surface, state });
      assert.deepEqual(await said(), words, `${surface} ${state}`);
      assert.equal(await b.run(`document.querySelectorAll(".nip-od .nip-ok").length`), state === "od-sent" ? 2 : 0, `${surface} ${state}: only what went is ticked`);
      assert.deepEqual(b.said, []);
    }
  }
});

test("NI-W5: a long subject, recipient, file name and message are read whole before they are approved, on a phone too", async () => {
  try {
    for (const width of [390, 834, 1440]) {
      await b.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 1, mobile: false });
      await open({ surface: "inbox", state: "od-long" });
      const cut = () => b.run(`[...document.querySelectorAll(".nip-od .od-title, .nip-od .od-body, .nip-od .od-who, .nip-od .od-file-n")].filter((x) => getComputedStyle(x).display !== "inline" && (x.scrollWidth > x.clientWidth + 1 || x.scrollHeight > x.clientHeight + 1)).map((x) => x.className)`);
      assert.deepEqual(await cut(), [], `${width}: nothing cut`);
      assert.ok(await b.run(`document.documentElement.scrollWidth <= innerWidth`), `${width}: nothing sideways`);
      // A message of any length grows its field: it never scrolls inside the card.
      await type(".od-body", Array.from({ length: 60 }, (_, i) => `Line ${i + 1} of a long message.`).join("\n"));
      assert.deepEqual(await cut(), [], `${width}: a long message whole`);
    }
    // A line break typed or pasted is a space: the subject stays one line to the hub.
    await type(".od-title", "Two\nlines");
    assert.equal(await b.run(`document.querySelector(".nip-od .od-title").value`), "Two lines");
    // A quoted name's comma never cuts it, and what the hub cannot send to says so before the yes.
    await b.run(`document.querySelector(".nip-od .od-plus").click()`);
    await type(".od-add", '"Doe, Alex" <alex@x.example>,');
    await until(`[...document.querySelectorAll(".nip-od .od-one > .od-who")].some((x) => x.textContent === "Doe, Alex alex@x.example")`);
    await type(".od-add", "alice,");
    await until(`document.querySelector(".nip-od .nip-why")?.textContent.trim() === "Not an address: alice"`);
    assert.ok(await b.run(`[...document.querySelectorAll(".nip-od .nip-acts button")].find((x) => x.textContent.trim() === "Send email").disabled`));
  } finally {
    await b.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  }
});

/**
 * From the next page on, an engine without `field-sizing` (WebKit before 26): it says so, and draws a field at its rows
 * alone. `css`: rules of the test's own beside it; `script`: what else the engine lacks. Answers what puts the browser's
 * own back.
 */
async function unsized(css = "", script = "") {
  const { identifier } = await b.send("Page.addScriptToEvaluateOnNewDocument", {
    source: `{ const yes = CSS.supports.bind(CSS); CSS.supports = (...a) => (/field-sizing/.test(a.join(" ")) ? false : yes(...a)); addEventListener("DOMContentLoaded", () => document.head.append(Object.assign(document.createElement("style"), { textContent: ${J(`* { field-sizing: fixed !important; } ${css}`)} }))); ${script} }`,
  });
  return () => b.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
}

/** Holds every web font asked for from now on, whatever the browser has kept of one, until `letIn()`; `hold()` holds again, `end()` stops. */
async function heldFonts() {
  const waiting = [];
  let open = false;
  const go = (requestId) => b.send("Fetch.continueRequest", { requestId });
  const hear = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method !== "Fetch.requestPaused") return;
    if (open) void go(m.params.requestId).catch(() => {});
    else waiting.push(m.params.requestId);
  };
  b.ws.addEventListener("message", hear);
  await b.send("Network.setCacheDisabled", { cacheDisabled: true });
  await b.send("Fetch.enable", { patterns: [{ urlPattern: "*.woff2*" }] });
  const letIn = () => {
    open = true;
    return Promise.all(waiting.splice(0).map(go));
  };
  const end = async () => {
    b.ws.removeEventListener("message", hear);
    await b.send("Fetch.disable");
    await b.send("Network.setCacheDisabled", { cacheDisabled: false });
  };
  const hold = () => (open = false);
  return { held: () => waiting.length, letIn, hold, end };
}

test("NI-W5: where the engine does not size a field itself, both are fitted, and again as Reset edits puts their words back", async () => {
  const sized = await unsized();
  try {
    await b.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 900, deviceScaleFactor: 1, mobile: false });
    await open({ surface: "inbox", state: "od-long" });
    const tall = (sel) => b.run(`(() => { const f = document.querySelector(".nip-od " + ${J(sel)}); return { box: f.clientHeight, words: f.scrollHeight, sizing: getComputedStyle(f).fieldSizing }; })()`);
    const fitted = (sel) => until(`(() => { const f = document.querySelector(".nip-od " + ${J(sel)}); return Math.abs(f.scrollHeight - f.clientHeight) <= 1; })()`);
    // Fitted as it opens, before a word is changed (`.style.height` is only ever the fit's), and in the app's font.
    await until(`[".od-title", ".od-body"].every((sel) => document.querySelector(".nip-od " + sel).style.height.endsWith("px"))`);
    await until(`[...document.fonts].some((f) => f.family.includes("Instrument Sans") && f.status === "loaded")`);
    for (const sel of [".od-title", ".od-body"]) await fitted(sel);
    for (const sel of [".od-title", ".od-body"]) await type(sel, "Short");
    await until(`document.querySelector(".nip-od").hasAttribute("data-dirty")`);
    await press("Reset edits");
    await until(`document.querySelector(".nip-od .od-title").value !== "Short" && document.querySelector(".nip-od .od-body").value !== "Short"`);
    await b.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    for (const sel of [".od-title", ".od-body"]) await fitted(sel);
    const was = { title: await tall(".od-title"), body: await tall(".od-body") };
    assert.equal(was.title.sizing, "fixed", "the engine sizes nothing here");
    await type(".od-title", "Short");
    await type(".od-body", Array.from({ length: 60 }, (_, i) => `Line ${i + 1}`).join("\n"));
    await until(`document.querySelector(".nip-od .od-title").clientHeight < ${was.title.box} && document.querySelector(".nip-od .od-body").clientHeight > ${was.body.box}`);
    await fitted(".od-body");
    await press("Reset edits");
    await until(`document.querySelector(".nip-od .od-title").clientHeight === ${was.title.box} && document.querySelector(".nip-od .od-body").clientHeight === ${was.body.box}`);
    // Narrower and wider: fitted at any width.
    await b.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await until(`document.querySelector(".nip-od .od-title").clientHeight < ${was.title.box}`);
    await fitted(".od-title");
    assert.deepEqual(b.said, []);
  } finally {
    await sized();
    await b.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  }
});

/**
 * The face a field waits in: a wide one, so that on any machine the same words take fewer lines once the font is in. The
 * app's JetBrains Mono under a name of the test's own, there before the page draws (`WIDE_FACE`, a script of `unsized`),
 * never the machine's `monospace`: a full Chrome takes that from fontconfig, and it may be as narrow as the font itself.
 */
const WIDE = `.nip-od .od-title, .nip-od .od-body { font-family: "Instrument Sans", "Lab Wide" !important; }`;
const WIDE_FACE = `document.fonts.add(new FontFace("Lab Wide", Uint8Array.from(atob(${J(readFileSync(new URL("../public/fonts/JetBrainsMono-latin.woff2", import.meta.url), "base64"))}), (c) => c.charCodeAt(0)), { weight: "100 800" }));`;
/** WebKit, where the page has preloaded nothing: `ready` settles before the font is asked for, and no event tells of it. */
const UNTOLD = `Object.defineProperty(document.fonts, "ready", { value: Promise.resolve(document.fonts) }); { const add = document.fonts.addEventListener; document.fonts.addEventListener = function (type, ...a) { if (type !== "loadingdone") add.call(this, type, ...a); }; }`;
const FACE = `[...document.fonts].find((f) => f.family.includes("Instrument Sans") && f.status !== "unloaded")?.status`;
const settled = () => b.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
/** The height each field has, and the height its words need: measured on a copy laid over the page, so nothing of the page is touched. */
const heights = () => b.run(`Object.fromEntries([".od-title", ".od-body"].map((sel) => { const f = document.querySelector(".nip-od " + sel); const c = f.cloneNode(); c.value = f.value; Object.assign(c.style, { height: "auto", position: "absolute", top: "0", left: "0" }); f.after(c); const need = c.scrollHeight; c.remove(); return [sel, { has: f.clientHeight, need }]; }))`);
/** The font asked for and held back. The page and the browser each say so in their own time. */
async function waiting(fonts, what) {
  await until(`${FACE} === "loading"`);
  for (const t0 = Date.now(); !fonts.held(); await sleep(20)) assert.ok(Date.now() - t0 < 10_000, `${what}: the font is held`);
  await settled();
}

test("NI-W5: where the engine does not size a field itself, a web font that comes in late has both fitted to it", async () => {
  for (const [engine, script] of [["told", ""], ["untold", UNTOLD]]) {
    const sized = await unsized(WIDE, `${WIDE_FACE} ${script}`);
    const fonts = await heldFonts();
    try {
      for (const width of [390, 1440]) {
        const what = `${engine} ${width}`;
        await b.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 1, mobile: false });
        await open({ surface: "inbox", state: "od-long" });
        await waiting(fonts, what);
        const was = await heights();
        for (const [sel, { has, need }] of Object.entries(was)) assert.equal(has, need, `${what} ${sel}: fitted as it opens`);
        await fonts.letIn();
        await until(`${FACE} === "loaded"`);
        await settled();
        const now = await heights();
        assert.ok(now[".od-title"].need < was[".od-title"].need, `${what}: the title takes fewer lines in the font: ${J({ was, now })}`);
        for (const [sel, { has, need }] of Object.entries(now)) assert.equal(has, need, `${what} ${sel}: as tall as its words once the font is in`);
        assert.deepEqual(b.said, []);
        fonts.hold();
      }
    } finally {
      await fonts.end();
      await sized();
      await b.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    }
  }
});

test("NI-W5: where the engine does not size a field itself, neither a late font nor a word typed moves a reader at the page's end", async () => {
  // The page itself scrolls, or a pane of it does, as in the app. No scroll anchoring, as in WebKit.
  const PANE = `html, body { height: 100% !important; overflow: hidden !important; } #root { height: 100% !important; overflow: auto !important; }`;
  for (const [scroller, css, el] of [["page", "", "document.scrollingElement"], ["pane", PANE, `document.querySelector("#root")`]]) {
    const sized = await unsized(`${WIDE} * { overflow-anchor: none !important; } ${css}`, WIDE_FACE);
    const fonts = await heldFonts();
    const at = () => b.run(`(() => { const e = ${el}; return { y: e.scrollTop, end: e.scrollHeight - e.clientHeight }; })()`);
    const toEnd = async () => {
      await b.run(`(() => { const e = ${el}; e.scrollTop = e.scrollHeight; return true; })()`);
      await settled();
      return at();
    };
    // Where they were, or at the end if the page is now shorter than that.
    const stays = (was, now, what) => assert.ok(Math.abs(now.y - Math.min(was.y, now.end)) <= 1, `${what}: ${J({ was, now })}`);
    try {
      for (const width of [390, 834]) {
        const what = `${scroller} ${width}`;
        await b.send("Emulation.setDeviceMetricsOverride", { width, height: 500, deviceScaleFactor: 1, mobile: false });
        await open({ surface: "inbox", state: "od-long" });
        await waiting(fonts, what);
        let was = await toEnd();
        assert.ok(was.y > 200, `${what}: there is a way to scroll: ${J(was)}`);
        await fonts.letIn();
        await until(`${FACE} === "loaded"`);
        await settled();
        stays(was, await at(), `${what}: the font came in`);
        await b.run(`(() => { const f = document.querySelector(".nip-od .od-body"); f.focus({ preventScroll: true }); f.setSelectionRange(f.value.length, f.value.length); return true; })()`);
        was = await toEnd();
        await b.send("Input.insertText", { text: "x" });
        await until(`document.querySelector(".nip-od").hasAttribute("data-dirty")`);
        await settled();
        stays(was, await at(), `${what}: a letter typed`);
        assert.deepEqual(await b.run(`[...document.querySelectorAll(".nip-od .od-f")].map((x) => x.style.minHeight).filter(Boolean)`), [], `${what}: no height left on a block`);
        assert.deepEqual(b.said, []);
        fonts.hold();
      }
    } finally {
      await fonts.end();
      await sized();
      await b.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    }
  }
});

test("NI-W5: a card that goes while a press is down and its row waits to close leaves nothing listening", async () => {
  await open({ surface: "inbox", state: "od-email" });
  const mouse = (type, [x, y]) => b.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  const at = (sel) => b.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
  const plus = await at(".nip-od .od-plus");
  await mouse("mousePressed", plus);
  await mouse("mouseReleased", plus);
  await until(`document.activeElement === document.querySelector(".nip-od .od-add")`);
  // Down on the page's title: the caret leaves the row, which waits for the press to end. Then the card goes.
  const title = await at(".akv-t");
  await mouse("mousePressed", title);
  await until(`document.activeElement !== document.querySelector(".nip-od .od-add")`);
  await b.run(`(() => { globalThis.__late = 0; const add = document.addEventListener; document.addEventListener = function (type, ...a) { if (type === "pointerup" || type === "pointercancel") globalThis.__late++; return add.call(this, type, ...a); }; globalThis.__nipLeave(); return true; })()`);
  assert.equal(await b.run(`!!document.querySelector(".nip-od")`), false, "the card is gone");
  await mouse("mouseReleased", title);
  for (let i = 0; i < 3; i++) {
    await sleep(50);
    for (const type of ["mousePressed", "mouseReleased"]) await mouse(type, title);
  }
  await sleep(50);
  assert.equal(await b.run("globalThis.__late"), 0, "no press after it is waited for");
  assert.deepEqual(b.said, []);
});

test("NI-W5: recipients read as words; their row opens in place, and closes as it is left", async () => {
  const words = () => b.run(`[...document.querySelectorAll(".nip-od .od-v")].map((x) => x.innerText.replace(/\\s+/g, " ").trim())`);
  const opened = () => b.run(`document.querySelectorAll(".nip-od .od-row[data-open]").length`);
  /** A real press at the middle of `sel`: down, up and the click the browser makes of them. */
  const tap = async (sel) => {
    const [x, y] = await b.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await b.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  };
  const key = async (k, code) => {
    for (const type of ["keyDown", "keyUp"]) await b.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: code });
  };
  for (const surface of ["inbox", "card"]) {
    await open({ surface, state: "od-email" });
    assert.deepEqual((await words()).slice(1), ["dana.kim@northfield.example, ops@northfield.example", "finance@northfield.example"], `${surface}: as words`);
    assert.equal(await b.run(`document.querySelectorAll('.nip-od .od-row [aria-label^="Remove"], .nip-od .od-add').length`), 0, `${surface}: no control of theirs until it is opened`);
    // Pressed anywhere: open, the caret in the field, the first person where they were read.
    const top = () => b.run(`document.querySelector(".nip-od .od-row[data-edit] .od-who").getBoundingClientRect().top`);
    const was = await top();
    await tap(".nip-od .od-row[data-edit] .od-who");
    await until(`document.activeElement === document.querySelector(".nip-od .od-add")`);
    assert.equal(await opened(), 1);
    assert.equal(await top(), was, `${surface}: nobody moved as it opened`);
    // Off, with the row left open for the next.
    await tap('.nip-od [aria-label="Remove ops@northfield.example"]');
    await until(`!document.querySelector('.nip-od [aria-label="Remove ops@northfield.example"]')`);
    assert.equal(await opened(), 1, `${surface}: still open after a Remove`);
    assert.ok(await b.run(`document.activeElement === document.querySelector(".nip-od .od-add")`), `${surface}: the caret still in the field`);
    // A press beside its words keeps it open, the caret still in it.
    await tap(".nip-od .od-row[data-open] .od-k");
    await sleep(80);
    assert.ok((await opened()) === 1 && (await b.run(`document.activeElement === document.querySelector(".nip-od .od-add")`)), `${surface}: open under a press on its label`);
    // Half an address is not one yet, nor a fault; pressed with it, Send says so and nothing goes.
    await b.send("Input.insertText", { text: "lee.wong" });
    await sleep(80);
    assert.equal(await b.run(`document.querySelector(".nip-od .nip-why")?.textContent ?? ""`), "", `${surface}: never called wrong as it is typed`);
    // Typed and left: taken in, and words again.
    await b.send("Input.insertText", { text: "@northfield.example" });
    await tap(".nip-od .od-title");
    await until(`document.querySelectorAll(".nip-od .od-row[data-open]").length === 0`);
    assert.equal((await words())[1], "dana.kim@northfield.example, lee.wong@northfield.example", `${surface}: what was typed is kept`);
    // Enter with nothing typed is done, Escape leaves what was typed out: both back on the row's own mark.
    for (const [k, code, text] of [["Enter", 13, ""], ["Escape", 27, "someone@else.example"]]) {
      await tap(".nip-od .od-plus");
      await until(`document.activeElement === document.querySelector(".nip-od .od-add")`);
      if (text) await b.send("Input.insertText", { text });
      await key(k, code);
      await until(`document.activeElement === document.querySelector(".nip-od .od-plus")`);
      assert.equal(await opened(), 0, `${surface}: ${k} closes it`);
      assert.equal((await words())[1], "dana.kim@northfield.example, lee.wong@northfield.example", `${surface}: ${k} adds nothing`);
    }
    // Held down in an empty field, Backspace takes one off and stops.
    await tap(".nip-od .od-plus");
    await until(`document.activeElement === document.querySelector(".nip-od .od-add")`);
    for (const [type, autoRepeat] of [["keyDown", false], ["keyDown", true], ["keyDown", true], ["keyUp", false]]) await b.send("Input.dispatchKeyEvent", { type, autoRepeat, key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
    await until(`document.querySelectorAll(".nip-od .od-one > .od-who").length === 1`);
    await b.send("Input.insertText", { text: "lee.wong" });
    await tap(".nip-od .nip-acts .u-btn.pri");
    await until(`document.querySelector(".nip-od .nip-why")?.textContent.trim() === "Not an address: lee.wong"`);
    assert.deepEqual(await sent(), [], `${surface}: nothing sent`);
    await press("Reset edits");
    await until(`!document.querySelector(".nip-od").hasAttribute("data-dirty")`);
    assert.equal(await b.run(`document.querySelector(".nip-od .nip-why")?.textContent ?? ""`), "", `${surface}: nothing said of an edit that is gone`);
    // Left by the press on Send, To closes: until it has, the first + on the card is Cc's.
    await until(`!document.querySelector(".nip-od .od-row[data-open]")`);
    await tap(".nip-od .od-plus");
    await until(`!!document.querySelector(".nip-od .od-add")`);
    await tap('.nip-od [aria-label="Remove ops@northfield.example"]');
    await b.send("Input.insertText", { text: "lee.wong@northfield.example," });
    await until(`document.querySelectorAll(".nip-od .od-one > .od-who").length === 2`);
    await key("Escape", 27);
    await until(`!document.querySelector(".nip-od .od-add")`);
    // A press on Send with the row still open: the row closing never moves Send out from under it.
    await tap(".nip-od .od-plus");
    await until(`!!document.querySelector(".nip-od .od-add")`);
    await b.send("Input.insertText", { text: "sam@northfield.example" });
    await tap(".nip-od .nip-acts .u-btn.pri");
    await until(`globalThis.__nip.sent.some(([c]) => c === "ask.answer")`);
    const all = await sent();
    assert.deepEqual(all.map(([c]) => c), ["ask.edit", "ask.answer"], `${surface}: one press`);
    assert.deepEqual(all[0][1].patch.to, ["dana.kim@northfield.example", "lee.wong@northfield.example", "sam@northfield.example"], `${surface}: with what was still typed`);
    assert.deepEqual(b.said, [], `${surface}: nothing went wrong on the page`);
  }
});

test("NI-W5: a press on Send right after a row opens is kept, however late the page's timers run", async () => {
  for (const surface of ["inbox", "card"]) {
    await open({ surface, state: "od-email" });
    // Every timer of the page runs 150 ms late, as a browser may hold them back behind input.
    await b.run(`(() => { const real = window.setTimeout; window.setTimeout = (f, ms, ...a) => real(f, (ms ?? 0) + 150, ...a); return true; })()`);
    const at = (sel) => b.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    const mouse = (type, [x, y]) => b.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
    const plus = await at(".nip-od .od-plus");
    await mouse("mousePressed", plus);
    await mouse("mouseReleased", plus);
    await until(`document.activeElement === document.querySelector(".nip-od .od-add")`);
    await b.send("Input.insertText", { text: "sam@northfield.example" });
    const send = await at(".nip-od .nip-acts .u-btn.pri");
    await mouse("mousePressed", send);
    await sleep(400);
    assert.deepEqual(await at(".nip-od .nip-acts .u-btn.pri"), send, `${surface}: Send stays under the press`);
    await mouse("mouseReleased", send);
    await until(`globalThis.__nip.sent.some(([c]) => c === "ask.answer")`);
    assert.deepEqual((await sent()).map(([c]) => c), ["ask.edit", "ask.answer"], `${surface}: one press`);
    await until(`!document.querySelector(".nip-od .od-row[data-open]")`);
  }
});

test("NI-W5: a row's + opens it whatever is selected on the page; words picked out of the row to copy do not", async () => {
  const mouse = (type, x, y, more = {}) => b.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1, ...more });
  const box = (sel) => b.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return [r.left, r.top + r.height / 2, r.width]; })()`);
  const picked = () => b.run(`getSelection().toString()`);
  const shut = () => b.run(`!document.querySelector(".nip-od .od-row[data-open]")`);
  const ways = {
    click: async (plus) => {
      const [x, y, w] = await box(plus);
      for (const type of ["mousePressed", "mouseReleased"]) await mouse(type, x + w / 2, y);
    },
    Enter: async (plus) => {
      await b.run(`document.querySelector(${J(plus)}).focus()`);
      await b.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
      await b.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    },
    Space: async (plus) => {
      await b.run(`document.querySelector(${J(plus)}).focus()`);
      await b.send("Input.dispatchKeyEvent", { type: "keyDown", key: " ", code: "Space", windowsVirtualKeyCode: 32, text: " " });
      await b.send("Input.dispatchKeyEvent", { type: "keyUp", key: " ", code: "Space", windowsVirtualKeyCode: 32 });
    },
  };
  for (const [surface, state, labels] of [["inbox", "od-email", ["To", "Cc"]], ["card", "od-invite", ["Attendees", "Optional"]]]) {
    await open({ surface, state });
    for (const label of labels) for (const [how, go] of Object.entries(ways)) {
      // Words picked out of the card, to copy.
      await b.run(`getSelection().selectAllChildren(document.querySelector(".nip-od .od-from .od-who"))`);
      assert.match(await picked(), /^Sam Rivera/, `${surface}: picked`);
      await go(`.nip-od [aria-label="Edit ${label}"]`);
      await until(`document.activeElement === document.querySelector(".nip-od .od-add")`);
      assert.equal(await b.run(`document.querySelector(".nip-od .od-row[data-open] .od-k").textContent.trim()`), label, `${surface}: ${label} opened by ${how}`);
      assert.equal(await b.run(`document.querySelector(".nip-od .od-add").value`), "", `${surface}: ${how} types nothing into it`);
      await b.run(`document.activeElement.blur()`);
      await until(`!document.querySelector(".nip-od .od-row[data-open]")`);
    }
    // Dragged over in the row itself: picked, and the row stays words.
    // Pressed on a whole pixel: the row starts on a half one, and at some half pixels in a letter Chrome begins the
    // selection again at every move, so a drag picks nothing (on any page's words, not only these).
    const [x, y, w] = await box(".nip-od .od-row[data-edit] .od-who");
    const [from, to] = [Math.round(x) + 4, Math.round(x + w / 2)];
    await mouse("mousePressed", from, y);
    await mouse("mouseMoved", to, y, { buttons: 1 });
    await mouse("mouseReleased", to, y);
    await sleep(80);
    assert.ok((await picked()).length > 3, `${surface}: words picked out of the row`);
    assert.ok(await shut(), `${surface}: which stays shut under them`);
    assert.deepEqual(b.said, []);
  }
});

test("Minor 3: Send with unsaved edits (no Save first) also sends one ask.edit, and answers at its revision", async () => {
  await open({ surface: "inbox", state: "od-edited" });
  await press("Send email");
  await until(`globalThis.__nip.sent.some(([c]) => c === "ask.answer")`);
  await sleep(200);
  const all = await sent();
  assert.deepEqual(
    all.map(([c, a]) => [c, a.expect_rev]),
    [
      ["ask.edit", 40],
      ["ask.answer", 41],
    ],
  );
  assert.deepEqual(b.said, []);
});

test("NI-W5: a hub that does not send a draft itself has its card from before; one that does has the new one, never both", async () => {
  const drawn = () => b.run(`["nip-odl", "nip-form", "nip-od", "od-card"].filter((c) => document.querySelector("." + c))`);
  const words = () => b.run(`[...document.querySelectorAll("button")].filter((x) => x.textContent.trim() === "Answer in words").map((x) => (x.closest(".nip") ? "in the card" : "under it"))`);
  for (const surface of ["inbox", "card"]) {
    for (const state of ["od-email", "od-invite", "od-sent"]) {
      await open({ surface, state });
      assert.deepEqual(await drawn(), ["nip-od", "od-card"], `${surface} ${state}: sent by the hub`);
      if (surface === "inbox") assert.deepEqual(await words(), state === "od-sent" ? [] : ["in the card"]);
      await open({ surface, state, drafts: "before" });
      assert.deepEqual(await drawn(), ["nip-odl", "nip-form"], `${surface} ${state}: not sent by the hub`);
      if (surface === "inbox") assert.deepEqual(await words(), state === "od-sent" ? [] : ["under it"]);
      assert.deepEqual(b.said, [], `${surface} ${state}: nothing went wrong on the page`);
    }
    // Settled there, it is approved: the hub sent nothing, whatever the action says.
    assert.deepEqual(await b.run(`[...document.querySelectorAll(".nip-done .u-chip")].map((x) => x.textContent.trim())`), ["Approved", "Edited", "Logged"], surface);

    // Its own Save edits, then Send: one edit, one yes at its revision.
    await open({ surface, state: "od-email", drafts: "before" });
    assert.deepEqual((await buttons()).slice(0, 2), ["Send email", "Not now"], surface);
    await b.run(`(() => { const f = document.querySelector(".nip-odl .nip-in-w"); f.value = "Q4 renewal"; f.dispatchEvent(new InputEvent("input", { bubbles: true })); })()`);
    await until(`[...document.querySelectorAll(".nip-odl .nip-acts button")].some((x) => x.textContent.trim() === "Save edits")`);
    assert.deepEqual((await buttons()).slice(0, 4), ["Send email", "Save edits", "Discard", "Not now"], surface);
    await press("Save edits");
    await until(`globalThis.__nip.sent.some(([c]) => c === "ask.edit")`);
    await sleep(100);
    await press("Send email");
    await until(`globalThis.__nip.sent.some(([c]) => c === "ask.answer")`);
    const all = await sent();
    assert.deepEqual(all.map(([c]) => c), ["ask.edit", "ask.answer"], `${surface}: ${J(all)}`);
    assert.deepEqual([all[0][1].patch, all[0][1].expect_rev, all[1][1].expect_rev], [{ kind: "outward_draft", subject: "Q4 renewal" }, 40, 41], surface);
    assert.deepEqual(b.said, [], `${surface}: nothing went wrong on the page`);
  }
});

test("Minor 1: data-verifier only where the lease is answerable; a lease read alone never reads \"checking\"", async () => {
  for (const surface of ["inbox", "card"]) {
    // Live: how this device proves its owner, once read (Face ID on the iOS shell; the session on the web).
    await open({ surface, state: "sl-locked", bio: "face" });
    await until(`document.querySelector(".nip-sl")?.dataset.verifier === "biometric"`);
    await open({ surface, state: "sl-locked" });
    await until(`document.querySelector(".nip-sl")?.dataset.verifier === "session"`);
    // Answered (read alone): the device is never asked, and the attribute is left out rather than stuck on "checking".
    for (const state of ["sl-active", "sl-denied", "sl-expired"]) {
      await open({ surface, state, bio: "face" });
      await sleep(150);
      assert.equal(await b.run(`document.querySelectorAll(".nip-sl").length`), 1, `${surface} ${state}: drawn`);
      assert.equal(await b.run(`document.querySelector(".nip-sl").hasAttribute("data-verifier")`), false, `${surface} ${state}: no data-verifier`);
      assert.deepEqual(b.said, [], `${surface} ${state}: nothing went wrong on the page`);
    }
  }
});

// ── NI-W4: the single-item lease's credential ────────────────────────────────────────────────────────────────────

const CRED = "correct horse battery staple 42";
/** Types into the lease's credential field as the member types: the value set, then the input event. */
const typeCred = (text) =>
  b.run(`(() => { const f = document.querySelector(".nip-cred-in"); if (!f) throw new Error("no credential field"); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
const unlockBtn = `document.querySelector(".nip-cred .nip-cred-go")`;
/** Where the credential could have been left behind on the page: its storage, its address, its words. */
const leftBehind = (text) =>
  b.run(`(() => {
    const t = ${J(text)};
    const all = (s) => { const out = []; for (let i = 0; i < s.length; i++) out.push(s.key(i) + "=" + s.getItem(s.key(i))); return out.join("\\n"); };
    return [all(localStorage).includes(t) && "localStorage", all(sessionStorage).includes(t) && "sessionStorage", location.href.includes(t) && "the address", document.body.innerText.includes(t) && "the page's words", [...document.querySelectorAll("input, textarea")].some((i) => i.value.includes(t)) && "a field"].filter(Boolean);
  })()`);

test("NI-W4: locked, the part asks for the vault's credential in one field; Unlock waits for it, and it is sent once, then gone", async () => {
  for (const surface of ["inbox", "card"]) {
    await open({ surface, state: "sl-locked" });
    await until(`document.querySelector(".nip-sl")?.dataset.verifier === "session"`);
    // One field: its label, a password that is never offered for saving, Show and Unlock inside the same container.
    const f = await b.run(`(() => { const i = document.querySelector(".nip-cred-in"); const box = i.closest(".nip-cred"); return { label: box.querySelector("label").textContent.trim(), for: box.querySelector("label").htmlFor === i.id, type: i.type, ac: i.getAttribute("autocomplete"), inside: !!box.querySelector(".nip-cred-eye") && !!box.querySelector(".nip-cred-go"), radius: getComputedStyle(box).borderRadius, border: getComputedStyle(box).borderTopWidth, shadow: getComputedStyle(box).boxShadow, inBorder: getComputedStyle(i).borderTopWidth, inBg: getComputedStyle(i).backgroundColor }; })()`);
    assert.deepEqual({ label: f.label, for: f.for, type: f.type, ac: f.ac, inside: f.inside }, { label: "Master password", for: true, type: "password", ac: "off", inside: true }, surface);
    assert.equal(f.border, "0px", `${surface}: no border on the container`);
    assert.equal(f.shadow, "none", `${surface}: no ring, no shadow`);
    assert.equal(f.inBorder, "0px", `${surface}: the field has no box of its own`);
    assert.match(f.inBg, /rgba\(0, 0, 0, 0\)|transparent/, `${surface}: the field is transparent`);
    assert.notEqual(f.radius, "0px", `${surface}: the container is rounded`);
    assert.ok((await b.run(`document.querySelector(".nip-sl .nip-who").textContent`)).includes("Auto-locks after approval"), `${surface}: the auto-lock chip`);
    assert.equal(await b.run(`${unlockBtn}.disabled`), true, `${surface}: Unlock waits for a credential`);
    assert.equal(await b.run(`${unlockBtn}.textContent.trim()`), "Unlock");

    await typeCred(CRED);
    assert.equal(await b.run(`${unlockBtn}.disabled`), false, `${surface}: typed, Unlock can go`);
    // Show and Hide: the one field's type, nothing else.
    await b.run(`document.querySelector(".nip-cred-eye").click()`);
    await until(`document.querySelector(".nip-cred-in").type === "text"`);
    await b.run(`document.querySelector(".nip-cred-eye").click()`);
    await until(`document.querySelector(".nip-cred-in").type === "password"`);

    // Enter unlocks.
    await b.run(`document.querySelector(".nip-cred-in").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }))`);
    await until(`globalThis.__nip.sent.some(([c]) => c === "integration.secret_lease_unlock")`);
    const unlocks = (await sent()).filter(([c]) => c === "integration.secret_lease_unlock");
    assert.equal(unlocks.length, 1, `${surface}: one unlock`);
    assert.deepEqual(unlocks[0][1], { ask: "ask_lab", part: "p1", credential: CRED }, `${surface}: the credential in the unlock alone, no verified_via on the web`);
    assert.ok((await sent()).every(([c, a]) => c === "integration.secret_lease_unlock" || !JSON.stringify(a).includes(CRED)), `${surface}: in no other command`);
    // Unlocked: the field is gone with its value, the countdown runs, and the lease can be approved.
    await until(`document.querySelector(".nip-sl")?.dataset.phase === "unlocked"`);
    assert.equal(await b.run(`!!document.querySelector(".nip-cred")`), false);
    assert.deepEqual((await buttons()).slice(0, 3), ["Approve lease", "Deny", "Lock"], `${surface}: Approve lease, Deny, Lock`);
    assert.match(await b.run(`document.querySelector(".nip-sl .nip-clock")?.textContent.trim() ?? ""`), /^\d+:\d\d$/, `${surface}: a live countdown`);
    assert.deepEqual(await leftBehind(CRED), [], `${surface}: the credential left nothing behind`);
    assert.deepEqual(b.said, [], `${surface}: nothing went wrong on the page`);
  }
});

/** A colour as Chrome computes it, as its channels: `rgb()`, `rgba()` or `color(srgb …)` (a mix). */
const channels = (v) => {
  const n = v.match(/-?[\d.]+(?:e-?\d+)?/g).map(Number);
  return v.startsWith("color(") ? n.slice(0, 3).map((x) => Math.round(x * 255)) : n.slice(0, 3);
};
const apart = (a, b) => Math.max(...channels(a).map((x, i) => Math.abs(x - channels(b)[i])));

test("NI-W4: while it unlocks, Unlock keeps its size and holds one spinner in its own ink, never dimmed", async () => {
  for (const surface of ["inbox", "card"]) {
    for (const mode of ["ink", "paper"]) {
      await open({ surface, mode, state: "sl-locked", hold: "unlock" });
      await until(`document.querySelector(".nip-sl")?.dataset.verifier === "session"`);
      await typeCred(CRED);
      const at = `(() => { const r = ${unlockBtn}.getBoundingClientRect(); return [r.width, r.height, r.left].map((x) => Math.round(x * 10) / 10); })()`;
      const before = await b.run(at);
      await b.run(`${unlockBtn}.click()`);
      await until(`!!document.querySelector(".nip-cred-go .u-spin")`);
      // The kit eases a button's opacity as it is enabled: read once that has run.
      await sleep(200);
      assert.deepEqual(await b.run(at), before, `${surface} ${mode}: the same place and size`);
      const seen = await b.run(`(() => { const x = ${unlockBtn}; const ring = x.querySelector(".u-spin > i"); const s = x.querySelector(".u-spin").getBoundingClientRect(); const r = x.getBoundingClientRect(); return { opacity: getComputedStyle(x).opacity, bg: getComputedStyle(x).backgroundColor, ink: getComputedStyle(ring).borderTopColor, icon: getComputedStyle(x.querySelector(":scope > svg")).visibility, words: getComputedStyle(x.querySelector(":scope > span")).visibility, ring: getComputedStyle(ring).visibility, size: s.width, off: Math.abs(s.left + s.width / 2 - r.left - r.width / 2), busy: x.getAttribute("aria-busy"), head: document.querySelector(".nip-states .u-chip").textContent.trim() }; })()`);
      assert.deepEqual({ opacity: seen.opacity, icon: seen.icon, words: seen.words, ring: seen.ring, busy: seen.busy, head: seen.head }, { opacity: "1", icon: "hidden", words: "hidden", ring: "visible", busy: "true", head: "Unlocking" }, `${surface} ${mode}`);
      assert.ok(seen.size >= 16 && seen.off < 1, `${surface} ${mode}: in its middle`);
      assert.ok(apart(seen.ink, seen.bg) > 120, `${surface} ${mode}: the spinner shows on the button: ${seen.ink} on ${seen.bg}`);
    }
  }
});

test("NI-W4: the credential's container takes a tone while the focus is in it: no ring, no border, no shadow", async () => {
  for (const surface of ["inbox", "card"]) {
    for (const mode of ["ink", "paper"]) {
      await open({ surface, mode, state: "sl-locked" });
      await until(`document.querySelector(".nip-sl")?.dataset.verifier === "session"`);
      const look = `(() => { const x = document.querySelector(".nip-cred"); let under = x.parentElement; while (under && /rgba\\(0, 0, 0, 0\\)|transparent/.test(getComputedStyle(under).backgroundColor)) under = under.parentElement; const c = getComputedStyle(x); const i = getComputedStyle(x.querySelector("input")); return { bg: c.backgroundColor, under: getComputedStyle(under ?? document.body).backgroundColor, flat: [c.borderTopWidth, c.boxShadow, c.outlineStyle, i.outlineStyle, i.boxShadow] }; })()`;
      const rest = await b.run(look);
      await b.run(`document.querySelector(".nip-cred-in").focus()`);
      await sleep(250);
      const on = await b.run(look);
      assert.ok(apart(on.bg, rest.bg) >= 8, `${surface} ${mode}: a step you can see: ${rest.bg} to ${on.bg}`);
      assert.ok(apart(on.bg, on.under) >= 8, `${surface} ${mode}: never the tone it sits on: ${on.bg} on ${on.under}`);
      assert.deepEqual(on.flat, ["0px", "none", "none", "none", "none"], `${surface} ${mode}: flat`);
    }
  }
});

test("NI-W4: on a phone the countdown stands beside its state, each fact on one line with its label, the credential on one line", async () => {
  await b.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: false });
  try {
    for (const surface of ["inbox", "card"]) {
      for (const state of ["sl-unlocked", "sl-active"]) {
        await open({ surface, state });
        await until(`!!document.querySelector(".nip-sl .nip-clock")`);
        const [state0, clock] = await b.run(`[document.querySelector(".nip-states > .u-chip"), document.querySelector(".nip-clock")].map((x) => Math.round(x.getBoundingClientRect().top))`);
        assert.equal(clock, state0, `${surface} ${state}: the clock is on its state's line`);
      }
      await open({ surface, state: "sl-locked" });
      await until(`!!document.querySelector(".nip-cred")`);
      const rows = await b.run(`[...document.querySelectorAll(".nip-kv > div")].map((d) => [d.querySelector("dt"), d.querySelector("dd")].map((x) => Math.round(x.getBoundingClientRect().top)))`);
      assert.ok(rows.length >= 5 && rows.every(([k, v]) => k === v), `${surface}: ${J(rows)}`);
      const line = await b.run(`[...document.querySelectorAll(".nip-cred-r > *")].map((x) => { const r = x.getBoundingClientRect(); return Math.round(r.top + r.height / 2); })`);
      assert.equal(new Set(line).size, 1, `${surface}: the field, Show and Unlock on one line: ${J(line)}`);
      assert.ok(await b.run(`document.querySelector(".nip-cred-in").getBoundingClientRect().width >= 96`), `${surface}: room to type`);
      assert.equal(await b.run(`document.querySelector(".nip-cred-eye").getAttribute("aria-label")`), "Show master password", `${surface}: Show keeps its name`);
      assert.equal(await b.run(`document.documentElement.scrollWidth <= innerWidth`), true, `${surface}: nothing sideways`);
    }
  } finally {
    await b.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  }
});

test("NI-W4: a refused unlock empties the field too, and says so; OpenBao asks for its unlock token", async () => {
  await open({ surface: "inbox", state: "sl-locked", refuse: "unlock" });
  await until(`document.querySelector(".nip-sl")?.dataset.verifier === "session"`);
  await typeCred(CRED);
  await b.run(`${unlockBtn}.click()`);
  await until(`!!document.querySelector(".nip-sl .nip-why[role=alert]")`);
  assert.equal(await b.run(`document.querySelector(".nip-cred-in").value`), "", "emptied on a refusal");
  assert.equal(await b.run(`${unlockBtn}.disabled`), true, "Unlock waits for the credential again");
  assert.equal(await b.run(`document.querySelector(".nip-sl").dataset.phase`), "locked");
  assert.deepEqual(await leftBehind(CRED), []);
  // Said with the field it is about, which names it; typed again, it goes.
  assert.equal(await b.run(`(() => { const w = document.querySelector(".nip-cred > .nip-why[role=alert]"); const i = document.querySelector(".nip-cred-in"); return !!w && i.getAttribute("aria-describedby") === w.id && i.getAttribute("aria-invalid") === "true"; })()`), true);
  await typeCred(CRED);
  await until(`!document.querySelector(".nip-sl .nip-why")`);
  assert.equal(await b.run(`document.querySelector(".nip-cred-in").hasAttribute("aria-invalid")`), false);

  await open({ surface: "inbox", state: "sl-openbao" });
  await until(`!!document.querySelector(".nip-cred label")`);
  assert.equal(await b.run(`document.querySelector(".nip-cred label").textContent.trim()`), "Unlock token");
  assert.deepEqual(b.said, []);
});

test("NI-W4: a hub that does not offer the unlock per lease is never asked for one: no field, Cannot unlock yet, nothing sent", async () => {
  for (const surface of ["inbox", "card"]) {
    await open({ surface, state: "sl-locked", hub: "hidden" });
    await until(`!!document.querySelector(".nip-sl .nip-who")`);
    assert.equal(await b.run(`!!document.querySelector(".nip-cred")`), false, `${surface}: no credential is asked for`);
    const words = await b.run(`document.querySelector(".nip-sl .nip-who").textContent`);
    assert.ok(words.includes("Cannot unlock yet") && !words.includes("Auto-locks after approval"), `${surface}: ${words}`);
    assert.equal(await b.run(`[...document.querySelectorAll(".nip-sl .nip-acts button")].find((x) => x.textContent.trim() === "Approve lease")?.disabled`), true, `${surface}: nothing to approve`);
    assert.ok((await buttons()).includes("Deny"), `${surface}: still deniable`);
    assert.ok((await sent()).every(([c]) => c !== "integration.secret_lease_unlock"), `${surface}: nothing sent`);
    // Before a hub has said anything: no field yet, and nothing said of a hub that may well offer it.
    await open({ surface, state: "sl-locked", hub: "silent" });
    await until(`!!document.querySelector(".nip-sl .nip-who")`);
    assert.equal(await b.run(`!!document.querySelector(".nip-cred")`), false, `${surface}: none before a welcome`);
    assert.ok(!(await b.run(`document.querySelector(".nip-sl .nip-who").textContent`)).includes("Cannot unlock yet"), surface);
  }
});

test("NI-W4: on an ask answered already the vault's credential is never asked for: no field, no Approve; one half typed goes with its field", async () => {
  const late = `document.querySelector(".nip-sl").textContent.includes("The vault can't be unlocked once an ask is answered.")`;
  for (const surface of ["inbox", "card"]) {
    await open({ surface, state: "sl-locked", ask: "answered" });
    await until(late);
    assert.equal(await b.run(`!!document.querySelector(".nip-cred")`), false, `${surface}: no credential is asked for`);
    assert.ok(!(await b.run(`document.querySelector(".nip-sl .nip-who").textContent`)).includes("Auto-locks after approval"), `${surface}: no approval is promised`);
    const said = await buttons();
    assert.ok(said.includes("Deny") && !said.includes("Approve lease"), `${surface}: ${said}`);

    // Answered elsewhere while it is typed: the field goes, and what was in it; back open, it is empty.
    await open({ surface, state: "sl-locked" });
    await until(`!!document.querySelector(".nip-cred-in")`);
    await typeCred(CRED);
    assert.equal(await b.run(`${unlockBtn}.disabled`), false, surface);
    await b.run(`(globalThis.__nipAsk("answered"), true)`);
    await until(`!document.querySelector(".nip-cred") && ${late}`);
    assert.deepEqual(await leftBehind(CRED), [], `${surface}: nothing of it left`);
    await b.run(`(globalThis.__nipAsk("open"), true)`);
    await until(`!!document.querySelector(".nip-cred-in")`);
    assert.equal(await b.run(`document.querySelector(".nip-cred-in").value`), "", `${surface}: never put back`);
    assert.equal(await b.run(`${unlockBtn}.disabled`), true, surface);
    assert.ok((await sent()).every(([c]) => c !== "integration.secret_lease_unlock"), `${surface}: nothing sent`);
  }
  assert.deepEqual(b.said, []);
});

test("NI-W4: a native shell still proves its owner (Face ID) before the credential goes", async () => {
  await open({ surface: "inbox", state: "sl-locked", bio: "face" });
  await until(`document.querySelector(".nip-sl")?.dataset.verifier === "biometric"`);
  assert.ok((await b.run(`document.querySelector(".nip-cred").textContent`)).includes("Face ID"), "the device's check, as a chip");
  assert.equal(await b.run(`${unlockBtn}.getAttribute("aria-label")`), "Unlock with Face ID");
  await typeCred(CRED);
  await b.run(`${unlockBtn}.click()`);
  await until(`globalThis.__nip.sent.some(([c]) => c === "integration.secret_lease_unlock")`);
  const [, args] = (await sent()).find(([c]) => c === "integration.secret_lease_unlock");
  assert.deepEqual(args, { ask: "ask_lab", part: "p1", credential: CRED, verified_via: "face_id" });
  assert.deepEqual(await leftBehind(CRED), []);
});

test("NI-W4: approved, the vault reads locked again beside the lease's countdown and Revoke; settled, its one word", async () => {
  for (const surface of ["inbox", "card"]) {
    await open({ surface, state: "sl-active" });
    await until(`document.querySelector(".nip-sl")?.dataset.phase === "active"`);
    const who = await b.run(`document.querySelector(".nip-sl .nip-who").textContent`);
    assert.ok(who.includes("Vault locked"), `${surface}: Vault locked`);
    assert.ok(!who.includes("Auto-locks after approval"), `${surface}: no auto-lock chip once answered`);
    assert.match(await b.run(`document.querySelector(".nip-sl .nip-clock")?.textContent.trim() ?? ""`), /^\d+:\d\d$/, `${surface}: the lease's countdown`);
    const bs = await buttons();
    assert.ok(bs.includes("Revoke"), `${surface}: Revoke`);
    assert.ok(!bs.includes("Lock") && !bs.includes("Lock vault"), `${surface}: nothing to lock: the vault locked itself`);
    assert.equal(await b.run(`!!document.querySelector(".nip-cred")`), false, `${surface}: no credential field once answered`);
    for (const [state, word] of [["sl-used", "Used"], ["sl-expired", "Expired"], ["sl-revoked", "Revoked"], ["sl-denied", "Denied"]]) {
      await open({ surface, state });
      await until(`!!document.querySelector(".nip-sl .nip-done .u-chip")`);
      assert.equal(await b.run(`document.querySelector(".nip-sl .nip-done .u-chip").textContent.trim()`), word, `${surface} ${state}`);
    }
    assert.deepEqual(b.said, [], `${surface}: nothing went wrong on the page`);
  }
});

test("NI-P3-C: a lease's unlock, Approve and Lock are the owner's alone; any member may deny it", async () => {
  // The part's own actions (a card's Open thread and Dismiss stand in the same row, after them), and the credential's field.
  const own = () => b.run(`[...document.querySelectorAll(".nip-sl .nip-acts > button")].map((x) => x.textContent.trim())`);
  const trail = () => b.run(`[...document.querySelectorAll(".nip-sl .nip-acts > .ask-trail button")].map((x) => x.textContent.trim())`);
  // The last of the facts, over the answers, and whether the head promises the vault locks again.
  const last = () => b.run(`[...(document.querySelector(".nip-sl .nip-kv > div:last-child")?.children ?? [])].map((x) => x.textContent.trim())`);
  const auto = () => b.run(`!!document.querySelector(".nip-sl .nip-auto")`);
  for (const surface of ["inbox", "card"]) {
    const after = surface === "card" ? ["Open thread", "Dismiss"] : [];
    const drawn = async (state, role, actions, field, hub = "") => {
      const at = `${surface} ${state} ${role} ${hub}`;
      await open({ surface, state, role, ...(hub ? { hub } : {}) });
      await until(`document.querySelector(".nip-sl")?.dataset.verifier === "session"`);
      assert.deepEqual(await own(), actions, at);
      assert.deepEqual(await trail(), after, `${at}: the row's ways out`);
      assert.equal(await b.run(`!!document.querySelector(".nip-cred")`), field, `${at}: the credential's field`);
      if (role === "member") assert.deepEqual(await last(), ["Approver", "Bea"], `${at}: who approves`);
      else assert.equal((await last())[0], "Reason", `${at}: the owner is not told who approves`);
      assert.equal(await auto(), role === "owner" && !hub, `${at}: the auto-lock chip is the owner's`);
      assert.deepEqual(b.said, [], `${at}: nothing went wrong on the page`);
    };
    await drawn("sl-locked", "owner", ["Deny"], true);
    await drawn("sl-unlocked", "owner", ["Approve lease", "Deny", "Lock"], false);
    await drawn("sl-locked", "member", ["Deny"], false);
    // A hub that offers no unlock: the owner's Approve waits, disabled; nobody else reads one.
    await drawn("sl-locked", "owner", ["Approve lease", "Deny"], false, "hidden");
    await drawn("sl-locked", "member", ["Deny"], false, "hidden");
    // An unlock the owner made does not open Approve to anyone else.
    await drawn("sl-unlocked", "member", ["Deny"], false);
    await press("Deny");
    await until(`globalThis.__nip.sent.length > 0`);
    await sleep(200);
    const all = await sent();
    assert.deepEqual(all.map(([c, a]) => [c, a.ask, a.part, a.value]), [["ask.answer", "ask_lab", "p1", { kind: "no" }]], `${surface}: the member's no, alone`);
  }
  // On a phone's card Deny is alone on its line, and Open thread and Dismiss end it, for the owner and for anyone else.
  await b.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: false });
  try {
    for (const [state, role] of [["sl-locked", "owner"], ["sl-locked", "member"], ["sl-unlocked", "member"]]) {
      await open({ surface: "card", state, role });
      await until(`document.querySelector(".nip-sl")?.dataset.verifier === "session"`);
      const mids = await b.run(`[...document.querySelectorAll(".nip-sl .nip-acts button")].map((x) => { const r = x.getBoundingClientRect(); return Math.round(r.top + r.height / 2); })`);
      assert.equal(mids.length, 3, `${state} ${role}: Deny, Open thread, Dismiss`);
      assert.ok(Math.max(...mids) - Math.min(...mids) <= 1, `${state} ${role}: on one line: ${J(mids)}`);
      assert.equal(await b.run(`document.documentElement.scrollWidth <= innerWidth`), true, `${state} ${role}: nothing sideways`);
    }
  } finally {
    await b.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  }
});

test("NI-P3-C: while this member's own row is still unread, an open vault's Approve keeps its place, disabled, and Deny never moves", async () => {
  const row = () => b.run(`[...document.querySelectorAll(".nip-sl .nip-acts > button")].map((x) => { const r = x.getBoundingClientRect(); return { says: x.textContent.trim(), off: x.disabled, left: Math.round(r.left), top: Math.round(r.top) }; })`);
  const deny = (r) => r.find((x) => x.says === "Deny");
  for (const width of [1440, 390]) {
    await b.send("Emulation.setDeviceMetricsOverride", { width, height: width === 390 ? 844 : 900, deviceScaleFactor: 1, mobile: false });
    try {
      for (const surface of ["inbox", "card"]) {
        const at = `${surface} ${width}`;
        const unread = async (state) => {
          await open({ surface, state, role: "unread" });
          await until(`document.querySelector(".nip-sl")?.dataset.verifier === "session"`);
          return row();
        };
        const before = await unread("sl-unlocked");
        assert.deepEqual(before.map((x) => [x.says, x.off]), [["Approve lease", true], ["Deny", false]], `${at}: held, disabled`);
        await b.run(`(globalThis.__nipRole("owner"), true)`);
        await until(`document.querySelector(".nip-sl .nip-acts > button")?.disabled === false`);
        const owner = await row();
        assert.deepEqual(owner.map((x) => x.says), ["Approve lease", "Deny", "Lock"], at);
        assert.deepEqual([deny(owner).left, deny(owner).top], [deny(before).left, deny(before).top], `${at}: Deny stays where it was`);

        // Not the owner after all: Approve goes, and who approves is said.
        await unread("sl-unlocked");
        await b.run(`(globalThis.__nipRole("member"), true)`);
        await until(`document.querySelector(".nip-sl .nip-kv > div:last-child")?.textContent.includes("Bea")`);
        assert.deepEqual((await row()).map((x) => x.says), ["Deny"], at);

        // Locked, nothing is held: the credential's field is what comes, over Deny.
        assert.deepEqual((await unread("sl-locked")).map((x) => x.says), ["Deny"], `${at}: locked`);
        assert.deepEqual(b.said, [], `${at}: nothing went wrong on the page`);
      }
    } finally {
      await b.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    }
  }
});

test("a lab that never draws says why: the page's state, its pending and failed requests, its server and its browser", async () => {
  // A page as the lab's, whose module never comes, beside one that is refused and an error said.
  const held = createServer((req, res) => {
    if (req.url.startsWith("/never.js")) return;
    if (req.url.startsWith("/gone.js")) return res.writeHead(504).end();
    res.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><div id="root"></div><script>console.error("said by the page")</script><script src="/gone.js"></script><script src="/never.js"></script>`);
  });
  await new Promise((r) => held.listen(0, "127.0.0.1", r));
  const at = `http://127.0.0.1:${held.address().port}`;
  let own;
  try {
    own = await browser();
    const { watch } = own;
    // Each step ends on what the browser has told of, never on a time a busy machine would miss. The two waits for
    // the lab and the launch before them (LAUNCH_MS) add up to under the runner's 180 s, so slow ones still say why.
    const held504 = () => !!watch.loader && watch.asked.size === 1 && watch.failed.length > 0 && watch.said.length > 0 && watch.logs.length > 0;
    const stuck = await openLab(own, `${at}/`, { what: "the held page", ms: 40_000, lookMs: 15_000, enough: held504 }).then(() => null, (e) => e.message);
    assert.match(stuck, /^the lab did not draw the held page in \d+ ms\n/);
    assert.match(stuck, /page: document\.readyState loading, children of #root 0, at http/);
    assert.match(stuck, /pending requests \(1\): GET \S+\/never\.js \[no response, \d+ ms\]/);
    assert.match(stuck, /failed requests \(1\): GET \S+\/gone\.js \[HTTP 504\]/);
    assert.match(stuck, /lab server: HTTP 200 in \d+ ms/);
    assert.match(stuck, /page errors \(1\): said by the page/);
    assert.match(stuck, /browser log \(\d+\): .*504/);
    assert.match(stuck, /browser: connected/);

    // The page's process gone as it loads: said then, not after the wait.
    let over = false;
    const opening = openLab(own, `${at}/`, { ms: 40_000 }).then(() => null, (e) => e.message).finally(() => (over = true));
    while (!held504() && !over) await sleep(20);
    await own.send("Page.crash", {}, { timeoutMs: 1_000 }).catch(() => {});
    const crashed = await opening;
    assert.match(crashed, /browser: the page crashed/);
    assert.match(crashed, /document\.readyState not read: the page crashed/);
    assert.ok(Number(crashed.match(/ in (\d+) ms\n/)[1]) < 40_000, crashed);

    // The browser killed: a command it had not answered (a crashed page answers none) is rejected, as is one sent after.
    const asked = assert.rejects(own.send("Runtime.evaluate", { expression: "1" }, { timeoutMs: 60_000 }), /^Error: Runtime\.evaluate \(id \d+\): the browser's debugging socket (closed|failed)/);
    own.close("SIGKILL");
    await asked;
    await assert.rejects(own.send("Runtime.evaluate", { expression: "1" }), /the browser's debugging socket (closed|failed)/);
    assert.equal(own.pending(), 0);
  } finally {
    own?.close();
    held.closeAllConnections();
    await new Promise((r) => held.close(r));
  }
});
