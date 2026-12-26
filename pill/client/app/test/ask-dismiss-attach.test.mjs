// The note an ask is dismissed with (asks/DismissAsk.tsx, asks/dismissNote.ts), written as a comment beside an answer is:
// - files pasted anywhere in the window (a WebKit HDR screenshot too) or dropped on it, and a reference dropped on it or
//   picked in the Attach window, are chips under the note; one still going up holds "Dismiss ask" ("Uploading…") and
//   ⌘/Ctrl+Enter; a chip taken off gives the focus to the next, or the note;
// - the Attach window stands over the question: its Escape and a click beside it close it alone, the focus back on Attach;
// - spoken, the bar takes the note's row; Escape, or a click beside the window, drops the recording and nothing else, the
//   next Escape keeps the ask; words the mic put in go signed as dictated;
// - `ask.withdraw` carries the note, `note_files` and `note_refs` alone; the hub keeps them, wakes the thread that asked,
//   and the ask reads back with them, the same before the hub's answer as after it; attachments alone are a note;
// - refused, all of it is there when Dismiss is pressed again, Keep ask pressed meanwhile or not, and none of it goes
//   with an answer; one never sent is gone once the ask is kept (Keep ask, Escape), and what was going up has stopped;
// - a reference's chip opens nothing here: the screen behind never changes under the question;
// - refused for a file the hub no longer keeps, or a reference that is gone, the toast says which, never the connection;
// - the hint says what the note does once there is one; a recording never makes the window jump; held back, the button's
//   words are read at 4.5:1; and with a phone's keys up both buttons stay over them, whatever the note holds;
// - a phone's keys up with no line to the hub, why it was not dismissed is read over the buttons; on its side, they share
//   a row and the note is read whole;
// - Speak with no model set to write speech down closes the window and opens Settings on it, the note kept for the next
//   Dismiss of the ask;
// - on a hub that does not say `feat:ask_dismiss_attachments`, no way to attach is offered, and the mic is;
// - at 1440, 834 and 390 (a finger at the two smaller), in Dark and Light: nothing past an edge, every target a finger's.
//
//   CHROME=… node --test test/ask-dismiss-attach.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";
import { J, SIG, cmd, escape, finger, rows, settle, sleep, stage, typeInto } from "./dictation-inputs-lib.mjs";

const step = (what) => console.log(`step: ${what}`);
const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(120);
  }
};

/** The app on a demo hub that offers `features` (`PILL_HUB_FEATURES`), stopped with the test `t` if it is timed out. */
async function appOn(t, features, opts = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  try {
    const app = await openApp({ width: 1440, height: 900, hover: true, ...opts, signal: t.signal });
    await app.listen();
    return app;
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}
const ON = "none,ask_dismiss_attachments";

const D = `document.querySelector('.akd')`;
const FIELD = `${D}.querySelector('.akd-n')`;
const GO = `${D}.querySelector('.akd-go')`;
const CLIP = `${D}.querySelector('.akna-clip')`;
const OPEN = `(() => { const d = ${D}; return !!d && !!d.querySelector('.akd-keep') && d.getBoundingClientRect().height > 0; })()`;
const PICKER = `document.querySelector('.rfw .rfp, .rfw .rfs')`;
const CHIPS = `[...(${D}?.querySelectorAll('.akna .akfu-f') ?? [])].map((c) => c.querySelector('.akfu-nm').textContent)`;
const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);
const pageErrors = (app) => app.said.filter((s) => s.level === "error" && !/favicon|ERR_|net::/i.test(s.text));

/** The commands sent (`__sent`); uploads held (`__hold`, `__go`); a dismissal's answer held or refused (`__withdraw`). */
const SPY = `(() => { const p = __pill.the(); if (p.__dspy) return true; p.__dspy = true; window.__sent = []; window.__gate = null; window.__withdraw = null;
  const o = p.send.bind(p);
  p.send = (n, a, x) => {
    window.__sent.push([n, JSON.parse(JSON.stringify(a ?? {}))]);
    if (n === 'ask.withdraw' && window.__withdraw === 'refuse') return { id: 'none', answer: new Promise((r) => setTimeout(() => r({ ok: false, reason: 'connection lost' }), 300)) };
    // The hub's own refusal of a file it does not keep.
    if (n === 'ask.withdraw' && window.__withdraw === 'swap') a = { ...a, note_files: ['att_01ARZ3NDEKTSV4RRFFQ69G5FAV'] };
    const r = o(n, a, x);
    if (n === 'attachment.upload' && window.__gate) { const g = window.__gate; return { ...r, answer: g.then(() => r.answer) }; }
    if (n === 'ask.withdraw' && window.__withdraw === 'hold') return { ...r, answer: new Promise((go) => { window.__answer = () => go(r.answer); }) };
    return r;
  };
  window.__hold = () => { let go; window.__gate = new Promise((r) => (go = r)); window.__go = () => { window.__gate = null; go(); }; return true; };
  return true; })()`;
const withdrawn = (app) => app.run(`window.__sent.filter(([n]) => n === 'ask.withdraw').map(([, a]) => a)`);

