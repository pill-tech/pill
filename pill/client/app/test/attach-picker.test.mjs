// Attach, the composer's one + (thread/Composer.tsx, a `FileInput`), and the files a message carries:
// - Attach is the system file chooser itself: one press opens it for many files, in the member's click, with no Attach
//   window (attach/RefPicker.tsx is the ask notes' alone, ask-comment-attachments-browser.test.mjs);
// - files chosen there, dropped on the words or dropped anywhere on the composer go up to the hub, each a chip in the
//   words, and the file input is left empty for the next pick; a file over 25 MB goes up as any other;
// - a sent message's file opens from the hub (`attachment.file`): a PDF in Review, words in the sheet, anything else
//   named in the sheet with Download.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const spy = `(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`;
const uploads = `window.__sent.filter(([n]) => n === 'attachment.upload').map(([, a]) => a.name)`;
/** The name on each file chip whose upload is done, without the "by path" one may end with (multimodal-live.test.mjs). */
const atts = (scope) => `[...document.querySelectorAll('${scope} #msg .ich[data-token-type=att]')].filter((c) => !c.hasAttribute('data-pending')).map((c) => c.querySelector('.icht')?.textContent.trim() ?? '')`;
/** A file as a page makes one, in a DataTransfer, for a drop or a paste. */
const files = (list) => `(() => { const d = new DataTransfer(); for (const [name, type, text] of ${J(list)}) d.items.add(new File([text], name, { type })); return d; })()`;
const drop = (target, list) =>
  `(() => { const t = ${target}; const d = ${files(list)}; t.dispatchEvent(new DragEvent('dragover', { dataTransfer: d, bubbles: true, cancelable: true })); t.dispatchEvent(new DragEvent('drop', { dataTransfer: d, bubbles: true, cancelable: true })); return true; })()`;

/** A click as a pointer makes it, at a point on the screen: whatever is drawn there takes it. */
async function clickAt(app, x, y) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 });
}

