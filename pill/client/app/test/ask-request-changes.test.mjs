// Request changes asks what to change first (bugs/triage #41004, itm_01MABER4RJEESK9MX33W0J625N). On a sign-off whose
// file is pinned (`AskPin`, inline and in Expanded's foot), on a page ask's answer bar (`AnswerBar`) and on its card
// (`AskCard`), Request changes pressed with nothing written opens What changes? instead of sending an empty no; the
// second press (or ⌘/Ctrl+Enter) sends it with the words; Escape and Cancel close it (never the overlay or the ask);
// Undo brings the words back. Send notes and Approve stay one tap.
// Pure first, then the app at 1440, then the visual cells: 1440, 834 and 390 (a finger at the two smaller), Dark and
// Light, What changes? open on a pinned picture's sign-off; on the phone, Expanded's foot and a page ask's bar too.
// PILL_SHOTS keeps the screenshots.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { outOf } from "./crumbs-up.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const read = (f) => asEnglish(readFileSync(resolve(SRC, f), "utf8"));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

// ---- Pure ----

test("shouldPromptForChanges: only with nothing written, no notes waiting, and the field not open yet", async () => {
  const R = await load("asks/requestChanges");
  assert.equal(R.shouldPromptForChanges({ notes: 0, hasComment: false, composerOpen: false }), true, "nothing written: ask first");
  assert.equal(R.shouldPromptForChanges({ notes: 1, hasComment: false, composerOpen: false }), false, "Send notes: one tap");
  assert.equal(R.shouldPromptForChanges({ notes: 3, hasComment: true, composerOpen: true }), false);
  assert.equal(R.shouldPromptForChanges({ notes: 0, hasComment: true, composerOpen: false }), false, "a comment held: one tap");
  assert.equal(R.shouldPromptForChanges({ notes: 0, hasComment: false, composerOpen: true }), false, "open: the press sends");
  assert.equal(R.shouldPromptForChanges({ notes: -1, hasComment: false, composerOpen: false }), true, "a count below none is none");
});

test("a change request sent is remembered for an Undo until forgotten, never an empty one, by ask and part", async () => {
  const R = await load("asks/requestChanges");
  assert.equal(R.rememberedRequest("ask_a", "p"), null);
  R.rememberRequest("ask_a", "p", "Bigger logo.", false);
  assert.deepEqual(R.rememberedRequest("ask_a", "p"), { note: "Bigger logo.", dictated: false });
  assert.deepEqual(R.rememberedRequest("ask_a", "p"), { note: "Bigger logo.", dictated: false }, "read again (drawn again, stepped away and back)");
  R.rememberRequest("ask_a", "p", "Spoken words.", true);
  assert.deepEqual(R.rememberedRequest("ask_a", "p"), { note: "Spoken words.", dictated: true });
  R.rememberRequest("ask_a", "p", "   ", false);
  assert.equal(R.rememberedRequest("ask_a", "p"), null, "an empty request clears what was kept");
  R.rememberRequest("ask_a", "p", "Gone.", false);
  R.forgetRequest("ask_a", "p");
  assert.equal(R.rememberedRequest("ask_a", "p"), null, "Cancel, Approve or notes taking over forget it");
  R.rememberRequest("ask_a", "p", "This part.", false);
  assert.equal(R.rememberedRequest("ask_a", "q"), null, "by part");
  assert.equal(R.rememberedRequest("ask_b", "p"), null, "by ask");
  assert.deepEqual(R.rememberedRequest("ask_a", "p"), { note: "This part.", dictated: false });
});

test("recallRequest: the part's own words win over the copy, and a request too old lets go of its words still held as sent", async (t) => {
  const R = await load("asks/requestChanges");
  let now = 1_000_000;
  t.mock.method(Date, "now", () => now);
  assert.equal(R.recallRequest("ask_r", "p", {}), null, "nothing remembered: nothing");
  R.rememberRequest("ask_r", "p", "Bigger logo.", false);
  assert.deepEqual(R.recallRequest("ask_r", "p", { note: "Bigger logo." }), { reopen: { note: "Bigger logo.", dictated: false } }, "Undo: the words as sent");
  assert.deepEqual(R.recallRequest("ask_r", "p", {}), { reopen: { note: "Bigger logo.", dictated: false } }, "let go of on the part (the no answered): the copy");
  assert.deepEqual(R.recallRequest("ask_r", "p", { note: "  " }), { reopen: { note: "Bigger logo.", dictated: false } }, "an empty field is not words");
  // Edited on a thread's card after the Undo: those words open, and the copy follows them.
  assert.deepEqual(R.recallRequest("ask_r", "p", { note: "Bigger logo, and blue.", dictated: true }), { reopen: { note: "Bigger logo, and blue.", dictated: true } });
  assert.deepEqual(R.rememberedRequest("ask_r", "p"), { note: "Bigger logo, and blue.", dictated: true }, "the copy aligned");
  assert.deepEqual(R.recallRequest("ask_r", "p", {}), { reopen: { note: "Bigger logo, and blue.", dictated: true } });
  // Aligning never keeps it longer: it is as old as the request sent.
  now += 10 * 60_000 + 1;
  assert.deepEqual(R.recallRequest("ask_r", "p", { note: "Bigger logo, and blue." }), { letGo: true }, "too old, still held as sent: let go of");
  assert.equal(R.recallRequest("ask_r", "p", { note: "Bigger logo, and blue." }), null, "and forgotten");
  R.rememberRequest("ask_r", "q", "Crop it.", false);
  now += 10 * 60_000 + 1;
  assert.equal(R.recallRequest("ask_r", "q", { note: "Crop it, a comment of my own." }), null, "too old, words edited since: they stay");
  assert.equal(R.rememberedRequest("ask_r", "q"), null);
  R.rememberRequest("ask_r", "s", "Crop it.", false);
  now += 10 * 60_000 + 1;
  assert.equal(R.recallRequest("ask_r", "s", {}), null, "too old, nothing held: nothing to let go of");
  R.rememberRequest("ask_r", "u", "Crop it.", false);
  now += 10 * 60_000;
  assert.deepEqual(R.recallRequest("ask_r", "u", { note: "Crop it." }), { reopen: { note: "Crop it.", dictated: false } }, "ten minutes to the millisecond: still opens");
});