const PNG = "base64:iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const made = (list) => `(() => { const d = new DataTransfer(); for (const [name, type, text] of ${J(list)}) d.items.add(new File([text.startsWith('base64:') ? Uint8Array.from(atob(text.slice(7)), (c) => c.charCodeAt(0)) : text], name, { type })); return d; })()`;
/** Files pasted on `at`, as they are with the focus there: whether anything outside the window heard the paste. */
const pasteOn = (at, list) => `(() => { const t = ${at}; let out = false; const hear = () => (out = true); document.addEventListener('paste', hear); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: ${made(list)}, bubbles: true, cancelable: true })); document.removeEventListener('paste', hear); return out; })()`;
const drag = (zone, data, types) => `(() => { const t = ${zone}; const d = ${data}; for (const type of ${J(types)}) t.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: d })); return true; })()`;
const refData = (ref) => `(() => { const d = new DataTransfer(); d.setData('application/x-pill-ref', ${J(J(ref))}); d.setData('text/plain', ${J(ref.title)}); return d; })()`;

/** The page's view of its line to the hub, as the engine says it: `offline` with no line, else what it is. */
const lineSays = (line) => `(() => { const p = __pill.the(); for (const fn of p.statusListeners) fn(${line ? `{ ...p.status, line: ${J(line)} }` : "p.status"}); return true; })()`;
/** The keys up as iOS has them: the visual viewport shortened by `kb`, said with its resize. */
const keysUp = (kb) => `(() => { Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => innerHeight - ${kb} }); visualViewport.dispatchEvent(new Event('resize')); return true; })()`;