/** The composer's one Attach button, at every width, and its file input. */
const ATTACH = "form.comp .comp-t .tools > .atf";
const opener = (scope) => `${scope} ${ATTACH} button[aria-label="Attach"]`.trim();
const input = (scope) => `${scope} ${ATTACH} input[type=file]`.trim();
/** Attach's window, as the ask notes have it: never drawn by the composer. */
const NO_WINDOW = `!document.querySelector('.rfw .pal.rfp, .rfw .srp.rfs')`;
/** Files given to the composer's file input as the system chooser gives them. */
const choose = (scope, list) => `(() => { const i = document.querySelector(${J(input(scope))}); const d = ${files(list)}; i.files = d.files; i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
/** The file open beside the thread (the Deliverable Surface, not a thread card's crop), its words (shadow roots too), and its Close. */
const SURFACE = "section.dlv:not([data-placement=inline])";
const surfaceWords = `(() => { const words = (n) => (n.nodeType === 3 ? n.data : (n.shadowRoot ? words(n.shadowRoot) : "") + [...n.childNodes].map(words).join("")); const s = document.querySelector(${J(SURFACE)}); return s ? words(s) : ""; })()`;
const surfaceClose = `document.querySelector(${J(SURFACE + ' .dlv-bar button[aria-label="Close"]')})`;

/**
 * Attach pressed as a pointer presses it: the browser opens its file picker (Chrome's `Page.fileChooserOpened`, the
 * real picker stood in for) for many files, from the composer's own file input, in the member's click; no window.
 */
async function opensChooser(app, scope, phone) {
  await app.send("Page.setInterceptFileChooserDialog", { enabled: true });
  await app.run(`(() => { if (!window.__picks) { window.__picks = []; document.addEventListener('click', (e) => { if (e.target instanceof HTMLInputElement && e.target.type === 'file') window.__picks.push({ active: navigator.userActivation.isActive, multiple: e.target.multiple, where: e.target.closest(${J(ATTACH)}) ? 'composer' : 'elsewhere' }); }, true); } return true; })()`);
  const at = await app.run(`(() => { const b = document.querySelector(${J(opener(scope))}); const r = b?.getBoundingClientRect(); if (!r) return null; const x = r.left + r.width / 2, y = r.top + r.height / 2; return { x, y, w: r.width, h: r.height, title: b.title, top: b.contains(document.elementFromPoint(x, y)) }; })()`);
  assert.ok(at?.top && at.title === "Upload files", `Attach drawn, on top: ${J(at)}`);
  assert.ok(at.w >= (phone ? 44 : 32) && at.h >= (phone ? 44 : 32), `Attach${phone ? ", a finger's size" : ""}: ${J(at)}`);
  const before = app.choosers.length;
  await clickAt(app, at.x, at.y);
  for (let i = 0; i < 50 && app.choosers.length === before; i++) await sleep(100);
  assert.equal(app.choosers.length, before + 1, "the browser opened its file picker");
  assert.equal(app.choosers.at(-1).mode, "selectMultiple", J(app.choosers.at(-1)));
  assert.deepEqual(await app.run(`window.__picks.at(-1)`), { active: true, multiple: true, where: "composer" }, "the composer's file input, opened in the member's click");
  await sleep(400);
  assert.equal(await app.run(NO_WINDOW), true, "no Attach window");
}

/** A new thread of its own, idle (a message to it is delivered at once and drawn in the transcript), open with its composer. */
async function threadOpen(app) {
  const project = app.world.projects[0];
  const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "Files" }).answer`);
  assert.equal(made.ok, true, J(made));
  const t = { id: made.output.row.id, project };
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(t.id)} } })`);
  await app.until(`!!document.querySelector('.th #msg')`);
  return t;
}

test("desktop: Attach opens the file chooser, files go up from it and the composer, and a sent file opens from the hub", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const t = await threadOpen(app);
    await app.run(spy);

    step("Attach opens the system file chooser in the press, for many files, and no window");
    await opensChooser(app, ".th", false);

    step("a file over 25 MB is taken as any other: it goes up in pieces, or straight to the hub, its chip loading");
    await app.run(`(() => { const i = document.querySelector(${J(input(".th"))}); const d = new DataTransfer(); d.items.add(new File([new Uint8Array(26 * 1024 * 1024)], 'huge.mov', { type: 'video/quicktime' })); i.files = d.files; i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    const first = await app.until(`(() => { const s = window.__sent.find(([n, a]) => n === 'attachment.upload' && a.upload_id); if (!s) return false; const d = s[1].data; return { upload_id: s[1].upload_id, offset: s[1].offset, done: s[1].done, name: s[1].name ?? null, bytes: typeof d === 'string' ? (d ? atob(d).length : 0) : (d?.byteLength ?? -1) }; })()`, 15_000);
    assert.match(first.upload_id, /^ul_[A-Za-z0-9_]+$/);
    const whole = 26 * 1024 * 1024;
    if (first.done) {
      // Put straight to the hub by plain HTTP (`DIRECT_UPLOAD_MIN`): one command, with no bytes, keeps it whole.
      assert.deepEqual([first.offset, first.name, first.bytes], [whole, "huge.mov", 0], `kept whole: ${J(first)}`);
    } else {
      // On the line: the first piece alone, unnamed, at most 4 MiB.
      assert.deepEqual([first.offset, first.name], [0, null], `the first piece, unnamed: ${J(first)}`);
      assert.ok(first.bytes > 0 && first.bytes <= 4 * 1024 * 1024, `a piece of at most 4 MiB: ${J(first)}`);
    }
    assert.equal(await app.run(`document.querySelector(${J(input(".th"))}).files.length`), 0, "the file input left empty: the same file can be picked again");
    // Kept or refused by the hub this runs against, the chip settles; then it goes, and so do its sends.
    await app.until(`!document.querySelector('.th #msg .ich[data-pending]')`, 60_000);
    await app.run(`(() => { const c = [...document.querySelectorAll('.th #msg .ich[data-token-type=att]')].find((x) => x.textContent.includes('huge.mov')); c?.querySelector('[aria-label^="Remove"]')?.click(); return true; })()`);
    await app.run(`(window.__sent = window.__sent.filter(([n]) => n !== 'attachment.upload'), true)`);

    step("a file dropped on the words leaves no drop ring on the composer");
    await app.run(`(() => { const t = document.querySelector('.th #msg'); const d = (window.__ringData = ${files([["ring.txt", "text/plain", "ring"]])}); t.dispatchEvent(new DragEvent('dragenter', { dataTransfer: d, bubbles: true, cancelable: true })); t.dispatchEvent(new DragEvent('dragover', { dataTransfer: d, bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`!!document.querySelector('.th form.comp.drop')`).catch((e) => { throw new Error(`the ring shows while a file is over the box: ${e.message}`); });
    await app.run(`(document.querySelector('.th #msg').dispatchEvent(new DragEvent('drop', { dataTransfer: window.__ringData, bubbles: true, cancelable: true })), true)`);
    await app.until(`${atts(".th")}.includes('ring.txt')`, 15_000);
    assert.equal(await app.run(`!!document.querySelector('.th form.comp.drop')`), false, "and goes with the drop");
    // The chip off again: the rest of the test counts its own.
    await app.run(`(() => { const c = [...document.querySelectorAll('.th #msg .ich[data-token-type=att]')].find((x) => x.textContent.includes('ring.txt')); c.querySelector('[aria-label^="Remove"]').click(); return true; })()`);
    await app.until(`!${atts(".th")}.includes('ring.txt')`);
    await app.run(`(window.__sent = window.__sent.filter(([n, a]) => !(n === 'attachment.upload' && a.name === 'ring.txt')), true)`);

    step("files chosen with Attach go up, each a chip in the words, many at once");
    await app.run(choose(".th", [["notes.txt", "text/plain", "Line one\nLine two\n"], ["q3 plan.pdf", "application/pdf", "%PDF-1.4\n1 0 obj << >> endobj\ntrailer << >>\n%%EOF\n"]]));
    await app.until(`${atts(".th")}.includes('notes.txt') && ${atts(".th")}.includes('q3 plan.pdf')`, 15_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(atts(".th")))}`); });
    assert.equal(await app.run(`document.querySelector(${J(input(".th"))}).files.length`), 0, "the file input left empty");
    assert.equal(await app.run(NO_WINDOW), true, "no Attach window");

    step("a file dropped on the composer outside its words goes up too");
    await app.run(drop(`document.querySelector('.th form.comp .comp-t .tools')`, [["bundle.zip", "application/zip", "PK\u0003\u0004 not much of a zip"]]));
    await app.until(`${atts(".th")}.includes('bundle.zip')`, 15_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(atts(".th")))}`); });
    assert.deepEqual((await app.run(uploads)).sort(), ["bundle.zip", "notes.txt", "q3 plan.pdf"]);
    // The size of each is said on its chip.
    assert.match(await app.run(`document.querySelector('.th #msg .ich[data-token-type=att][title*="notes.txt"]')?.title ?? ''`), /^notes\.txt, \d+ (B|bytes)$/);

    step("sent with no words, the files go with the message and each opens from the hub");
    await app.run(`document.querySelector('.th form.comp').requestSubmit()`);
    const sent = await app.until(`window.__sent.find(([n]) => n === 'thread.send_attached') ?? false`);
    assert.equal(sent[1].thread, t.id);
    assert.equal((sent[1].text.match(/\[\[pill:att:/g) ?? []).length, 3, sent[1].text);
    const chip = (name) => `[...document.querySelectorAll('.th button.ech.file')].find((b) => b.textContent.includes(${J(name)}))`;
    await app.until(`!!${chip("notes.txt")} && !!${chip("q3 plan.pdf")} && !!${chip("bundle.zip")}`, 20_000).catch(async (e) => {
      const seen = await app.run(`(() => { const all = [...document.querySelectorAll('.th *')].filter((n) => n.children.length === 0 && /notes\\.txt|q3 plan/.test(n.textContent)); return all.slice(0, 8).map((n) => n.parentElement.outerHTML.slice(0, 400)); })()`);
      throw new Error(`${e.message}: ${J(seen)}`);
    });

    // A file the message carries opens beside its thread in the Deliverable Surface (DELIVERABLES_UNIFIED_SPEC 2.5, 19
    // point 11), never in a popup: its words drawn there, then Close puts it away.
    await app.run(`(${chip("notes.txt")}.click(), true)`);
    await app.until(`${surfaceWords}.includes('Line two')`, 15_000).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(`${surfaceWords} || 'no surface'`)}`); });
    await app.run(`(${surfaceClose}.click(), true)`);
    await app.until(`!document.querySelector(${J(SURFACE)})`);

    await app.run(`(${chip("q3 plan.pdf")}.click(), true)`);
    // A PDF opens at once in the Deliverable Overlay (never the legacy Review), read there a part at a time.
    await app.until(`!!document.querySelector('.dlo .dlv-title')`, 15_000);
    assert.equal(await app.run(`document.querySelector('.dlo .dlv-title')?.textContent ?? ''`), "q3 plan.pdf");
    assert.equal(await app.run(`!!document.querySelector('.rvx')`), false);
    await app.run(`(document.querySelector('.dlo .dlo-done') ?? document.querySelector('.dlo .dlv-bar .dlv-close')).click()`);
    await app.until(`!document.querySelector('.dlo')`);

    // A zip opens in place; one that isn't really a zip says so, with Download (2.5, 13).
    await app.run(`(${chip("bundle.zip")}.click(), true)`);
    await app.until(`${surfaceWords}.includes('read this archive')`, 15_000).catch(async (e) => { throw new Error(`${e.message}: ${await app.run(`${surfaceWords} || 'no surface'`)}`); });
    assert.ok(await app.run(`[...document.querySelectorAll(${J(SURFACE + " :is(a, button)")})].some((b) => /Download/.test(b.textContent + (b.getAttribute('aria-label') ?? '')))`), "Download is there");
    await app.run(`(${surfaceClose}.click(), true)`);
  } finally {
    await app.close();
  }
});

test("phone: Attach is a finger's size and opens the file chooser, no sheet; a file chosen goes up", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    // A project's new discussion, its composer on screen.
    await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('form.comp #msg')`);
    await app.run(spy);
    await opensChooser(app, "", true);
    step("a file chosen there is a chip in the words");
    await app.run(choose("", [["phone.txt", "text/plain", "from the phone"]]));
    await app.until(`${atts("")}.includes('phone.txt')`, 15_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(atts("")))}`); });
    assert.deepEqual(await app.run(uploads), ["phone.txt"]);
    assert.equal(await app.run(NO_WINDOW), true, "no Attach sheet");
  } finally {
    await app.close();
  }
});