test("the wiring: AskView hands the pin its part, AskPin asks first, the bar and the card ask on a page", () => {
  const view = read("asks/AskView.tsx");
  assert.match(view, /part=\{pinVerdict\(\) \? str\(qs\(\)\[0\]!\.part\.id\) : undefined\}/);
  assert.match(view, /thread=\{threadId\(\)\}/);
  assert.match(view, /composer=\{RequestComposer\}/);
  // A and the Review queue's Enter never press What changes?'s send; with it open they put the caret in it.
  assert.match(view, /const PRIMARY = RQ_PRIMARY;/);
  assert.match(read("asks/reviewQueue.ts"), /export const RQ_PRIMARY = ":is\(\.akb:not\(\.is-req, \.akb-slot\), \.akp-answers:not\(\.is-req\)\) \.btn\.pri";/);
  assert.equal((view.match(/:is\(\.akb, \.akp-answers\) \.btn\.pri/g) ?? []).length, 0, "no primary lookup left that can reach an open composer");
  assert.equal((view.match(/focusOpenRequest\(/g) ?? []).length, 3, "declared, and used by the queue's Enter and by A");
  const pin = read("asks/AskPin.tsx");
  assert.ok(!/dictation\/|from "\.\/AskCard"|from "\.\/Questions"/.test(pin), "the pin carries no mic or answer bar code (its harness stubs them away)");
  // Only a change request sent from the pin opens What changes? again: never a comment written on a thread's card.
  assert.match(pin, /const recalled = recallRequest\(ask, part, heldNow\(ask, part\)\);/);
  assert.match(pin, /const back = recalled && "reopen" in recalled \? recalled\.reopen : null;/, "it opens only on a request remembered (`recallRequest`)");
  assert.ok(!/heldOf\(ask, part\)\.note|h\.note \?\? ""\)\.trim\(\) \? \{ note: h\.note/.test(pin), "a held comment alone never reopens it");
  // A request too old to open again takes its words, still held as sent, with it: before notes take over, too.
  const letGo = pin.indexOf('if (recalled && "letGo" in recalled) hold(ask, part, { note: undefined, dictated: undefined });');
  assert.ok(letGo > 0 && letGo < pin.indexOf("if (noted) {", letGo - 400), "let go before Send notes can carry them");
  assert.match(pin, /if \(arrived && !voiced && untrack\(requesting\) && !untrack\(reqText\)\.trim\(\)\) \{\s+moved\(\[`ask:\$\{ask\}`\]\);\s+dropRequest\(ask, part\);/, "notes arriving take over only an empty composer whose mic rests, and the answers drawn in its place are guarded");
  assert.match(read("asks/Questions.tsx"), /props\.onVoice\?\.\(voice\.mic, on\);/, "the composer tells the pin while its mic is in use");
  assert.match(pin, /shouldPromptForChanges\(\{ notes: totalNotes\(\), hasComment: commentHeld\(heldOf\(props\.ask, props\.part\)\), composerOpen: requesting\(\) \}\)/);
  // The field above its buttons: a stray second tap lands in it.
  const bar = read("asks/Questions.tsx");
  const comp = bar.slice(bar.indexOf("export function RequestComposer"));
  assert.match(comp, /aria-label="What changes\?"/);
  assert.match(comp, /placeholder="What changes\?"/);
  assert.match(comp, /e\.stopPropagation\(\)/, "Escape stays in the composer");
  assert.match(comp, /<div class=\{\["akp-req", \{ "is-line": props\.line \}\]\} onKeyDown=\{onKey\}>/, "Escape caught on the whole composer, Cancel and the send too");
  assert.match(comp, /if \(e\.detail > 0 && clickStart\(e\) < openedAt \+ HOLD\) return;/, "a double tap's second press never sends");
  assert.match(comp, /disabled=\{props\.busy\}\s+onClick=\{\(e\) => \{\s+\/\/ The double tap that opened it never closes it again/, "Cancel held while the request goes, and never closed by the opening double tap");
  assert.ok(comp.indexOf("<textarea") < comp.indexOf('class="akp-req-acts"'), "the field before the buttons");
  assert.match(bar, /prompt=\{prompting\(\) \? "What changes\?" : undefined\}/);
  assert.match(bar, /k\(\) === "page"/);
  assert.match(bar, /class=\{\{ akb: true, "is-req": requestPrompt\(\) \}\}/);
  assert.match(bar, /if \(e\.detail > 0 && clickStart\(e\) < promptAt \+ HOLD\) return;/);
  assert.match(bar, /onKeyDown=\{promptKey\}>/);
  const card = read("asks/AskCard.tsx");
  assert.match(card, /onClick=\{\(e\) => requestChanges\(e\)\}/);
  assert.match(card, /const surface = row\?\.closest\("\.pt"\) \?\?/, "the card's own part's comment, never another's");
  // Found before the comment opens.
  const rc = card.slice(card.indexOf("const requestChanges = "), card.indexOf("const words = () =>", card.indexOf("const requestChanges = ")));
  assert.ok(rc.indexOf("const surface = ") > 0 && rc.indexOf("const surface = ") < rc.indexOf('hold(props.ask, id(), { note: "" });'), "the surface is found before hold");
  assert.ok(rc.indexOf('hold(props.ask, id(), { note: "" });') < rc.indexOf("flush();"));
  assert.match(rc, /surface\?\.querySelector<HTMLTextAreaElement>\("\.anote:not\(\.akp-req-f\) > textarea"\)/, "that part's comment, never the composer of a pinned file");
  const css = read("asks/ask-view.css");
  assert.doesNotMatch(css, /\.akp-req>\.akp-req-f>textarea\{font-size/, "the field keeps its own type under a finger");
  assert.ok(!/\.akp-req\.is-line\{flex-direction:row/.test(css), "the field over its buttons in a foot too, at every width");
  assert.match(css, /\.akp-req\.is-line>\.akp-req-acts\{justify-content:flex-end\}/);
  assert.ok(!read("design/asks-focus.css").includes("akp-req"), "asks-focus.css untouched");
});

// ---- The app ----

const card = (title) => `[...document.querySelectorAll('.main.akv')].find((v) => v.querySelector('h1')?.textContent.trim() === ${J(title)})`;
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const pinButtons = (scope) => `[...${scope}.querySelectorAll('.akp-answers > button')].map((b) => (b.classList.contains('pri') ? '*' : '') + b.textContent.trim())`;
const reqButtons = (scope) => `[...${scope}.querySelectorAll('.akp-req-acts > button')].map((b) => (b.classList.contains('pri') ? '*' : '') + b.textContent.trim())`;
const barButtons = (scope) => `[...${scope}.querySelectorAll('.akb .acts > button:not(.akb-cm)')].map((b) => (b.classList.contains('pri') ? '*' : '') + b.textContent.trim())`;
const clickText = (scope, sel, text) => `([...${scope}.querySelectorAll(${J(sel)})].find((b) => b.textContent.trim() === ${J(text)} && b.getClientRects().length > 0).click(), true)`;
const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
};
const key = async (app, k, opts = {}) => {
  const base = { key: k, code: k, windowsVirtualKeyCode: k === "Escape" ? 27 : k === "Enter" ? 13 : 0, modifiers: opts.ctrl ? 2 : 0 };
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...base });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
};
/** A typed letter, A or the like, with nothing focused that takes words. */
const letter = async (app, ch) => {
  const base = { key: ch, code: `Key${ch.toUpperCase()}`, windowsVirtualKeyCode: ch.toUpperCase().charCodeAt(0) };
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", text: ch, ...base });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
};
/** The middle of an element, in the page's pixels. */
const middleOf = (app, el) => app.run(`(() => { const r = ${el}.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
/** Two presses at once on the same spot, as a double click (a mouse) or a double tap (a finger) lands them. */
async function doublePress(app, [x, y], finger) {
  if (finger) {
    for (let i = 0; i < 2; i++) {
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    }
    return;
  }
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  for (const clickCount of [1, 2]) {
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount });
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount });
  }
}
/** The ask opened from the Inbox list, as the member opens one (A and Undo's reopening work from there). */
async function openFromList(app, project, ask) {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
  const row = `document.querySelector('.main .ar[data-ask=${J(ask)}]')`;
  await app.until(`(() => { if (!${row}) { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); } return !!${row}; })()`, 20_000);
  await app.run(`(${row}.scrollIntoView({ block: 'center' }), true)`);
  await sleep(500);
  await app.run(`(${row}.click(), true)`);
  await app.until(`!!document.querySelector('.main.akv[data-ask=${J(ask)}]')`, 15_000);
}
/** A note on the page drawn in `scope`, as the member adds one: Add notes, a paragraph, its words (asks-send-notes). */
async function notePage(app, scope, words) {
  await app.until(`!!${scope}.querySelector('.pgr .rvpg p, .pgr .pgc p')`, 20_000);
  await app.run(clickText(`${scope}.querySelector('.pgr-a')`, "button", "Add notes"));
  await app.until(`${scope}.querySelector('.pgr .rvpg')?.classList.contains('on')`);
  let open = false;
  for (let i = 0; i < 4 && !open; i++) {
    await app.run(`${scope}.querySelector('.pgr .rvpg p').scrollIntoView({ block: 'center' })`);
    await app.run(`${scope}.querySelector('.pgr .rvpg p').click()`);
    open = await app.until(`!!${scope}.querySelector('.pgr .cmb textarea')`, 4_000).then(() => true, () => false);
  }
  assert.ok(open, "a note's field opened on the page");
  await app.run(typeInto(`${scope}.querySelector('.pgr .cmb textarea')`, words));
  await app.run(clickText(`${scope}.querySelector('.pgr .cmb')`, "button", "Add note"));
}
async function coarse(app, on) {
  await app.send("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: on ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
}
async function shoot(app, name) {
  if (!SHOTS) return;
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(g.data, "base64"));
}
function lintChecks() {
  const src = readFileSync(join(here, "layout-lint.mjs"), "utf8");
  const body = (start, end = "})()`;") => {
    const i = src.indexOf(start);
    assert.ok(i >= 0, `layout-lint.mjs has ${start}`);
    const from = i + start.length;
    const to = src.indexOf(end, from);
    return src.slice(from, to + end.length - 2);
  };
  const audit = new Function(`return \`${body("const AUDIT_EXPR = `")}\`;`)();
  const floors = new Function("phone", `return \`${body("const FLOORS_EXPR = (phone) => `")}\`;`);
  return { audit, floors };
}

/** A poster, 960×600: a dusk gradient, a sun and a headline band, so a pinned picture reads as one in the screenshots. */
function poster(w = 960, h = 600) {
  const crcT = new Int32Array(256).map((_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c;
  });
  const crc = (b) => {
    let c = -1;
    for (const x of b) c = crcT[(c ^ x) & 0xff] ^ (c >>> 8);
    return (c ^ -1) >>> 0;
  };
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type), data]);
    const c = Buffer.alloc(4);
    c.writeUInt32BE(crc(td));
    return Buffer.concat([len, td, c]);
  };
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) {
    raw[y * (w * 3 + 1)] = 0;
    for (let x = 0; x < w; x++) {
      const t = y / h;
      let r = 40 + 200 * t, g = 30 + 90 * t, b = 110 - 60 * t;
      const dx = x - w * 0.68, dy = y - h * 0.58;
      if (dx * dx + dy * dy < (h * 0.16) ** 2) (r = 250), (g = 196), (b = 92);
      if (y > h * 0.14 && y < h * 0.26 && x > w * 0.08 && x < w * 0.56) (r = 245), (g = 240), (b = 232);
      if (y > h * 0.3 && y < h * 0.34 && x > w * 0.08 && x < w * 0.4) (r = 210), (g = 200), (b = 190);
      if (y > h * 0.82) (r = 24), (g = 22), (b = 40);
      const o = y * (w * 3 + 1) + 1 + x * 3;
      raw[o] = r;
      raw[o + 1] = g;
      raw[o + 2] = b;
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

/** A thread with a pinned poster and a sign-off ask on it: its ask's id and title. */
async function seedPinnedSignOff(hub, tag, { page = false } = {}) {
  const { cmd, rows, hubRead, registerKept } = await import("./deliverables-seed.mjs");
  const project = rows(hub, "project")[0]?.id ?? null;
  const ttl = `Launch poster ${tag} ${Date.now().toString(36)}`;
  cmd(hub, "thread.create", { ...(project ? { project } : { project: null }), title: ttl, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === ttl)?.id;
  assert.ok(thread, "the thread");
  const deliverable = registerKept(hub, { project, thread, name: "launch-poster.png", mime: "image/png", bytes: poster() });
  const head = hubRead(hub, "deliverables.get", { deliverable })?.head?.id;
  assert.ok(head, "the poster's revision");
  const title = `Sign off the launch poster ${tag}`;
  let blocks;
  if (page) {
    const made = J(cmd(hub, "page.create", { project, title: `poster-brief-${tag}.md`, kind: "markdown", content: "# Poster brief\n\nThe headline reads Spring Launch.\n\nThe sun sits low on the right." })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    assert.ok(made, "the brief");
    blocks = [{ kind: "page", page: made }];
  }
  cmd(hub, "ask.raise", { thread, title, context: "The poster for the spring launch, before it goes to print on Friday.", ...(blocks ? { blocks } : {}), parts: [{ id: "ok", kind: "sign_off", what: "The launch poster", proofs: [{ what: "The poster", version: "v1" }] }] }, thread);
  const ask = rows(hub, "ask").find((a) => a.title === title && a.state === "open")?.id;
  assert.ok(ask, "the ask");
  cmd(hub, "deliverable.pin", { ask, deliverables: [{ deliverable, revision: head }] });
  return { project, thread, ask, title, deliverable };
}

/** A page ask in a thread: its id and title. */
async function seedPageAsk(hub, tag, { context = "The plan, before it goes to the team." } = {}) {
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const project = rows(hub, "project")[0]?.id ?? null;
  const ttl = `Launch plan ${tag} ${Date.now().toString(36)}`;
  cmd(hub, "thread.create", { ...(project ? { project } : { project: null }), title: ttl, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === ttl)?.id;
  const out = cmd(hub, "page.create", { project, title: `launch-plan-${tag}.md`, kind: "markdown", content: "# Launch plan\n\nWe ship in the spring, with the whole team.\n\nThe budget is set at the start of the quarter." });
  const page = J(out).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
  assert.ok(page, "the page");
  const title = `Read the launch plan ${tag}`;
  cmd(hub, "ask.raise", { thread, title, context, parts: [{ id: "pg", kind: "page", page }] }, thread);
  const ask = rows(hub, "ask").find((a) => a.title === title && a.state === "open")?.id;
  assert.ok(ask, "the page ask");
  return { project, thread, ask, title };
}

const spy = `(() => { const p = __pill.the(); if (p.__rqspy) return true; p.__rqspy = true; window.__sent = [];
  const o = p.send.bind(p);
  p.send = (n, a, x) => { window.__sent.push([n, JSON.parse(JSON.stringify(a ?? {}))]); return o(n, a, x); };
  return true; })()`;
const answersSent = `window.__sent.filter(([n]) => n === 'ask.answer').map(([, a]) => a)`;

test("Request changes asks what changes first: pinned inline, Escape and Cancel, the request sent with its words, Undo brings them back, Expanded's foot, a page ask's bar, its card in a thread", { skip: !existsSync(HUB) && "needs target/release/pill-hub" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const answerOf = (ask) => waitFor(`${ask} answered`, () => rows(app.hub, "ask").find((a) => a.id === ask)?.parts?.[0]?.answer ?? null);
    const go = (project, ask) => app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);

    // (a) Inline: opens, Escape closes it with the focus back, Cancel drops the words, the request goes with them.
    const s = await seedPinnedSignOff(app.hub, "flow");
    await app.run(spy);
    // From the Inbox list, as the member opens it: A answers there, and Undo opens it again in place.
    await openFromList(app, s.project, s.ask);
    const c = card(s.title);
    await app.until(`${J(J(["*Approve", "Request changes"]))} === JSON.stringify(${pinButtons(c)})`, 30_000);
    await app.run(clickText(c, ".akp-answers > button", "Request changes"));
    await app.until(`!!${c}.querySelector('.akp-answers .akp-req textarea')`, 5_000);
    assert.equal(await app.run(`document.activeElement === ${c}.querySelector('.akp-answers .akp-req textarea')`), true, "the caret in What changes?");
    assert.equal(await app.run(`${c}.querySelector('.akp-req textarea').getAttribute('aria-label')`), "What changes?");
    assert.deepEqual(await app.run(reqButtons(c)), ["Cancel", "Request changes"], "empty: Request changes not filled");
    assert.deepEqual(await app.run(answersSent), [], "nothing sent on the first press");
    await key(app, "Escape");
    await app.until(`!${c}.querySelector('.akp-req') && ${J(J(["*Approve", "Request changes"]))} === JSON.stringify(${pinButtons(c)})`, 5_000);
    assert.equal(await app.run(`document.activeElement?.textContent.trim()`), "Request changes", "the focus back on Request changes");
    assert.ok(await app.run(`!!${card(s.title)}`), "Escape never left the ask");
    // Cancel drops what was typed: Approve then carries no note.
    await app.run(clickText(c, ".akp-answers > button", "Request changes"));
    await app.until(`!!${c}.querySelector('.akp-req textarea')`, 5_000);
    await app.run(typeInto(`${c}.querySelector('.akp-req textarea')`, "Dropped words."));
    await app.until(`${J(J(["Cancel", "*Request changes"]))} === JSON.stringify(${reqButtons(c)})`, 5_000);
    await app.run(clickText(c, ".akp-req-acts > button", "Cancel"));
    await app.until(`!${c}.querySelector('.akp-req')`, 5_000);
    assert.equal(await app.run(`__pill.the() && (${c}.querySelector('.akp-req') === null)`), true);
    // Again, typed, sent.
    await app.run(clickText(c, ".akp-answers > button", "Request changes"));
    await app.until(`!!${c}.querySelector('.akp-req textarea')`, 5_000);
    assert.equal(await app.run(`${c}.querySelector('.akp-req textarea').value`), "", "Cancel left nothing behind");
    await app.run(typeInto(`${c}.querySelector('.akp-req textarea')`, "Make the headline larger."));
    await app.run(clickText(c, ".akp-req-acts > button", "Request changes"));
    const a1 = await answerOf(s.ask);
    assert.deepEqual(a1.value, { kind: "no" });
    assert.equal(a1.note, "Make the headline larger.");

    // (b) Undo opens it again in place, What changes? open with the words and the caret in it. A then puts the caret
    // back in it, never the request sent again; Cancel drops the words, and Approve then goes with no note.
    const undo = `document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-a[data-undo]:not(:disabled)')`;
    await app.until(`!!${undo}`, 10_000);
    await app.run(`(${undo}.click(), true)`);
    await waitFor("taken back", () => rows(app.hub, "ask").find((a) => a.id === s.ask && a.state === "open" && !a.parts?.[0]?.answer));
    const back = card(s.title);
    await app.until(`${back}?.querySelector('.akp-req textarea')?.value === 'Make the headline larger.'`, 15_000);
    assert.deepEqual(await app.run(reqButtons(back)), ["Cancel", "*Request changes"]);
    await app.until(`document.activeElement === ${back}.querySelector('.akp-req textarea')`, 5_000);
    const sentBefore = (await app.run(answersSent)).length;
    await app.run(`(document.activeElement.blur(), true)`);
    await sleep(500);
    await letter(app, "a");
    await sleep(900);
    assert.equal((await app.run(answersSent)).length, sentBefore, "A never sends What changes? again");
    assert.equal(rows(app.hub, "ask").find((a) => a.id === s.ask)?.parts?.[0]?.answer ?? null, null, "still open on the hub");
    assert.equal(await app.run(`document.activeElement === ${back}.querySelector('.akp-req textarea')`), true, "A puts the caret in What changes?");
    await app.run(clickText(back, ".akp-req-acts > button", "Cancel"));
    await app.until(`${J(J(["*Approve", "Request changes"]))} === JSON.stringify(${pinButtons(back)})`, 5_000);
    await app.run(clickText(back, ".akp-answers > button", "Approve"));
    const yes = await waitFor("approved", () => rows(app.hub, "ask").find((a) => a.id === s.ask)?.parts?.[0]?.answer ?? null);
    assert.deepEqual(yes.value, { kind: "yes" });
    assert.ok(!yes.note, `Cancel left no words on Approve: ${J(yes.note)}`);

    // (c) Expanded: the foot's What changes?; Escape closes it, never the overlay; ⌘/Ctrl+Enter sends.
    const e = await seedPinnedSignOff(app.hub, "expanded");
    await go(e.project, e.ask);
    const ec = card(e.title);
    await app.until(`${J(J(["*Approve", "Request changes"]))} === JSON.stringify(${pinButtons(ec)})`, 30_000);
    // The file's bar draws Expand once the file has loaded.
    const expand = `[...${ec}.querySelectorAll('.akpin section.dlv :is(.dlv-expand, .dlv-btn, .dlv-icon-btn)')].find((x) => x.classList.contains('dlv-expand') || /^expand$/i.test(x.textContent.trim() || x.getAttribute('aria-label') || ''))`;
    await app.until(`!!${expand}`, 30_000);
    await app.run(`(${expand}.click(), true)`);
    const foot = `document.querySelector('.dlv-host-foot')`;
    await app.until(`!!${foot}?.querySelector('.akp-answers [data-req]')`, 20_000);
    await sleep(500);
    // A double click on Request changes: the first opens What changes?, the second (on the send now under the pointer)
    // sends nothing. That second press leaves the focus on what it landed on, inside What changes?: Escape from there
    // still closes it, never the overlay.
    await doublePress(app, await middleOf(app, `${foot}.querySelector('.akp-answers [data-req]')`), false);
    await app.until(`!!${foot}.querySelector('.akp-req textarea')`, 5_000);
    await sleep(900);
    assert.equal(rows(app.hub, "ask").find((a) => a.id === e.ask)?.parts?.[0]?.answer ?? null, null, "a double click sends no empty no");
    assert.equal(await app.run(`!!document.activeElement?.closest('.akp-req')`), true, "the focus inside What changes?");
    await key(app, "Escape");
    await app.until(`!${foot}?.querySelector('.akp-req') && !!${foot}?.querySelector('.akp-answers [data-req]')`, 5_000);
    assert.ok(await app.run(`!!document.querySelector('.akp-file:is([data-placement=fullpage],[data-placement=compare])')`), "the overlay stays open");
    // Escape with the focus on the composer's own Cancel: it closes, the overlay stays.
    await app.run(`(${foot}.querySelector('.akp-answers [data-req]').click(), true)`);
    await app.until(`!!${foot}.querySelector('.akp-req textarea')`, 5_000);
    await app.run(`([...${foot}.querySelectorAll('.akp-req-acts > button')].find((b) => b.textContent.trim() === 'Cancel').focus(), true)`);
    await key(app, "Escape");
    await app.until(`!${foot}?.querySelector('.akp-req') && !!${foot}?.querySelector('.akp-answers [data-req]')`, 5_000);
    assert.ok(await app.run(`!!document.querySelector('.akp-file:is([data-placement=fullpage],[data-placement=compare])')`), "Escape on Cancel closes What changes?, never the overlay");
    await app.run(`(${foot}.querySelector('.akp-answers [data-req]').click(), true)`);
    await app.until(`!!${foot}.querySelector('.akp-req textarea')`, 5_000);
    await app.run(typeInto(`${foot}.querySelector('.akp-req textarea')`, "Crop tighter on the sun."));
    await app.run(`(${foot}.querySelector('.akp-req textarea').focus(), true)`);
    await key(app, "Enter", { ctrl: true });
    const a2 = await answerOf(e.ask);
    assert.deepEqual([a2.value, a2.note], [{ kind: "no" }, "Crop tighter on the sun."]);

    // (d) A page ask's bar: What changes?, Cancel, then sent with the words.
    const pg = await seedPageAsk(app.hub, "bar");
    await go(pg.project, pg.ask);
    const pc = card(pg.title);
    await app.until(`${J(J(["*Approve", "Request changes", "Answer in words"]))} === JSON.stringify(${barButtons(pc)})`, 20_000);
    await sleep(500);
    // A double click on the bar's Request changes: the prompt opens, nothing goes.
    const at = await middleOf(app, `[...${pc}.querySelectorAll('.akb .acts > button')].find((b) => b.textContent.trim() === 'Request changes')`);
    await doublePress(app, at, false);
    await app.until(`${J(J(["Cancel", "Request changes"]))} === JSON.stringify(${barButtons(pc)})`, 5_000).catch(async (err) => {
      const seen = await app.run(`({ buttons: ${barButtons(pc)}, under: document.elementFromPoint(${at[0]}, ${at[1]})?.textContent?.trim().slice(0, 40), sent: ${answersSent} })`);
      throw new Error(`the bar after a double click: ${J(seen)} (${err.message})`);
    });
    await sleep(900);
    assert.equal(rows(app.hub, "ask").find((a) => a.id === pg.ask)?.parts?.[0]?.answer ?? null, null, "a double click on the bar sends no empty no");
    assert.equal(await app.run(`${pc}.querySelector('.akb').classList.contains('is-req')`), true, "the bar is marked while it asks");
    assert.equal(await app.run(`${pc}.querySelector('.akb .akf-w textarea').placeholder`), "What changes?");
    // The double click's second press leaves the focus on what it landed on, in the bar's row: Escape from there closes.
    assert.equal(await app.run(`!!document.activeElement?.closest('.akb-row')`), true, "the focus in the bar's row");
    assert.equal(rows(app.hub, "ask").find((a) => a.id === pg.ask)?.parts?.[0]?.answer ?? null, null, "nothing sent on the first press");
    await key(app, "Escape");
    await app.until(`${J(J(["*Approve", "Request changes", "Answer in words"]))} === JSON.stringify(${barButtons(pc)})`, 5_000);
    assert.ok(await app.run(`!!${card(pg.title)}`), "Escape never left the ask");
    await app.run(clickText(pc, ".akb .acts > button", "Request changes"));
    await app.until(`!!${pc}.querySelector('.akb .akf-w textarea')`, 5_000);
    await app.run(typeInto(`${pc}.querySelector('.akb .akf-w textarea')`, "Say which week."));
    await app.until(`${J(J(["Cancel", "*Request changes"]))} === JSON.stringify(${barButtons(pc)})`, 5_000);
    await app.run(clickText(pc, ".akb .acts > button", "Request changes"));
    const a3 = await answerOf(pg.ask);
    assert.deepEqual([a3.value, a3.note], [{ kind: "no" }, "Say which week."]);

    // (e) Notes arriving while What changes? is open: empty, it closes and Send notes goes in one tap with no words;
    // holding words, it stays, and its send carries them.
    const n1 = await seedPinnedSignOff(app.hub, "notes-empty", { page: true });
    await go(n1.project, n1.ask);
    const nc1 = card(n1.title);
    await app.until(`${J(J(["*Approve", "Request changes"]))} === JSON.stringify(${pinButtons(nc1)})`, 30_000);
    await app.run(clickText(nc1, ".akp-answers > button", "Request changes"));
    await app.until(`!!${nc1}.querySelector('.akp-req textarea')`, 5_000);
    await notePage(app, nc1, "Say which week.");
    await app.until(`!${nc1}.querySelector('.akp-req') && ${J(J(["*Send notes", "Approve"]))} === JSON.stringify(${pinButtons(nc1)})`, 10_000);
    // The answers came under the pointer by themselves: they take a press once they have stood a moment (`focusQueue.ts`).
    await sleep(600);
    await app.run(clickText(nc1, ".akp-answers > button", "Send notes"));
    const sn = await answerOf(n1.ask);
    assert.deepEqual(sn.value, { kind: "no" }, "Send notes, one tap");
    assert.ok(!sn.note, `no words with it: ${J(sn.note)}`);
    const n2 = await seedPinnedSignOff(app.hub, "notes-words", { page: true });
    await go(n2.project, n2.ask);
    const nc2 = card(n2.title);
    await app.until(`${J(J(["*Approve", "Request changes"]))} === JSON.stringify(${pinButtons(nc2)})`, 30_000);
    await app.run(clickText(nc2, ".akp-answers > button", "Request changes"));
    await app.until(`!!${nc2}.querySelector('.akp-req textarea')`, 5_000);
    await app.run(typeInto(`${nc2}.querySelector('.akp-req textarea')`, "Keep these words."));
    await notePage(app, nc2, "And name the week.");
    await sleep(600);
    assert.equal(await app.run(`${nc2}.querySelector('.akp-req textarea')?.value`), "Keep these words.", "the words stay with notes arriving");
    await app.run(clickText(nc2, ".akp-req-acts > button", "Request changes"));
    const kw = await answerOf(n2.ask);
    assert.deepEqual([kw.value, kw.note], [{ kind: "no" }, "Keep these words."]);

    // (f) A page ask's card in its thread: Request changes with nothing written opens the card's comment as What
    // changes?, the caret in it; pressed again, it sends with the words.
    const rd = await seedPageAsk(app.hub, "card");
    await app.run(`__pill.go({ project: ${J(rd.project)}, screen: { kind: "thread", id: ${J(rd.thread)} } })`);
    // Its card in the thread (`article.ask`), not the ask's own screen.
    const rdCard = `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(rd.title)})`;
    await app.until(`(() => { const c = ${rdCard}; if (c) c.scrollIntoView({ block: 'center' }); return [...(c?.querySelectorAll('.acts .btn') ?? [])].some((b) => b.textContent.trim() === 'Request changes'); })()`, 20_000).catch(async (err) => {
      const seen = await app.run(`({ cards: [...document.querySelectorAll('article.ask')].map((a) => [a.querySelector('h3')?.textContent?.trim().slice(0, 60), [...a.querySelectorAll('.acts .btn')].map((b) => b.textContent.trim())]), main: document.querySelector('main, .main')?.className ?? null })`);
      throw new Error(`the card: ${J(seen)} (${err.message})`);
    });
    await app.run(clickText(rdCard, ".acts .btn", "Request changes"));
    const rpField = `${rdCard}.querySelector('.anote:not(.akp-req-f) > textarea')`;
    await app.until(`!!${rpField}`, 5_000);
    assert.equal(rows(app.hub, "ask").find((a) => a.id === rd.ask)?.parts?.[0]?.answer ?? null, null, "nothing sent on the first press");
    assert.deepEqual(await app.run(`[${rpField}.placeholder, ${rpField}.getAttribute('aria-label')]`), ["What changes?", "What changes?"], "the card's comment relabelled");
    await app.until(`document.activeElement === ${rpField}`, 5_000);
    await app.run(typeInto(rpField, "Name the speakers."));
    await app.run(clickText(rdCard, ".acts .btn", "Request changes"));
    const a4 = await answerOf(rd.ask);
    assert.deepEqual([a4.value, a4.note], [{ kind: "no" }, "Name the speakers."]);

    const errors = app.said.filter((x) => (x.level === "error" && !x.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(x.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

for (const [width, height] of [
  [1440, 900],
  [834, 1194],
  [390, 844],
]) {
  test(`What changes? at ${width}, Dark and Light: open on a pinned picture's sign-off, fitting, every floor of layout-lint held`, { skip: !existsSync(HUB) && "needs target/release/pill-hub" }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    const lint = lintChecks();
    const phone = width <= 600;
    const finger = width < 1440;
    try {
      if (finger) await coarse(app, true);
      for (const mode of ["ink", "paper"]) {
        const tag = `${width}-${mode}`;
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        const check = async (what, scope) => {
          await sleep(300);
          const wide = await app.run(`document.scrollingElement.scrollWidth - window.innerWidth`);
          assert.ok(wide <= 1, `${tag} ${what}: the page runs ${wide}px past the screen`);
          // Every control of What changes? (and the bar's) whole on the screen: none cut at an edge.
          const cut = await app.run(`[...${scope}.querySelectorAll('.akp-req .btn, .akp-req textarea, .akb .acts > .btn')].filter((b) => b.getClientRects().length).map((b) => { const r = b.getBoundingClientRect(); return { t: b.textContent.trim() || b.tagName, l: Math.round(r.left), r: Math.round(r.right), sw: b.scrollWidth, cw: b.clientWidth }; }).filter((x) => x.l < 0 || x.r > window.innerWidth + 0.5 || x.sw > x.cw + 1)`);
          assert.deepEqual(cut, [], `${tag} ${what}: a control cut at the screen's edge or by its own words`);
          const issues = [];
          for (const x of await app.run(lint.audit)) issues.push(x);
          const floors = await app.run(lint.floors(phone));
          for (const x of floors.issues) issues.push(x);
          for (const x of floors.taps.cut) issues.push({ rule: "touch-target-cut", detail: x.detail, within: x.within });
          const mine = issues.filter((x) => /akp-req|akp-answers|akb|akf/.test(J(x)));
          assert.deepEqual(mine, [], `${tag} ${what}: layout-lint`);
          if (finger) {
            const t = await app.run(`[...${scope}.querySelectorAll('.akp-req-acts > .btn, .akb .acts > .btn')].filter((b) => b.getClientRects().length).map((b) => { const r = b.getBoundingClientRect(); return Math.min(r.width, r.height); })`);
            assert.ok(t.length >= 2 && t.every((v) => v >= 44), `${tag} ${what}: every target thumb-sized: ${J(t)}`);
            const fs = await app.run(`(() => { const f = ${scope}.querySelector('.akp-req textarea'); return f ? parseFloat(getComputedStyle(f).fontSize) : 13; })()`);
            assert.ok(fs < 16, `${tag} ${what}: the field in its own type under a finger, never blown up to 16px (${fs})`);
          }
        };
        const s = await seedPinnedSignOff(app.hub, tag);
        await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", ask: ${J(s.ask)} } })`);
        const c = card(s.title);
        await app.until(`${J(J(["*Approve", "Request changes"]))} === JSON.stringify(${pinButtons(c)})`, 30_000);
        await app.until(`(() => { const i = ${c}.querySelector('.akpin img'); return !i || (i.complete && i.naturalWidth > 0); })()`, 15_000).catch(() => {});
        await app.run(clickText(c, ".akp-answers > button", "Request changes"));
        await app.until(`!!${c}.querySelector('.akp-answers .akp-req textarea')`, 5_000);
        await app.run(typeInto(`${c}.querySelector('.akp-req textarea')`, "Make the headline larger and swap the sun for the darker sky."));
        await app.run(`(${c}.querySelector('.akp-req').scrollIntoView({ block: 'center' }), true)`);
        await check("pinned, open", c);
        await shoot(app, `${tag}-pin-composer`);

        if (!phone) {
          // Expanded on a desktop and a tablet: the answers in the foot at rest, a double click (a double tap under a
          // finger) on Request changes opens What changes? and sends nothing; then its field over its buttons.
          await app.run(clickText(c, ".akp-req-acts > button", "Cancel"));
          await app.until(`!${c}.querySelector('.akp-req')`, 5_000);
          const expandBtn = `[...${c}.querySelectorAll('.akpin section.dlv :is(.dlv-expand, .dlv-btn, .dlv-icon-btn)')].find((x) => x.classList.contains('dlv-expand') || /^expand$/i.test(x.textContent.trim() || x.getAttribute('aria-label') || ''))`;
          await app.until(`!!${expandBtn}`, 30_000);
          await app.run(`(${expandBtn}.click(), true)`);
          const foot = `document.querySelector('.dlv-host-foot')`;
          await app.until(`!!${foot}?.querySelector('.akp-answers [data-req]')`, 20_000);
          await sleep(600);
          await doublePress(app, await middleOf(app, `${foot}.querySelector('.akp-answers [data-req]')`), finger);
          await app.until(`!!${foot}.querySelector('.akp-req textarea')`, 5_000);
          await sleep(900);
          const { rows } = await import("./deliverables-seed.mjs");
          assert.equal(rows(app.hub, "ask").find((a) => a.id === s.ask)?.parts?.[0]?.answer ?? null, null, `${tag}: a double press on Expanded's Request changes sends no empty no`);
          await app.run(typeInto(`${foot}.querySelector('.akp-req textarea')`, "Make the headline larger and swap the sun for the darker sky."));
          const stacked = await app.run(`(() => { const f = ${foot}.querySelector('.akp-req-f').getBoundingClientRect(); const a = ${foot}.querySelector('.akp-req-acts').getBoundingClientRect(); return a.top >= f.bottom - 0.5; })()`);
          assert.equal(stacked, true, `${tag}: the field over its buttons in Expanded's foot`);
          await check("Expanded foot, open", foot);
          await shoot(app, `${tag}-expanded-composer`);
          await app.run(clickText(`${foot}`, ".akp-req-acts > button", "Cancel"));
          await outOf(app, ".akp-file .dlv-bar");
          await sleep(400);
        }

        if (phone) {
          // Expanded (the phone's own layout): the foot's What changes?.
          const expand = await app.run(`(() => { const b = ${c}.querySelector('.akpin .dlv-expand'); if (!b) return false; b.click(); return true; })()`);
          if (expand) {
            const foot = `document.querySelector('.dlv-host-foot')`;
            await app.until(`!!${foot}?.querySelector('.akp-answers')`, 20_000);
            if (!(await app.run(`!!${foot}.querySelector('.akp-req')`))) await app.run(`(${foot}.querySelector('.akp-answers [data-req]').click(), true)`);
            await app.until(`!!${foot}.querySelector('.akp-req textarea')`, 5_000);
            await check("Expanded foot, open", foot);
            await shoot(app, `${tag}-expanded-composer`);
            await outOf(app, ".akp-file .dlv-bar");
          } else console.log(`${tag}: no Expand on the phone's pin; Expanded shot skipped`);
          // A page ask's bar: What changes? unfolded.
          const pg = await seedPageAsk(app.hub, tag);
          await app.run(`__pill.go({ project: ${J(pg.project)}, screen: { kind: "needs", ask: ${J(pg.ask)} } })`);
          const pc = card(pg.title);
          await app.until(`JSON.stringify(${barButtons(pc)}).includes('Request changes')`, 20_000);
          // The bar may be drawn again once as the page's read lands (a fresh bar starts at rest): tapped again then.
          const open = `${pc}.querySelector('.akb .akf-w textarea')?.placeholder === 'What changes?' && ${pc}.querySelector('.akb .akf-w textarea').getClientRects().length > 0`;
          let opened = false;
          for (let i = 0; i < 3 && !opened; i++) {
            await sleep(400);
            // Only a bar at rest is tapped: an open prompt's Request changes is its send.
            if (!(await app.run(`!!${pc}.querySelector('.akb.is-req')`))) await app.run(clickText(pc, ".akb .acts > button", "Request changes"));
            opened = await app.until(open, 3_000).then(() => true, () => false);
          }
          assert.ok(opened, `${tag}: What changes? opened on the page ask's bar`);
          await check("page ask, open", pc);
          await shoot(app, `${tag}-page-prompt`);
        }
      }
    } finally {
      await app.close();
    }
  });
}