async function click(app, el) {
  const [x, y] = await app.run(`(() => { const e = ${el}; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
  await clickAt(app, x, y);
}
async function clickAt(app, x, y) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 });
}
async function ctrlEnter(app) {
  const k = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, modifiers: 2 };
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...k });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
}

/** A discussion of the project's and an ask raised in it. */
function raise(app, title, thread) {
  const project = app.world.projects[0];
  if (!thread) {
    cmd(app.hub, "thread.create", { project, title: `Launch planning: ${title}`, harness: "claude-code" });
    thread = rows(app.hub, "thread").find((t) => t.project === project && t.title === `Launch planning: ${title}`).id;
  }
  cmd(app.hub, "ask.raise", {
    thread,
    title,
    context: "The spring launch needs a venue and a name before Friday, when the events team closes bookings.",
    parts: [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }], recommended: "fri" }],
  });
  return { project, thread, ask: rows(app.hub, "ask").find((a) => a.title === title).id };
}
/** The ask on its own screen, and the question asked from its More. */
async function askToDismiss(app, s) {
  await app.run(`(location.hash = ${J(`#/p/${s.project}/needs/${s.ask}`)}, true)`);
  await app.until(`!!${view(s.ask)}?.querySelector('.akd-more')`, 20_000);
  await app.run(SPY);
  await app.run(`(__pillDismiss.openDismiss({ ask: ${J(s.ask)}, asker: 'Hive', blocking: false, settled: false, from: ${view(s.ask)}.querySelector('.akd-more') }), true)`);
  await app.until(OPEN, 10_000);
  await app.until(`document.activeElement?.classList.contains('akd-keep')`, 10_000);
}
const uploaded = (app, name) => app.until(`[...${D}.querySelectorAll('.akfu-f[data-state="done"] .akfu-nm')].some((n) => n.textContent === ${J(name)})`, 20_000);

test("a dismissal's note takes files, references and spoken words, and the thread that asked is woken with them", async (t) => {
  const app = await appOn(t, ON);
  try {
    const s = raise(app, "Pick the release day (note)");
    const project = rows(app.hub, "project").find((p) => p.id === s.project);
    await askToDismiss(app, s);
    assert.deepEqual(await app.run(`[...${D}.querySelectorAll('.akd-tl button')].map((b) => b.getAttribute('aria-label'))`), ["Attach files or references", "Speak"]);
    assert.deepEqual(await app.run(bareControls), [], "a bare control in the question");

    step("a picture pasted with the focus on Keep ask is a chip, and nothing under the window hears it");
    assert.equal(await app.run(pasteOn("document.activeElement", [["venue.png", "image/png", PNG]])), false);
    await uploaded(app, "venue.png");

    step("a file and a reference dropped: outlined while over it, chips after");
    await app.run(drag(FIELD, made([["notes.txt", "text/plain", "Terrace at six."]]), ["dragenter", "dragover"]));
    await app.until(`${D}.querySelector('.akd-r').dataset.drag === ''`, 5_000);
    assert.match(await app.run(`getComputedStyle(${D}.querySelector('.akd-r')).outlineStyle`), /dashed/);
    await app.run(drag(FIELD, made([["notes.txt", "text/plain", "Terrace at six."]]), ["drop"]));
    await uploaded(app, "notes.txt");
    await app.until(`${D}.querySelector('.akd-r').dataset.drag === undefined`, 5_000);
    await app.run(drag(`${D}.querySelector('.akd-q')`, refData({ kind: "project", id: s.project, title: project.name }), ["dragenter", "dragover", "drop"]));
    await app.until(`!!${D}.querySelector('.akna-ref')`, 5_000);
    assert.deepEqual(await app.run(CHIPS), ["venue.png", "notes.txt", project.name]);

    step("the reference's chip pressed: nothing opens, the question and its note as they were");
    const before = await app.run(`location.hash`);
    await click(app, `${D}.querySelector('.akna-ref .akfu-nm')`);
    await sleep(500);
    assert.deepEqual(await app.run(`({ hash: location.hash, open: ${OPEN}, chips: ${CHIPS}, view: !!${view(s.ask)}, button: !!${D}.querySelector('button.akna-o') })`), { hash: before, open: true, chips: ["venue.png", "notes.txt", project.name], view: true, button: false });

    step("the hint: attached with no words, what the note does");
    assert.equal(await app.run(`${D}.querySelector('.akd-h').textContent.trim()`), "Wakes Hive with this note.");

    step("the thread that asked is no reference of its own: said, never taken");
    await app.run(drag(FIELD, refData({ kind: "thread", id: s.thread, title: "Itself" }), ["dragenter", "dragover", "drop"]));
    await app.until(`${D}.querySelector('.akfu-note')?.textContent.trim() === "That's the thread that asked. Attach something else."`, 5_000);

    step("still going up: Uploading…, and neither the button nor Ctrl+Enter sends");
    await app.run(`window.__hold()`);
    await app.run(pasteOn(FIELD, [["late.txt", "text/plain", "Later."]]));
    await app.until(`${GO}.disabled && ${GO}.textContent.trim() === 'Uploading…'`, 10_000);
    await app.run(`(${FIELD}.focus(), true)`);
    await ctrlEnter(app);
    await sleep(200);
    assert.deepEqual(await withdrawn(app), []);
    assert.equal(await app.run(OPEN), true);
    await app.run(`window.__go()`);
    await uploaded(app, "late.txt");
    await app.until(`!${GO}.disabled && ${GO}.textContent.trim() === 'Dismiss ask'`, 10_000);

    step("a chip taken off gives the focus to the one in its place");
    await app.run(`(() => { const b = ${D}.querySelector('[aria-label="Remove late.txt"]'); b.focus(); b.click(); return true; })()`);
    await app.until(`!${CHIPS}.includes('late.txt') && document.activeElement?.getAttribute('aria-label') === ${J(`Remove ${project.name}`)}`, 5_000);

    step("recording: the bar has the row, nothing is sent; Escape drops it alone, the words as they were");
    await app.run(typeInto(FIELD, "Not now."));
    await stage(app, `${D}.querySelector('.akd-r')`, "recording");
    await app.until(`!!${D}.querySelector('.akd-r > .vcb')`, 5_000);
    assert.deepEqual(await app.run(`({ field: ${FIELD}.getClientRects().length, tools: ${D}.querySelector('.akd-tl').getClientRects().length, held: ${GO}.disabled })`), { field: 0, tools: 0, held: true });
    await escape(app);
    await app.until(`!${D}.querySelector('.vcb') && document.activeElement === ${FIELD}`, 5_000);
    await sleep(300);
    assert.deepEqual(await app.run(`({ open: ${OPEN}, words: ${FIELD}.value, held: ${GO}.disabled })`), { open: true, words: "Not now.", held: false });

    step("a click beside the window while recording drops the recording, not the window");
    await stage(app, `${D}.querySelector('.akd-r')`, "recording");
    await app.until(`!!${D}.querySelector('.akd-r > .vcb')`, 5_000);
    await clickAt(app, 12, 450);
    await app.until(`!${D}.querySelector('.vcb')`, 5_000);
    await sleep(300);
    assert.equal(await app.run(OPEN), true);

    step("spoken words land at the caret; Ctrl+Enter sends the note signed, with its files and reference alone");
    const mic = await stage(app, `${D}.querySelector('.akd-r')`, "recording");
    await settle(app, `__pill.dictation.stage(null, { who: ${J(mic)}, text: "Ask again on Monday." })`);
    await app.until(`${FIELD}.value === 'Not now. Ask again on Monday.' && document.activeElement === ${FIELD}`, 5_000);
    await ctrlEnter(app);
    await app.until(`!${OPEN}`, 10_000);
    const row = await waitFor("the ask withdrawn", () => ((r) => (r?.state === "withdrawn" ? r : null))(askRow(app.hub, s.ask)));
    const note = `Not now. Ask again on Monday.\n\n${SIG}`;
    const [args, ...more] = await withdrawn(app);
    assert.deepEqual(more, []);
    assert.deepEqual(Object.keys(args).sort(), ["ask", "note", "note_files", "note_refs"]);
    assert.equal(args.note, note);
    assert.deepEqual(args.note_refs, [{ kind: "project", id: s.project }]);
    assert.equal(row.withdrawn.note, note);
    assert.deepEqual(row.withdrawn.note_files, args.note_files);
    assert.deepEqual(row.withdrawn.note_stored.map((f) => f.name), ["venue.png", "notes.txt"]);
    assert.deepEqual(row.withdrawn.note_refs.map((r) => [r.kind, r.title]), [["project", project.name]]);
    assert.ok(row.parts.every((p) => !p.answer), "no part answered");

    step("read later: the words without the signature, Dictated, each file to download, the reference to open");
    await app.run(`(location.hash = ${J(`#/p/${s.project}/needs/${s.ask}`)}, true)`);
    const WD = `${view(s.ask)}?.querySelector('.akv-wd')`;
    await app.until(`!!${WD}?.querySelector('.akna-sent')`, 20_000);
    const read = await app.run(`(() => { const w = ${WD}; return { label: w.querySelector('.akd-nl').textContent.trim(), words: w.querySelector('.akm').textContent.trim(), signed: w.textContent.includes('Sent with dictation'), dictated: !!w.querySelector('.me-dict'), files: [...w.querySelectorAll('.akfu-sent:not(.akna-sent) .akfu-nm')].map((n) => n.textContent), refs: [...w.querySelectorAll('.akna-sent .akfu-nm')].map((n) => n.textContent) }; })()`);
    assert.deepEqual(read, { label: "Your note", words: "Not now. Ask again on Monday.", signed: false, dictated: true, files: ["venue.png", "notes.txt"], refs: [project.name] });
    await click(app, `${WD}.querySelector('.akna-sent button')`);
    await app.until(`!location.hash.includes(${J(s.ask)})`, 10_000);
    assert.deepEqual(pageErrors(app), []);
  } finally {
    await app.close();
  }
});

test("the Attach window over the question: its Escape and a click beside it are its own, and what is picked is a chip", async (t) => {
  const app = await appOn(t, ON);
  try {
    const s = raise(app, "Pick the release day (picker)");
    await askToDismiss(app, s);
    await app.run(typeInto(FIELD, "Look here."));
    const openPicker = async () => {
      await click(app, CLIP);
      await app.until(`!!${PICKER} && ${PICKER}.contains(document.activeElement)`, 10_000);
    };
    const back = async (how) => {
      await app.until(`!${PICKER} && document.activeElement === ${CLIP}`, 10_000).catch(async (e) => {
        throw new Error(`${how}: ${e.message}: ${J(await app.run(`({ open: ${OPEN}, picker: !!${PICKER}, active: document.activeElement?.outerHTML.slice(0, 160) })`))}`);
      });
      await sleep(300);
      assert.deepEqual(await app.run(`({ open: ${OPEN}, words: ${FIELD}.value })`), { open: true, words: "Look here." }, how);
    };
    step("Escape");
    await openPicker();
    await escape(app);
    await back("Escape");
    step("a click beside it");
    await openPicker();
    await clickAt(app, 12, 450);
    await back("a click beside it");
    step("a reference picked");
    await openPicker();
    const name = rows(app.hub, "project").find((p) => p.id === s.project).name;
    await app.send("Input.insertText", { text: name });
    const option = `[...${PICKER}.querySelectorAll('[role=option]')].find((o) => o.querySelector('.rn')?.textContent === ${J(name)})`;
    await app.until(`!!${option}`, 10_000);
    await click(app, option);
    await back("a pick");
    assert.deepEqual(await app.run(CHIPS), [name]);
    step("the next Escape keeps the ask, the focus back on More");
    await escape(app);
    await app.until(`!${OPEN} && document.activeElement?.classList.contains('akd-more')`, 10_000);
    assert.deepEqual(await withdrawn(app), []);
    assert.deepEqual(pageErrors(app), []);
  } finally {
    await app.close();
  }
});

test("attachments alone: the card repaints with them before the hub answers, the same after, and its thread is woken", async (t) => {
  const app = await appOn(t, ON);
  try {
    const s = raise(app, "Pick the release day (card)");
    // A card a screen keeps by id (a discussion of the ask) stays and repaints.
    cmd(app.hub, "thread.create", { project: s.project, title: "Discussing the day", harness: "claude-code", ask: s.ask });
    const about = rows(app.hub, "thread").find((t) => t.title === "Discussing the day").id;
    await app.run(`(__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(about)} } }), true)`);
    const card = `document.querySelector('.th .th-ask article.ask')`;
    await app.until(`!!${card}?.querySelector('.ask-dms')`, 30_000);
    await app.run(SPY);
    await click(app, `${card}.querySelector('.ask-dms')`);
    await app.until(OPEN, 10_000);
    await app.run(pasteOn(FIELD, [["venue.png", "image/png", PNG]]));
    await uploaded(app, "venue.png");
    const outcome = rows(app.hub, "outcome").find((o) => o.project === s.project && o.state === "open");
    if (outcome) await app.run(drag(FIELD, refData({ kind: "outcome", id: outcome.id, title: outcome.title }), ["dragenter", "dragover", "drop"]));
    const names = ["venue.png", ...(outcome ? [outcome.title] : [])];
    await app.until(`JSON.stringify(${CHIPS}) === ${J(J(names))}`, 5_000);
    await app.run(`(window.__withdraw = 'hold', true)`);
    await click(app, GO);
    const block = `document.getElementById(${J(`ask-${s.ask}-wd`)})`;
    const said = `(() => { const w = ${block}; return w && { label: w.querySelector('.akd-nl')?.textContent.trim(), note: !!w.querySelector('.akd-nt'), dictated: !!w.querySelector('.me-dict'), names: [...w.querySelectorAll('.akfu-nm')].map((n) => n.textContent) }; })()`;
    await app.until(`!!${block}?.querySelector('.akfu-nm')`, 10_000);
    const want = { label: "Your note", note: false, dictated: false, names };
    assert.deepEqual(await app.run(said), want, "drawn ahead of the hub");
    await waitFor("the ask withdrawn", () => askRow(app.hub, s.ask)?.state === "withdrawn");
    await app.run(`(window.__answer(), true)`);
    await sleep(1_500);
    assert.deepEqual(await app.run(said), want, "as the hub keeps it");
    const [args] = await withdrawn(app);
    assert.equal(args.note, "");
    assert.equal(args.note_files.length, 1);
    const events = await waitFor("its thread woken", () => {
      const row = rows(app.hub, "thread").find((t) => t.id === s.thread);
      return row.state !== "asleep" || (row.queued ?? []).length ? row : null;
    });
    const told = (events.queued ?? []).find((m) => (m.text ?? "").includes("The member dismissed your ask"));
    if (told) assert.ok(told.text.includes(`(${s.ask}) with:\n  Attached: 1 file: venue.png (image/png`), told.text);
    assert.deepEqual(pageErrors(app), []);
  } finally {
    await app.close();
  }
});

test("refused, the note is there again whole and never goes with an answer; kept unsent, it is gone and its uploads stop", async (t) => {
  const app = await appOn(t, ON);
  try {
    const s = raise(app, "Pick the release day (refused)");
    await askToDismiss(app, s);

    step("Keep ask with a file going up: it stops, and the note starts empty again");
    await app.run(typeInto(FIELD, "Never mind."));
    await app.run(pasteOn(FIELD, [["kept.txt", "text/plain", "x"]]));
    await uploaded(app, "kept.txt");
    await app.run(`window.__hold()`);
    await app.run(pasteOn(FIELD, [["going.txt", "text/plain", "y"]]));
    await app.until(`${GO}.disabled`, 5_000);
    await click(app, `${D}.querySelector('.akd-keep')`);
    await app.until(`!${OPEN}`, 10_000);
    await app.run(`window.__go()`);
    await sleep(500);
    await askToDismiss(app, s);
    assert.deepEqual(await app.run(`({ words: ${FIELD}.value, chips: ${CHIPS}, go: ${GO}.disabled })`), { words: "", chips: [], go: false });

    step("refused: words, files, references and the spoken mark are all there again");
    const project = rows(app.hub, "project").find((p) => p.id === s.project);
    const mic = await stage(app, `${D}.querySelector('.akd-r')`, "recording");
    await settle(app, `__pill.dictation.stage(null, { who: ${J(mic)}, text: "Not this week." })`);
    await app.until(`${FIELD}.value === 'Not this week.'`, 5_000);
    await app.run(pasteOn(FIELD, [["venue.png", "image/png", PNG]]));
    await uploaded(app, "venue.png");
    await app.run(drag(FIELD, refData({ kind: "project", id: s.project, title: project.name }), ["dragenter", "dragover", "drop"]));
    await app.until(`!!${D}.querySelector('.akna-ref')`, 5_000);
    await app.run(`(window.__withdraw = 'refuse', true)`);
    await click(app, GO);
    await app.until(`!${OPEN}`, 10_000);
    await app.until(`document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent.trim().startsWith('The ask was not dismissed')`, 10_000);
    await askToDismiss(app, s);
    const thumb = `${D}.querySelector('.akfu-f[data-state="done"] img')`;
    assert.deepEqual(await app.run(`({ words: ${FIELD}.value, chips: ${CHIPS} })`), { words: "Not this week.", chips: ["venue.png", project.name] });
    await app.until(`${thumb}?.complete && ${thumb}.naturalWidth > 0`, 5_000);
    const [first] = await withdrawn(app);
    await click(app, `${D}.querySelector('.akd-keep')`);
    await app.until(`!${OPEN}`, 10_000);

    step("a file the hub does not keep, then a reference that is gone: each said for what it is");
    const toast = `document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent.trim() ?? ''`;
    await askToDismiss(app, s);
    // Never sent, the refused note waits for the next Dismiss of this ask, Keep ask or not: nothing written is lost.
    assert.deepEqual(await app.run(`({ words: ${FIELD}.value, chips: ${CHIPS}, hint: ${D}.querySelector('.akd-h').textContent.trim() })`), { words: "Not this week.", chips: ["venue.png", project.name], hint: "Wakes Hive with this note." });
    // Emptied by hand, it is no note any more, and the hint says so.
    await app.run(typeInto(FIELD, ""));
    for (const left of [1, 0]) {
      await app.run(`(${D}.querySelector('.akna .akfu-x').click(), true)`);
      await app.until(`${CHIPS}.length === ${left}`, 5_000);
    }
    await app.until(`${D}.querySelector('.akd-h').textContent.trim() === 'Add a note to wake Hive, or leave blank to dismiss quietly.'`, 5_000);
    await app.run(pasteOn(FIELD, [["venue.png", "image/png", PNG]]));
    await uploaded(app, "venue.png");
    await app.run(`(window.__withdraw = 'swap', true)`);
    await click(app, GO);
    await app.until(`${toast}.startsWith('The ask was not dismissed. One of the files is no longer available')`, 10_000);
    await app.run(`(window.__withdraw = null, true)`);
    await askToDismiss(app, s);
    assert.deepEqual(await app.run(CHIPS), ["venue.png"], "kept, to take off");
    await app.run(`${D}.querySelector('.akfu-x').click()`);
    await app.run(drag(FIELD, refData({ kind: "outcome", id: "out_01ARZ3NDEKTSV4RRFFQ69G5FAV", title: "Long gone" }), ["dragenter", "dragover", "drop"]));
    await app.until(`JSON.stringify(${CHIPS}) === '["Long gone"]'`, 5_000);
    await click(app, GO);
    await app.until(`${toast}.startsWith("The ask was not dismissed. The thread that asked can't open one of the references")`, 10_000);
    assert.equal(askRow(app.hub, s.ask).state, "open");
    await askToDismiss(app, s);
    assert.deepEqual(await app.run(CHIPS), ["Long gone"]);
    await click(app, `${D}.querySelector('.akd-keep')`);
    await app.until(`!${OPEN}`, 10_000);

    step("answered instead: nothing of the dismissal's note goes with the answer");
    await app.run(`(${view(s.ask)}.querySelector('.akb-acts .btn.pri').click(), true)`);
    await waitFor("answered", () => askRow(app.hub, s.ask)?.state === "answered");
    const sent = await app.run(`window.__sent.filter(([n]) => n.startsWith('ask.answer')).map(([, a]) => JSON.stringify(a)).join()`);
    assert.ok(sent.length > 0 && !/note_files|note_refs|Not this week/.test(sent), sent);

    step("another ask's note starts empty");
    const again = raise(app, "Pick the release day (again)", s.thread);
    await app.run(`(window.__sent = [], window.__withdraw = null, true)`);
    await askToDismiss(app, again);
    assert.deepEqual(await app.run(`({ words: ${FIELD}.value, chips: ${CHIPS} })`), { words: "", chips: [] });
    assert.ok(first.note.endsWith(SIG), first.note);
    assert.deepEqual(pageErrors(app), []);
  } finally {
    await app.close();
  }
});

test("a WebKit HDR screenshot pasted on the note is read through the trap, into it alone", async (t) => {
  const app = await appOn(t, ON);
  try {
    const s = raise(app, "Pick the release day (ghost)");
    await askToDismiss(app, s);
    await app.run(`(${FIELD}.focus(), true)`);
    const src = await app.run(`(() => { const c = document.createElement('canvas'); c.width = c.height = 8; c.getContext('2d').fillRect(0, 0, 8, 8); return c.toDataURL('image/png'); })()`);
    const got = await app.run(`(() => {
      const e = new Event('paste', { bubbles: true, cancelable: true });
      Object.defineProperty(e, 'clipboardData', { value: { types: ['Files'], files: [], items: [], getData: () => '' } });
      let out = false; const hear = () => (out = true); document.addEventListener('paste', hear);
      ${FIELD}.dispatchEvent(e);
      document.removeEventListener('paste', hear);
      const trap = document.querySelector('[data-pill-paste-trap]');
      if (trap) { const d = new DataTransfer(); d.setData('text/html', '<img src="${src}">'); trap.dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertFromPaste', dataTransfer: d, bubbles: true, cancelable: true })); }
      return { trap: !!trap, heard: out };
    })()`);
    assert.deepEqual(got, { trap: true, heard: false });
    await app.until(`${D}.querySelectorAll('.akfu-f[data-state="done"]').length === 1`, 20_000);
    assert.equal(await app.run(OPEN), true);
  } finally {
    await app.close();
  }
});

test("a hub that does not say it keeps them offers no way to attach; the note is still typed and spoken", async (t) => {
  const app = await appOn(t, "none");
  try {
    const s = raise(app, "Pick the release day (older hub)");
    await askToDismiss(app, s);
    assert.deepEqual(await app.run(`[...${D}.querySelectorAll('.akd-tl button')].map((b) => b.getAttribute('aria-label'))`), ["Speak"]);
    await app.run(pasteOn(FIELD, [["venue.png", "image/png", PNG]]));
    await app.run(drag(FIELD, made([["notes.txt", "text/plain", "x"]]), ["dragenter", "dragover", "drop"]));
    await sleep(400);
    assert.deepEqual(await app.run(`({ chips: ${CHIPS}, open: ${OPEN}, outlined: ${D}.querySelector('.akd-r').dataset.drag ?? null })`), { chips: [], open: true, outlined: null });
    await app.run(typeInto(FIELD, "Not now."));
    await click(app, GO);
    await waitFor("the ask withdrawn", () => askRow(app.hub, s.ask)?.state === "withdrawn");
    assert.deepEqual(await withdrawn(app), [{ ask: s.ask, note: "Not now." }]);
  } finally {
    await app.close();
  }
});

for (const [name, width, height, touch] of [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]]) {
  test(`the note and what it carries fit at ${width}x${height}, in Dark and Light`, async (t) => {
    const app = await appOn(t, ON, { width, height, hover: !touch });
    try {
      if (touch) await finger(app);
      const s = raise(app, `Pick the release day (${name})`);
      const project = rows(app.hub, "project").find((p) => p.id === s.project);
      for (const mode of ["ink", "paper"]) {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/p/${s.project}/needs/${s.ask}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        await askToDismiss(app, s);
        await app.run(typeInto(FIELD, "The venue moved, so this no longer applies. Ask again once the terrace is booked."));
        const many = Array.from({ length: 9 }, (_, i) => [`a-rather-long-file-name-for-venue-${i}.txt`, "text/plain", "x"]);
        await app.run(pasteOn(FIELD, [["venue.png", "image/png", PNG], ...many]));
        await app.run(drag(FIELD, refData({ kind: "project", id: s.project, title: project.name }), ["dragenter", "dragover", "drop"]));
        await app.until(`${D}.querySelectorAll('.akfu-f:not([data-state="up"])').length === 11`, 30_000);
        await sleep(300);
        const fit = await app.run(`(() => {
          const d = ${D}, box = d.getBoundingClientRect(), r = (e) => e.getBoundingClientRect();
          const least = (sel) => Math.min(...[...d.querySelectorAll(sel)].flatMap((e) => [r(e).width, r(e).height]).map(Math.round));
          return {
            inside: box.left >= -1 && box.right <= innerWidth + 1 && box.top >= -1 && box.bottom <= innerHeight + 1,
            sideways: d.scrollWidth <= d.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth + 1,
            chips: [...d.querySelectorAll('.akfu-f')].every((c) => r(c).right <= r(d.querySelector('.akd-ch')).right + 1 && r(c).left >= box.left),
            reach: [...d.querySelectorAll('.akd-b button')].every((b) => r(b).bottom <= innerHeight + 1 && r(b).height >= (${touch} ? 44 : 32)),
            tools: least('.akd-tl button'), remove: least('.akfu-x'),
          };
        })()`);
        const size = touch ? 44 : 32;
        assert.deepEqual(fit, { inside: true, sideways: true, chips: true, reach: true, tools: size, remove: size }, `${mode}: ${J(fit)}`);
        // "Keep ask" is a pill of its own on the window, never its colour.
        assert.equal(await app.run(`getComputedStyle(${D}.querySelector('.akd-keep')).backgroundColor !== getComputedStyle(${D}).backgroundColor`), true, mode);
        await app.run(typeInto(FIELD, "The venue moved, so this no longer applies.\nAsk again once the terrace is booked.\nThe caterer is told.\nSo is the band."));
        await sleep(200);
        const tallest = `(() => { const w = ${D}.querySelector('.akd-r').getBoundingClientRect(), d = ${D}.getBoundingClientRect(); return [Math.round(w.height), Math.round(d.top), Math.round(d.height)]; })()`;
        const still = await app.run(tallest);
        await stage(app, `${D}.querySelector('.akd-r')`, "recording");
        await app.until(`!!${D}.querySelector('.akd-r > .vcb')`, 5_000);
        assert.deepEqual(await app.run(tallest), still, `${mode}: the window never moves as a recording starts`);
        const bar = await app.run(`(() => { const b = ${D}.querySelector('.vcb').getBoundingClientRect(), w = ${D}.querySelector('.akd-r').getBoundingClientRect(); return { inside: b.left >= w.left - 1 && b.right <= w.right + 1 && b.top >= w.top - 1 && b.bottom <= w.bottom + 1, tall: w.height >= 56 }; })()`);
        assert.deepEqual(bar, { inside: true, tall: true }, mode);
        await escape(app);
        await app.until(`!${D}.querySelector('.vcb')`, 5_000);
        // On its way up, a chip keeps its name and its progress inside it, with room under them.
        await app.run(`window.__hold()`);
        await app.run(pasteOn(FIELD, [["late.txt", "text/plain", "x"]]));
        await app.until(`!!${D}.querySelector('.akfu-f[data-state="up"] .akfu-p')`, 5_000);
        const room = await app.run(`(() => { const c = ${D}.querySelector('.akfu-f[data-state="up"]'); const b = c.getBoundingClientRect(); return { over: Math.round(c.querySelector('.akfu-nm').getBoundingClientRect().top - b.top), under: Math.round(b.bottom - c.querySelector('.akfu-p').getBoundingClientRect().bottom) }; })()`);
        assert.ok(room.over >= 6 && room.under >= 6, `${mode}: ${J(room)}`);
        // Held back, the button's words are still read (WCAG 4.5:1), on its own tint, with no line round it.
        // Looked at once it is at rest: its colours and its line fade as it is held.
        await app.until(`${GO}.disabled && ${GO}.getAnimations().length === 0`, 5_000);
        const ratio = await app.run(`(() => { const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true }); const px = (v) => { c.clearRect(0, 0, 1, 1); c.fillStyle = v; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data]; }; const lum = (v) => px(v).slice(0, 3).map((x) => x / 255).map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)).reduce((s, x, i) => s + x * [0.2126, 0.7152, 0.0722][i], 0); const s = getComputedStyle(${GO}); const [a, b] = [lum(s.color), lum(s.backgroundColor)].sort((x, y) => y - x); return { held: ${GO}.disabled, ring: s.boxShadow, opacity: s.opacity, solid: px(s.backgroundColor)[3], ratio: (a + 0.05) / (b + 0.05) }; })()`);
        assert.ok(ratio.held && ratio.ring === "none" && ratio.opacity === "1" && ratio.solid === 255 && ratio.ratio >= 4.5, `${mode}: ${J(ratio)}`);
        await app.run(`window.__go()`);
        await escape(app);
        await app.until(`!${OPEN}`, 10_000);
      }
    } finally {
      await app.close();
    }
  });
}

test("a phone's keys up, a note of several lines and its chips: Keep ask and Dismiss ask stay over the keys", async (t) => {
  const app = await appOn(t, ON, { width: 390, height: 844, hover: false });
  try {
    await finger(app);
    const s = raise(app, "Pick the release day (keys)");
    const project = rows(app.hub, "project").find((p) => p.id === s.project);
    await askToDismiss(app, s);
    await app.run(typeInto(FIELD, "The venue moved, so this no longer applies. Ask again once the terrace is booked."));
    await app.run(pasteOn(FIELD, [["venue.png", "image/png", PNG], ["bookings.csv", "text/csv", "day,venue"]]));
    await app.run(drag(FIELD, refData({ kind: "project", id: s.project, title: project.name }), ["dragenter", "dragover", "drop"]));
    await app.until(`${D}.querySelectorAll('.akfu-f:not([data-state="up"])').length === 3`, 20_000);
    await app.run(`(${FIELD}.focus(), true)`);
    await app.run(keysUp(336));
    await app.until(`document.documentElement.style.getPropertyValue('--kb') === '336px' && Math.abs(${D}.getBoundingClientRect().bottom - 508) <= 1`, 10_000);
    await sleep(500);
    const reach = `(() => { const d = ${D}, b = d.getBoundingClientRect(), r = (e) => e.getBoundingClientRect(); const seen = (e) => { const q = r(e); const at = document.elementFromPoint(q.left + q.width / 2, q.top + q.height / 2); return e.contains(at) && q.bottom <= 508 && q.top >= b.top; }; return { top: b.top >= 55, buttons: [...d.querySelectorAll('.akd-b .btn')].map(seen), foot: Math.round(b.bottom - r(d.querySelector('.akd-keep')).bottom) }; })()`;
    for (const to of [0, 9999]) {
      await app.run(`(${D}.scrollTop = ${to}, true)`);
      await sleep(100);
      assert.deepEqual(await app.run(reach), { top: true, buttons: [true, true], foot: 16 }, `scrolled to ${to}`);
    }
    // Nothing is out of reach under them: scrolled to its end, the hint ends above the buttons.
    assert.equal(await app.run(`${D}.querySelector('.akd-h').getBoundingClientRect().bottom <= ${D}.querySelector('.akd-b').getBoundingClientRect().top + 9`), true);
    // The caret's line is never under them as it is written.
    await app.run(`(${D}.scrollTop = 0, ${FIELD}.setSelectionRange(9999, 9999), true)`);
    await app.send("Input.insertText", { text: " Thanks." });
    await sleep(200);
    assert.equal(await app.run(`${D}.querySelector('.akd-r').getBoundingClientRect().bottom <= ${D}.querySelector('.akd-b').getBoundingClientRect().top`), true);

    step("no line to the hub: why it was not dismissed is read over the buttons, never under them");
    await app.run(lineSays("offline"));
    await app.run(`(${D}.scrollTop = 0, true)`);
    // Pressed in the page, as iOS does: a button there never takes the focus from the field, so the keys stay up.
    await app.run(`(${GO}.click(), true)`);
    const said = `(() => { const d = ${D}, e = d.querySelector('.akd-er[role=alert]'); if (!e) return null; const q = e.getBoundingClientRect(); return { words: e.textContent.trim(), over: q.bottom <= d.querySelector('.akd-b').getBoundingClientRect().top, seen: q.top >= d.getBoundingClientRect().top && e.contains(document.elementFromPoint(q.left + 8, q.bottom - 4)) }; })()`;
    await app.until(`${said}?.over === true`, 5_000).catch(async (e) => {
      throw new Error(`${e.message}: ${J(await app.run(said))}`);
    });
    assert.deepEqual(await app.run(said), { words: "The ask was not dismissed. Check the connection and try again.", over: true, seen: true });
    assert.deepEqual(await withdrawn(app), [], "nothing sent");
    await app.run(lineSays(null));
  } finally {
    await app.close();
  }
});

test("a phone on its side with its keys up: the two buttons share a row, and the note is read over them", async (t) => {
  const [width, height] = [844, 390];
  const app = await appOn(t, ON, { width, height, hover: false });
  try {
    await finger(app);
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, screenWidth: width, screenHeight: height, deviceScaleFactor: 0, mobile: true });
    const s = raise(app, "Pick the release day (on its side)");
    await askToDismiss(app, s);
    await app.until(`${D}.classList.contains('akd-ph')`, 5_000);
    await app.run(typeInto(FIELD, "Ask again once the terrace is booked."));
    await app.run(`(${FIELD}.focus(), true)`);
    await app.run(keysUp(200));
    await app.until(`document.documentElement.style.getPropertyValue('--kb') === '200px' && Math.abs(${D}.getBoundingClientRect().bottom - 190) <= 1`, 10_000);
    // Nothing scrolls it here: the app brings the field over the buttons itself (`ensureFieldVisible`), and leaves it there.
    await sleep(800);
    const at = await app.run(`(() => { const d = ${D}, r = (e) => e.getBoundingClientRect(), b = r(d), f = r(d.querySelector('.akd-r')), foot = r(d.querySelector('.akd-b')), [keep, go] = ['.akd-keep', '.akd-go'].map((q) => r(d.querySelector(q))); return { row: Math.abs(keep.top - go.top) <= 1, even: Math.abs(keep.width - go.width) <= 1, tall: Math.round(Math.min(keep.height, go.height)), over: keep.bottom <= 190, note: f.top >= b.top && f.bottom <= foot.top, field: Math.round(f.height), room: Math.round(foot.top - b.top) }; })()`);
    assert.ok(at.row && at.even && at.tall === 44 && at.over && at.note, J(at));
  } finally {
    await app.close();
  }
});

for (const [name, width, height, touch] of [["desktop", 1440, 900, false], ["phone", 390, 844, true]]) {
  test(`Speak with no transcription model set, on a ${name}: the window closes, Settings opens on it, and the note waits`, async (t) => {
    const app = await appOn(t, ON, { width, height, hover: !touch });
    try {
      if (touch) await finger(app);
      const s = raise(app, "Pick the release day (no model)");
      await askToDismiss(app, s);
      const mode = await app.run(`__pill.the().row('dictation', 'dictation')?.transcription?.mode ?? 'off'`);
      assert.equal(mode, "off", "the premise: nothing is set to write speech down");
      await app.run(typeInto(FIELD, "Not this week."));
      await app.run(pasteOn(FIELD, [["venue.png", "image/png", PNG]]));
      await uploaded(app, "venue.png");
      await click(app, `${D}.querySelector('.akd-tl button[aria-label="Speak"]')`);
      await app.until(`location.hash === '#/settings/voice/transcription'`, 10_000).catch(async (e) => {
        throw new Error(`${e.message}: at ${await app.run("location.hash")}`);
      });
      await app.until(`!document.querySelector('.akd') && !document.querySelector('.akd-veil')`, 10_000);
      await sleep(500);
      // Nothing stands over the page: what is at its middle is the page's, and the focus is in it, not on a control gone.
      const at = await app.run(`(() => { const m = document.elementFromPoint(innerWidth / 2, innerHeight / 2); const f = document.activeElement; return { over: !m || !!m.closest('.akd, .akd-veil, dialog, [role=dialog]'), inert: !!m?.closest('[inert]'), focus: !!f?.isConnected && !f.closest('.akd') }; })()`);
      assert.deepEqual(at, { over: false, inert: false, focus: true });
      assert.deepEqual(await withdrawn(app), [], "nothing dismissed");
      assert.equal(askRow(app.hub, s.ask).state, "open");
      await askToDismiss(app, s);
      assert.deepEqual(await app.run(`({ words: ${FIELD}.value, chips: ${CHIPS} })`), { words: "Not this week.", chips: ["venue.png"] }, "the note is there again");
      assert.deepEqual(pageErrors(app), []);
    } finally {
      await app.close();
    }
  });
}
