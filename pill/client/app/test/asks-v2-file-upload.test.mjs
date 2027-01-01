// Asks v2, slice 5b: a `file` part answered from the app. The upload control on the ask's own screen and on its card:
// a file picked, dropped or pasted goes up through the app's own upload (`attachment.upload`); a part that takes one
// file keeps one (a new one takes its place, a drop of several takes the first); several take up to 24. Each file on
// its way shows how far it is and can be stopped; one that failed says why, with Try again and Remove; Send waits while
// one is going, and says "Upload a file" where one is missing. What was uploaded stays through Back and J/K, never sent
// twice; a follow-up that waits on the files shows as they go up and goes as they are removed. The answer goes as
// `{ kind: "files", files }` (never `stored`, which the hub fills), with a comment, or in words instead, or skipped. A
// row of Needs you says "Needs a file" with no tick until there is one. Sent, the files are chips that download from
// the hub. At 1440, 834 and 390, in Dark and Light, with layout-lint's own checks.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 800)} ${String(e.stderr ?? "").slice(0, 400)}`);
  }
};
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? out?.result?.output?.ask?.id ?? out?.output?.ask?.id ?? null;
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);
const partOf = (hub, ask, pid) => askRow(hub, ask)?.parts?.find((p) => p.id === pid);
const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
};

/** Waits until a press on `key` would count: the page's own press guard (`focusQueue.ts`), on the page's clock. */
const settled = (app, key) => app.until(`__pillFocus.pressCounts(${JSON.stringify(key)}, performance.now())`, 10_000);

/** layout-lint's own checks (spacing, overflow, inner scrollers, status dots, orange, contrast, phone targets). */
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

/** A finger at an iPad's width: touch on, nothing that hovers (as assistant.test.mjs's `coarse`). */
async function coarse(app, on) {
  await app.send("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: on ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
}

// ---------------------------------------------------------------- pure

test("a file part, as pure functions: when, the row's answer, the check, the words, the held value", async () => {
  const appWhen = await load("asks/when");
  const syncWhen = await import(pathToFileURL(resolve(here, "../../sync/dist/src/when.js")).href);
  const files = { kind: "files", files: ["att_1"] };
  const none = { kind: "files", files: [] };
  for (const W of [appWhen, syncWhen]) {
    const look = (v) => (p) => (p === "f" ? v : null);
    assert.equal(W.evalWhen({ answered: { part: "f" } }, look(files)), true);
    assert.equal(W.evalWhen({ non_empty: { part: "f" } }, look(files)), true);
    assert.equal(W.evalWhen({ non_empty: { part: "f" } }, look(none)), false);
    for (const leaf of [{ equals: { part: "f", value: "att_1" } }, { any_of: { part: "f", values: ["att_1"] } }, { selected: { part: "f", option: "att_1" } }]) assert.equal(W.evalWhen(leaf, look(files)), false, J(leaf));
  }
  // The app and the predictor read a file part the same way, staged or not.
  const fpart = (id, more = {}) => ({ id, required: true, ...more, spec: { kind: "file", question: "Upload it", accept: [".pdf"], ...(more.spec ?? {}) } });
  const branch = [{ id: "has", required: true, spec: { kind: "choice", options: [{ id: "yes", label: "Yes" }, { id: "no", label: "No" }] } }, fpart("doc", { when: { selected: { part: "has", option: "yes" } } }), { id: "more", required: true, spec: { kind: "text" }, when: { non_empty: { part: "doc" } } }];
  for (const staged of [() => null, (p) => (p === "has" ? { kind: "chosen", options: ["yes"] } : null), (p) => (p === "has" ? { kind: "chosen", options: ["yes"] } : p === "doc" ? files : null), (p) => (p === "has" ? { kind: "chosen", options: ["yes"] } : p === "doc" ? none : null)]) {
    assert.deepEqual([...syncWhen.activePartIds(branch, staged)], [...appWhen.activePartIds(branch, staged)]);
  }
  assert.deepEqual([...appWhen.activePartIds(branch, (p) => (p === "has" ? { kind: "chosen", options: ["yes"] } : p === "doc" ? files : null))], ["has", "doc", "more"]);

  const R = await load("asks/rowAnswer");
  const doc = { id: "att_1", name: "statement.pdf", media_type: "application/pdf", size: 2048 };
  // Staged: the files' ids, never what the hub kept of them.
  assert.deepEqual(R.stagedValue(fpart("f"), { files: [doc] }), { value: { kind: "files", files: ["att_1"] }, skipped: false, words: false, sendsNotes: false });
  assert.deepEqual(R.stagedValue(fpart("f"), {}), { value: null, skipped: false, words: false, sendsNotes: false });
  assert.deepEqual(R.stagedValue(fpart("f"), { files: [doc], open: true, words: "Not to hand" }).value, { kind: "text", text: "Not to hand" }, "answered in words instead");
  assert.equal(R.stagedValue(fpart("f", { required: false }), { picked: [R.SKIP], files: [doc] }).skipped, true);
  // A row: no file, no tick; one going, none either; one up, the member's own, ticked.
  assert.deepEqual(R.rowAnswer({ parts: [fpart("f")] }, () => ({})), { ok: false, why: "Needs a file" });
  assert.deepEqual(R.rowAnswer({ parts: [fpart("f")] }, () => ({ uploading: 1 })), { ok: false, why: "Uploading…" });
  assert.deepEqual(R.rowAnswer({ parts: [fpart("f")] }, () => ({ files: [doc], uploading: 1 })), { ok: false, why: "Uploading…" });
  const one = R.rowAnswer({ parts: [fpart("f")] }, () => ({ files: [doc] }));
  assert.deepEqual([one.ok, one.says, one.own, one.label], [true, ["statement.pdf"], "", "Send file"]);
  assert.deepEqual(one.parts[0].step.value, { kind: "files", files: ["att_1"] });
  const two = R.rowAnswer({ parts: [fpart("f")] }, () => ({ files: [doc, { ...doc, id: "att_2", name: "b.pdf" }], note: "For March" }));
  assert.deepEqual([two.says, two.own, two.label], [["2 files"], "With your comment", "Send 2 files"]);
  assert.deepEqual(R.rowAnswer({ parts: [fpart("f", { required: false }), { id: "a", required: true, spec: { kind: "approve", action: "Go" } }] }, () => ({})).says, ["Approve"], "an optional file with none is left out");
  assert.deepEqual(R.rowAnswer({ parts: [fpart("f"), { id: "w", required: true, spec: { kind: "text" }, when: { non_empty: { part: "f" } } }] }, () => ({ files: [doc] })), { ok: false, why: "Follow-up inside" });
  // Only an optional file asked and none uploaded: the row says the file is missing, never "Nothing picked".
  assert.deepEqual(R.rowAnswer({ parts: [fpart("f", { required: false })] }, () => ({})), { ok: false, why: "No file uploaded" });
  assert.deepEqual(R.rowAnswer({ parts: [fpart("f", { required: false }), fpart("g", { required: false })] }, () => ({ uploading: 0 })), { ok: false, why: "No file uploaded" });
  assert.deepEqual(R.rowAnswer({ parts: [fpart("f", { required: false })] }, () => ({ picked: [R.SKIP] })), { ok: false, why: "Nothing picked" }, "skipped: not a missing file");
  // An upload still going on a part answered in words instead, or skipped, holds nothing back.
  assert.equal(R.rowAnswer({ parts: [fpart("f")] }, () => ({ open: true, words: "Not to hand", files: [doc], uploading: 1 })).ok, true);

  const Q = await load("asks/quick");
  assert.equal(Q.recommendationOf(fpart("f", { recommended: "att_1" })), null, "a file is never recommended");
  assert.equal(Q.quickPlan({ parts: [fpart("f")] }), null, "a check never answers a file");
  assert.equal(Q.quickPlan({ parts: [{ id: "a", required: true, spec: { kind: "approve" } }, fpart("f", { required: false })] }), null);
  assert.equal(Q.recommended({ parts: [fpart("f")] }), null);

  const L = await load("asks/lead");
  assert.equal(L.takesNote("file"), true, "a comment goes beside files");

  const W = await load("asks/fileWords");
  assert.equal(W.FILE_PART_MOST, 24, "as the record has it (`FILE_PART_MOST`)");
  assert.equal(W.acceptWords([".pdf"]), "PDF");
  assert.equal(W.acceptWords([".pdf", "application/pdf", ".csv"]), "PDF, CSV");
  assert.equal(W.acceptWords(["image/*"]), "Images");
  assert.equal(W.acceptWords([]), "Any file");
  assert.equal(W.acceptWords(undefined), "Any file");
  assert.equal(W.acceptWords(["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", ".xls"]), "Excel");
  assert.equal(W.uploadHint([".pdf"], false), "PDF");
  assert.equal(W.uploadHint(["image/*", ".pdf"], true), "Images, PDF · up to 24 files");
  assert.equal(W.acceptAttr([".pdf", "image/*"]), ".pdf,image/*");
  assert.equal(W.acceptAttr([]), undefined);
  assert.deepEqual([0, 812, 14 * 1024, 2.4 * 1024 * 1024, 32 * 1024 * 1024, 1.1 * 1024 ** 3].map(W.sizeWords), ["0 B", "812 B", "14 KB", "2.4 MB", "32 MB", "1.1 GB"]);
  assert.equal(W.filesLabel(["statement.pdf"]), "statement.pdf");
  assert.equal(W.filesLabel(["a", "b", "c"]), "3 files");
  assert.equal(W.filesLabel([""]), "1 file");
  // An answer's files as the hub kept them; drawn before it has said, by id alone, in the order sent.
  assert.deepEqual(W.storedFiles({ kind: "files", files: ["att_2", "att_1"], stored: [{ id: "att_1", name: "a.pdf", size: 10, mime: "application/pdf" }] }), [
    { id: "att_2", name: "", size: null, mime: "" },
    { id: "att_1", name: "a.pdf", size: 10, mime: "application/pdf" },
  ]);
  assert.deepEqual(W.storedFiles({ kind: "files", files: ["att_9"] }), [{ id: "att_9", name: "", size: null, mime: "" }], "no `stored` yet: never a crash");
});

// ---------------------------------------------------------------- the app

/** Records every command the page sends, and can hold or fail the uploads (`__hold()`, `__go()`, `__failNext`). */
const spy = `(() => { const p = __pill.the(); if (p.__fspy) return true; p.__fspy = true; window.__sent = []; window.__gate = null; window.__failNext = 0;
  const o = p.send.bind(p);
  p.send = (n, a, x) => {
    window.__sent.push([n, JSON.parse(JSON.stringify(a ?? {}))]);
    if (n === 'attachment.upload' && window.__failNext > 0) { window.__failNext--; return { answer: Promise.resolve({ ok: false, reason: 'the hub is busy' }) }; }
    const r = o(n, a, x);
    if (n === 'attachment.upload' && window.__gate) { const g = window.__gate; return { answer: g.then(() => r.answer) }; }
    return r;
  };
  window.__hold = () => { let go; window.__gate = new Promise((r) => (go = r)); window.__go = () => { window.__gate = null; go(); }; return true; };
  const click = HTMLAnchorElement.prototype.click; window.__dl = [];
  HTMLAnchorElement.prototype.click = function () { if (this.download) { window.__dl.push([this.download, this.href]); return; } return click.call(this); };
  return true; })()`;
const uploads = `window.__sent.filter(([n]) => n === 'attachment.upload').map(([, a]) => a.name)`;
const answers = `window.__sent.filter(([n]) => n === 'ask.answer' || n === 'ask.answer_many')`;

const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
// The desktop's and the tablet's rows (`.akrl`), and the phone's own Inbox (`.mbi-l`, MobileInbox.tsx).
const li = (id) => `document.querySelector(${J(`.main :is(.akrl, .mbi-l) > li[data-ask-id="${id}"]`)})`;
const openGroups = `(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`;
const part = (id, pid) => `${view(id)}.querySelector(${J(`[data-part="${pid}"]`)})`;
/** Picks an option by its words once it is drawn (the view draws its parts as its ask's row lands): true once picked. */
const pickIn = (id, pid, label) => `(() => { const o = [...(${part(id, pid)}?.querySelectorAll('.aop-o') ?? [])].find((o) => o.textContent.includes(${J(label)})); if (!o) return false; o.querySelector('input').click(); return true; })()`;
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
/** A 1x1 PNG, so a picture is a picture as the hub reads its bytes. */
const PNG = "base64:iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const made = (list) => `(() => { const d = new DataTransfer(); for (const [name, type, text] of ${J(list)}) d.items.add(new File([text.startsWith('base64:') ? Uint8Array.from(atob(text.slice(7)), (c) => c.charCodeAt(0)) : text], name, { type })); return d; })()`;
/** Files chosen in the picker of the control under `scope`. */
const pickFiles = (scope, list) => `(() => { const i = ${scope}.querySelector('.akfu input[type=file]'); const d = ${made(list)}; i.files = d.files; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
/** Files dropped on the control under `scope`. */
const dropFiles = (scope, list) => `(() => { const t = ${scope}.querySelector('.akfu-drop'); const d = ${made(list)}; for (const type of ['dragenter', 'dragover', 'drop']) t.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: d })); return true; })()`;
/** Files pasted into the control under `scope`, focused. */
const pasteFiles = (scope, list) => `(() => { const t = ${scope}.querySelector('.akfu-drop'); t.focus(); const d = ${made(list)}; t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`;
const chips = (scope) => `[...${scope}.querySelectorAll('.akfu-f[data-state="done"] .akfu-nm')].map((n) => n.textContent)`;

/** A project of its own with a thread that asks: what the list holds is only what the test raised. */
function seed(hub, tag) {
  const project = madeId(cmd(hub, "project.create", { name: `Files ${tag}` }));
  assert.ok(project, "the project");
  const thread = madeId(cmd(hub, "thread.create", { project, title: `Close the quarter ${tag}` }));
  assert.ok(thread, "the thread");
  const raise = (args) => {
    const out = cmd(hub, "ask.raise", args, thread);
    const id = madeId(out) ?? rows(hub, "ask").find((a) => a.title === args.title)?.id;
    assert.ok(id, J(out).slice(0, 400));
    return id;
  };
  const contract = raise({ title: `Send the signed contract ${tag}`, context: "The supplier needs the signed contract back before they start the work on Monday.", parts: [{ id: "doc", kind: "file", question: "Upload the signed contract", accept: [".pdf"] }] });
  const receipts = raise({ title: `Share the trip receipts ${tag}`, context: "Finance closes the quarter on Friday and needs every receipt from the March trip.", parts: [{ id: "receipts", kind: "file", question: "Upload the receipts", accept: ["image/*", ".pdf"], several: true }] });
  const invoice = raise({
    title: `File the supplier invoice ${tag}`,
    context: "The supplier says they sent an invoice in February, and the books need it before the quarter closes.",
    parts: [
      { id: "has", kind: "choice", question: "Do you have the invoice?", options: [{ id: "yes", label: "Yes, I have it", consequence: "You upload it here." }, { id: "no", label: "No", consequence: "I ask the supplier again." }] },
      { id: "doc", kind: "file", question: "Upload the invoice", accept: [".pdf"], when: { selected: { part: "has", option: "yes" } } },
      { id: "more", kind: "text", question: "Anything odd about it?", when: { answered: { part: "doc" } } },
    ],
  });
  const damage = raise({
    title: `Report the van damage ${tag}`,
    context: "The van came back with a dent, and the insurer wants a short report today.",
    parts: [
      { id: "photo", kind: "file", required: false, question: "Any photos of the damage?", accept: ["image/*"], several: true },
      { id: "desc", kind: "text", question: "What happened?" },
    ],
  });
  const card = raise({ title: `Upload the floor plan ${tag}`, context: "The movers want the floor plan of the new office before they quote.", parts: [{ id: "plan", kind: "file", question: "Upload the floor plan", accept: [".pdf", "image/*"] }] });
  return { project, thread, contract, receipts, invoice, damage, card };
}

test("a file part at 1440: pick, drop, paste, replace, stop, fail, retry, keep, branch, words, skip, send, download", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const s = seed(app.hub, "1440");
    /** Needs you, its groups open, with `id`'s row on it (an ask answered here leaves the list). */
    const list = async (id = s.contract) => {
      await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
      await app.until(`${openGroups} && !!${li(id)}`, 20_000).catch(async (e) => {
        const seen = await app.run(`({ hash: location.hash, rows: [...document.querySelectorAll('.main :is(.akrl, .mbi-l) > li[data-ask-id]')].map((l) => l.dataset.askId), groups: [...document.querySelectorAll('.main .gp h2')].map((h) => h.textContent) })`);
        throw new Error(`${e.message}\nwanted ${id} (${askRow(app.hub, id)?.state}); the list: ${J(seen)}`);
      });
    };
    const open = async (id) => {
      await list(id);
      await app.run(`${li(id)}.querySelector('.ar').click()`);
      await app.until(`!!${view(id)}?.querySelector('.akq')`, 15_000);
    };
    /** The ask on its own screen by its address, as a link or a notification opens it: no list order behind it. */
    const openAt = async (id) => {
      await app.run(`location.hash = ${J(`#/p/${s.project}/needs/${id}`)}`);
      await app.until(`!!${view(id)}?.querySelector('.akq')`, 15_000);
    };
    const rowOf = (id) => app.run(`(() => { const l = ${li(id)}; return { says: l.querySelector('.akr-a1 .rt')?.textContent ?? null, own: l.querySelector('.akr-mk')?.textContent ?? null, why: l.querySelector('.akr-no')?.textContent ?? null, tick: l.querySelector(':scope > .apr')?.getAttribute('aria-label') ?? null }; })()`);

    step("the list: a file part says it needs a file, and has no tick");
    await list();
    await app.run(spy);
    assert.deepEqual(await rowOf(s.contract), { says: null, own: null, why: "Needs a file", tick: null });

    step("one file: the control says what it takes; the picker goes up through attachment.upload; its chip names it");
    await open(s.contract);
    const doc = part(s.contract, "doc");
    assert.equal(await app.run(`${doc}.querySelector('.akfu-drop .akfu-t').textContent`), "Upload a file");
    assert.equal(await app.run(`${doc}.querySelector('.akfu-drop .akfu-h').textContent`), "PDF");
    assert.equal(await app.run(`${doc}.querySelector('.akfu input[type=file]').accept`), ".pdf");
    assert.equal(await app.run(`${doc}.querySelector('.akfu input[type=file]').multiple`), false);
    assert.equal(await app.run(`${view(s.contract)}.querySelector('.akb .btn.pri').textContent.trim()`), "Send file");
    await app.run(pickFiles(doc, [["draft.pdf", "application/pdf", "%PDF-1.4 draft"]]));
    await app.until(`${J(["draft.pdf"])}.join() === ${chips(doc)}.join()`, 15_000);
    assert.deepEqual(await app.run(uploads), ["draft.pdf"]);
    assert.ok((await app.run(`${doc}.querySelector('.akfu-f .akfu-s').textContent`)).endsWith(" B"));
    assert.equal(await app.run(`${doc}.querySelector('.akfu-input, .akfu input[type=file]').value`), "", "the picker is emptied: the same file can be picked again");
    assert.equal(await app.run(`${doc}.querySelector('.akfu-drop .akfu-t').textContent`), "Choose another file");

    step("one file: a new pick takes its place; a drop of several takes the first and says so; a paste the same");
    await app.run(pickFiles(doc, [["signed.pdf", "application/pdf", "%PDF-1.4 signed"]]));
    await app.until(`${chips(doc)}.join() === 'signed.pdf'`, 15_000);
    await app.run(dropFiles(doc, [["contract-final.pdf", "application/pdf", "%PDF-1.4 final, signed by both"], ["extra.pdf", "application/pdf", "%PDF extra"]]));
    await app.until(`${chips(doc)}.join() === 'contract-final.pdf'`, 15_000);
    assert.equal(await app.run(`${doc}.querySelector('.akfu-note')?.textContent`), "Only one file is needed, so the first was taken.");
    assert.ok(!(await app.run(uploads)).includes("extra.pdf"), "the second dropped file never went up");
    await app.run(`${doc}.querySelector('.akfu-drop').dispatchEvent(new DragEvent('dragleave', { bubbles: true }))`);
    assert.equal(await app.run(`${doc}.querySelector('.akfu').hasAttribute('data-drag')`), false);

    step("in flight: the bar says Uploading, Send is held; Stop takes it off and keeps the file that was up");
    await app.run(`__hold()`);
    await app.run(pasteFiles(doc, [["scan.pdf", "application/pdf", "%PDF scan"]]));
    await app.until(`!!${doc}.querySelector('.akfu-f[data-state="up"] [role=progressbar]')`, 10_000);
    assert.equal(await app.run(`${doc}.querySelector('.akfu-f[data-state="up"] .akfu-nm').textContent`), "scan.pdf");
    assert.equal(await app.run(`${view(s.contract)}.querySelector('.akb .akb-up')?.textContent.trim()`), "Uploading…");
    assert.equal(await app.run(`${view(s.contract)}.querySelector('.akb .btn.pri').disabled`), true);
    assert.equal(await app.run(`${doc}.querySelector('.akfu-f[data-state="up"] .akfu-x').getAttribute('aria-label')`), "Stop uploading scan.pdf");
    await app.run(`${doc}.querySelector('.akfu-f[data-state="up"] .akfu-x').click()`);
    await app.until(`!${doc}.querySelector('.akfu-f[data-state="up"]') && !${view(s.contract)}.querySelector('.akb .akb-up')`);
    await app.run(`__go()`);
    await sleep(300);
    assert.equal(await app.run(`${chips(doc)}.join()`), "contract-final.pdf", "stopped: the file that was up stays, the stopped one never lands");
    assert.equal(await app.run(`${view(s.contract)}.querySelector('.akb .btn.pri').disabled`), false);

    step("failed: why, Try again and Remove; tried again, it lands");
    await app.run(`window.__failNext = 1`);
    await app.run(pickFiles(doc, [["retry.pdf", "application/pdf", "%PDF retry"]]));
    await app.until(`${doc}.querySelector('.akfu-f[data-state="failed"] .akfu-why')?.textContent === 'The hub is busy'`, 10_000);
    assert.equal(await app.run(`${doc}.querySelector('.akfu-f[data-state="failed"] .akfu-r').textContent.trim()`), "Try again");
    const retryName = await app.run(`${doc}.querySelector('.akfu-f[data-state="failed"] .akfu-r').getAttribute('aria-label')`);
    assert.ok(retryName.startsWith("Try again"), `its name holds the words on it (WCAG 2.5.3): ${retryName}`);
    assert.equal(retryName, "Try again: retry.pdf");

    step("Try again pressed: the button goes, the focus moves to the same chip's Stop, never lost to the page");
    await app.run(`__hold()`);
    await app.run(`(() => { const b = ${doc}.querySelector('.akfu-f[data-state="failed"] .akfu-r'); b.focus(); b.click(); return true; })()`);
    await app.until(`document.activeElement?.matches?.('.akfu-f[data-state="up"] .akfu-x') && ${doc}.contains(document.activeElement)`, 5_000).catch(async (e) => {
      const at = await app.run(`({ tag: document.activeElement?.tagName, cls: document.activeElement?.className, label: document.activeElement?.getAttribute?.('aria-label') ?? null })`);
      throw new Error(`${e.message}\nthe focus is on ${J(at)}`);
    });
    assert.equal(await app.run(`document.activeElement.getAttribute('aria-label')`), "Stop uploading retry.pdf");
    assert.equal(await app.run(`document.activeElement.closest('.akfu-f').querySelector('.akfu-nm').textContent`), "retry.pdf");
    await app.run(`__go()`);
    await app.until(`${chips(doc)}.join() === 'retry.pdf' && !${doc}.querySelector('.akfu-f[data-state="failed"]')`, 15_000);

    step("the retried file lands: its going chip goes, the focus moves to the uploaded file's Remove, never lost to the page");
    await app.until(`document.activeElement?.matches?.('.akfu-f[data-state="done"] .akfu-x') && ${doc}.contains(document.activeElement)`, 5_000).catch(async (e) => {
      const at = await app.run(`({ tag: document.activeElement?.tagName, cls: document.activeElement?.className, label: document.activeElement?.getAttribute?.('aria-label') ?? null })`);
      throw new Error(`${e.message}\nthe focus is on ${J(at)}`);
    });
    assert.equal(await app.run(`document.activeElement.getAttribute('aria-label')`), "Remove retry.pdf");
    assert.equal(await app.run(`document.activeElement.closest('.akfu-f').querySelector('.akfu-nm').textContent`), "retry.pdf");
    await app.run(`window.__failNext = 1`);
    await app.run(pickFiles(doc, [["gone.pdf", "application/pdf", "%PDF gone"]]));
    await app.until(`!!${doc}.querySelector('.akfu-f[data-state="failed"]')`, 10_000);
    await app.run(`${doc}.querySelector('.akfu-f[data-state="failed"] .akfu-x').click()`);
    await app.until(`!${doc}.querySelector('.akfu-f[data-state="failed"]')`);
    assert.equal(await app.run(`${chips(doc)}.join()`), "retry.pdf");

    step("Try again pressed, then the member moves the focus on at once: it stays where they put it, never taken back");
    await app.run(`window.__failNext = 1`);
    await app.run(pickFiles(doc, [["moved.pdf", "application/pdf", "%PDF moved"]]));
    await app.until(`!!${doc}.querySelector('.akfu-f[data-state="failed"] .akfu-r')`, 10_000);
    await app.run(`__hold()`);
    await app.run(`(() => { const b = ${doc}.querySelector('.akfu-f[data-state="failed"] .akfu-r'); b.focus(); b.click(); ${doc}.querySelector('.akfu-drop').focus(); return true; })()`);
    await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    const kept = await app.run(`({ drop: document.activeElement === ${doc}.querySelector('.akfu-drop'), tag: document.activeElement?.tagName, cls: document.activeElement?.className, label: document.activeElement?.getAttribute?.('aria-label') ?? null })`);
    assert.equal(kept.drop, true, `the focus stays on the upload target: it is on ${J(kept)}`);
    assert.equal(await app.run(`${doc}.querySelector('.akfu-f[data-state="up"] .akfu-nm')?.textContent`), "moved.pdf", "the retry is going");
    await app.run(`${doc}.querySelector('.akfu-f[data-state="up"] .akfu-x').click()`);
    await app.until(`!${doc}.querySelector('.akfu-f[data-state="up"]')`);
    await app.run(`__go()`);
    await sleep(300);
    assert.equal(await app.run(`${chips(doc)}.join()`), "retry.pdf", "stopped: the retried file never lands");

    step("sent: one ask.answer with { kind: files, files } and never stored; the hub keeps what it is");
    await app.run(pickFiles(doc, [["contract-signed.pdf", "application/pdf", "%PDF-1.4 the signed contract"]]));
    await app.until(`${chips(doc)}.join() === 'contract-signed.pdf'`, 15_000);
    await app.run(`window.__sent.length = 0`);
    await settled(app, `ask:${s.contract}`);
    await app.run(`${view(s.contract)}.querySelector('.akb .btn.pri').click()`);
    const sentDoc = await waitFor("the contract answered", () => partOf(app.hub, s.contract, "doc")?.answer);
    const wire = await app.run(answers);
    assert.equal(wire.length, 1, J(wire));
    assert.equal(wire[0][0], "ask.answer");
    assert.deepEqual(Object.keys(wire[0][1].value).sort(), ["files", "kind"], "never `stored`");
    assert.equal(wire[0][1].value.kind, "files");
    assert.equal(wire[0][1].value.files.length, 1);
    assert.match(wire[0][1].value.files[0], /^att_/);
    assert.deepEqual(sentDoc.value.files, wire[0][1].value.files);
    assert.equal(sentDoc.value.stored?.[0]?.name, "contract-signed.pdf", "the hub filled in what it kept");

    step("answered: its file a chip, named and sized, that downloads it from the hub");
    await app.run(`location.hash = ${J(`#/p/${s.project}/needs/${s.contract}`)}`);
    await app.until(`!!${view(s.contract)}?.querySelector('.akfu-sent .akfu-o')`, 15_000);
    assert.equal(await app.run(`${view(s.contract)}.querySelector('.akfu-sent .akfu-nm').textContent`), "contract-signed.pdf");
    assert.match(await app.run(`${view(s.contract)}.querySelector('.akfu-sent .akfu-s').textContent`), /^\d+ B$/);
    assert.equal(await app.run(`${view(s.contract)}.querySelector('.akfu-sent .akfu-o').getAttribute('aria-label')`), "Download contract-signed.pdf");
    await app.run(`${view(s.contract)}.querySelector('.akfu-sent .akfu-o').click()`);
    const dl = await app.until(`window.__dl.length ? window.__dl[0] : false`, 15_000);
    assert.equal(dl[0], "contract-signed.pdf");
    assert.match(dl[1], /^blob:/);
    assert.equal(await app.run(`fetch(${J(dl[1])}).then((r) => r.text())`), "%PDF-1.4 the signed contract");

    step("answered, on a page fresh from a reload: the chip is named and sized from the hub's `stored` alone");
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/p/${s.project}/needs/${s.contract}` });
    await app.until(`typeof __pill !== 'undefined' && !!${view(s.contract)}?.querySelector('.akfu-sent .akfu-o')`, 30_000);
    assert.equal(await app.run(`${view(s.contract)}.querySelector('.akfu-sent .akfu-nm').textContent`), "contract-signed.pdf");
    assert.equal(await app.run(`${view(s.contract)}.querySelector('.akfu-sent .akfu-s').textContent`), `${sentDoc.value.stored[0].size} B`);
    await app.run(spy);

    step("several: dropped, two at once; a chip each; Remove takes one off");
    await open(s.receipts);
    const rc = part(s.receipts, "receipts");
    assert.equal(await app.run(`${rc}.querySelector('.akfu-drop .akfu-h').textContent`), "Images, PDF · up to 24 files");
    assert.equal(await app.run(`${rc}.querySelector('.akfu input[type=file]').multiple`), true);
    await app.run(dropFiles(rc, [["taxi.png", "image/png", PNG], ["hotel.pdf", "application/pdf", "%PDF hotel"]]));
    await app.until(`${chips(rc)}.length === 2`, 15_000);
    assert.deepEqual((await app.run(chips(rc))).sort(), ["hotel.pdf", "taxi.png"]);
    assert.equal(await app.run(`${rc}.querySelector('.akfu-f[data-state="done"] img.akfu-th')?.src.startsWith('blob:') ?? false`), true, "a picture shows its own preview");
    await app.run(pasteFiles(rc, [["lunch.pdf", "application/pdf", "%PDF lunch"]]));
    await app.until(`${chips(rc)}.length === 3`, 15_000);
    await app.run(`[...${rc}.querySelectorAll('.akfu-f[data-state="done"]')].find((f) => f.textContent.includes('lunch.pdf')).querySelector('.akfu-x').click()`);
    await app.until(`${chips(rc)}.length === 2`);
    assert.equal(await app.run(`${view(s.receipts)}.querySelector('.akb .btn.pri').textContent.trim()`), "Send 2 files");
    assert.equal(await app.run(`${view(s.receipts)}.querySelector('.akb .akf textarea')?.placeholder`), "Add a comment");
    await app.run(typeInto(`${view(s.receipts)}.querySelector('.akb .akf textarea')`, "From the March trip"));

    step("Back, then the ask again: the files are there, never uploaded twice; the row prints them with a tick");
    const before = (await app.run(uploads)).length;
    await app.run(`((x) => (x ? x.click() : __pillRoute.back()))(${view(s.receipts)}.querySelector('.akv-x'))`);
    await app.until(`!!${li(s.receipts)}`, 10_000);
    await app.until(`${li(s.receipts)}.querySelector('.akr-a1 .rt')?.textContent === '2 files'`, 10_000);
    assert.equal((await rowOf(s.receipts)).own, "With your comment");
    const order = await app.run(`[...document.querySelectorAll('.main .akrl > li[data-ask-id]')].map((l) => l.dataset.askId)`);
    const away = order.indexOf(s.receipts) < order.length - 1 ? "j" : "k";
    assert.equal(await app.run(`${li(s.receipts)}.querySelector(':scope > .apr')?.getAttribute('aria-label')`), `Send 2 files: Share the trip receipts 1440`);
    await app.run(`${li(s.receipts)}.querySelector('.ar').click()`);
    await app.until(`!!${view(s.receipts)} && ${chips(rc)}.length === 2`, 10_000);
    step("J and K away and back: still there");
    await app.run(`document.body.focus(); window.dispatchEvent(new KeyboardEvent('keydown', { key: ${J(away)}, bubbles: true }))`);
    await app.until(`!${view(s.receipts)}`, 10_000);
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${J(away === "j" ? "k" : "j")}, bubbles: true }))`);
    await app.until(`!!${view(s.receipts)} && ${chips(rc)}.length === 2`, 10_000);
    assert.equal((await app.run(uploads)).length, before, "nothing uploaded again");
    assert.equal(await app.run(`${view(s.receipts)}.querySelector('.akb .akf textarea').value`), "From the March trip");

    step("an upload left going when the member steps away lands in the part all the same");
    await app.run(`__hold()`);
    await app.run(pickFiles(rc, [["parking.png", "image/png", PNG]]));
    await app.until(`!!${rc}.querySelector('.akfu-f[data-state="up"]')`);
    await app.run(`((x) => (x ? x.click() : __pillRoute.back()))(${view(s.receipts)}.querySelector('.akv-x'))`);
    await app.until(`!!${li(s.receipts)}`, 10_000);
    await app.until(`${li(s.receipts)}.querySelector('.akr-no')?.textContent === 'Uploading…' && !${li(s.receipts)}.querySelector(':scope > .apr')`, 10_000);
    await app.run(`__go()`);
    await app.until(`${li(s.receipts)}.querySelector('.akr-a1 .rt')?.textContent === '3 files'`, 15_000);
    await app.run(`${li(s.receipts)}.querySelector('.ar').click()`);
    await app.until(`!!${view(s.receipts)} && ${chips(rc)}.length === 3`, 10_000);

    step("several sent with its comment: { kind: files, files: [3] }, the note beside it");
    await app.run(`window.__sent.length = 0`);
    await settled(app, `ask:${s.receipts}`);
    await app.run(`${view(s.receipts)}.querySelector('.akb .btn.pri').click()`);
    const sentRc = await waitFor("the receipts answered", () => partOf(app.hub, s.receipts, "receipts")?.answer);
    const wireRc = (await app.run(answers))[0][1];
    assert.deepEqual([wireRc.value.kind, wireRc.value.files.length, "stored" in wireRc.value, wireRc.note], ["files", 3, false, "From the March trip"]);
    assert.equal(sentRc.note, "From the March trip");
    assert.deepEqual(sentRc.value.stored.map((f) => f.name).sort(), ["hotel.pdf", "parking.png", "taxi.png"]);

    step("a branch: the file part comes with its option, the follow-up with its file, and both go as they are undone");
    await openAt(s.invoice);
    assert.equal(await app.run(`!!${part(s.invoice, "doc")}`), false);
    await app.until(pickIn(s.invoice, "has", "Yes, I have it"));
    await app.until(`!!${part(s.invoice, "doc")}?.querySelector('.akfu-drop')`);
    assert.equal(await app.run(`!!${part(s.invoice, "more")}`), false, "the follow-up waits on the file");
    step("Send with no file: nothing sent, the control in view and focused, Upload a file said there");
    await app.run(`window.__sent.length = 0`);
    await settled(app, `ask:${s.invoice}`);
    await app.run(`${view(s.invoice)}.querySelector('.akb .btn.pri').click()`);
    await app.until(`(${part(s.invoice, "doc")}.querySelector('.akq-er')?.textContent ?? '') === 'Upload a file'`);
    await app.until(`document.activeElement === ${part(s.invoice, "doc")}.querySelector('.akfu-drop')`, 5_000);
    assert.equal(await app.run(`${part(s.invoice, "doc")}.querySelector('.akfu-drop').getAttribute('aria-invalid')`), "true");
    assert.deepEqual(await app.run(answers), [], "nothing sent");
    await app.run(pickFiles(part(s.invoice, "doc"), [["invoice-feb.pdf", "application/pdf", "%PDF invoice"]]));
    await app.until(`!!${part(s.invoice, "more")} && !${part(s.invoice, "doc")}.querySelector('.akq-er')`, 15_000);
    await app.run(`${part(s.invoice, "doc")}.querySelector('.akfu-f[data-state="done"] .akfu-x').click()`);
    await app.until(`!${part(s.invoice, "more")}`);
    await app.run(pickFiles(part(s.invoice, "doc"), [["invoice-feb.pdf", "application/pdf", "%PDF invoice"]]));
    await app.until(`!!${part(s.invoice, "more")}`, 15_000);
    await app.until(pickIn(s.invoice, "has", "No"));
    await app.until(`!${part(s.invoice, "doc")} && !${part(s.invoice, "more")}`);
    await app.until(pickIn(s.invoice, "has", "Yes, I have it"));
    await app.until(`!!${part(s.invoice, "more")} && ${chips(part(s.invoice, "doc"))}.join() === 'invoice-feb.pdf'`, 10_000);
    const rb = await app.run(`[...${view(s.invoice)}.querySelectorAll('.akb-rb .akb-i')].map((b) => b.textContent.trim())`);
    assert.deepEqual(rb, ["1Yes, I have it", "2invoice-feb.pdf", "3No answer yet"]);
    await app.run(typeInto(`${part(s.invoice, "more")}.querySelector('textarea')`, "It is in euros"));
    await app.run(`window.__sent.length = 0`);
    await settled(app, `ask:${s.invoice}`);
    await app.run(`${view(s.invoice)}.querySelector('.akb .btn.pri').click()`);
    await waitFor("the invoice answered", () => askRow(app.hub, s.invoice)?.state === "answered");
    const many = (await app.run(answers)).find(([n]) => n === "ask.answer_many")?.[1];
    const fileAnswer = many?.answers?.find((a) => a.part === "doc");
    assert.ok(fileAnswer, J(many));
    assert.deepEqual(Object.keys(fileAnswer.value).sort(), ["files", "kind"]);
    assert.equal(partOf(app.hub, s.invoice, "doc")?.answer?.value?.stored?.[0]?.name, "invoice-feb.pdf");

    step("an optional file: Skip this one, Answer this one, then in words instead");
    await openAt(s.damage);
    const ph = part(s.damage, "photo");
    assert.ok((await app.run(`${ph}.textContent`)).includes("Skip this one"));
    step("an upload still going under Skip, then under words: hidden, it never holds Send");
    await app.run(`__hold()`);
    await app.run(pickFiles(ph, [["dent.png", "image/png", PNG]]));
    await app.until(`!!${ph}.querySelector('.akfu-f[data-state="up"]') && ${view(s.damage)}.querySelector('.akb .btn.pri').disabled`, 10_000);
    await app.run(`[...${ph}.querySelectorAll('.akfu-alt .lk')].find((b) => b.textContent === 'Skip this one').click()`);
    await app.until(`!${ph}.querySelector('.akfu') && ${ph}.querySelector('.akfu-note')?.textContent === 'Skipped'`);
    await app.until(`!${view(s.damage)}.querySelector('.akb .btn.pri').disabled && !${view(s.damage)}.querySelector('.akb .akb-up')`, 5_000);
    assert.equal(await app.run(`${view(s.damage)}.querySelector('.akb-rb .akb-i').textContent.trim()`), "1Skipped");
    await app.run(`[...${ph}.querySelectorAll('.akfu-alt .lk')].find((b) => b.textContent === 'Answer this one').click()`);
    await app.until(`!!${ph}.querySelector('.akfu-drop')`);
    await app.run(`[...${ph}.querySelectorAll('.akfu-alt .lk')].find((b) => b.textContent === 'Answer in words instead').click()`);
    await app.until(`!${ph}.querySelector('.akfu') && ${ph}.querySelector('.akf textarea')?.placeholder === 'Your answer'`);
    await app.run(typeInto(`${ph}.querySelector('.akf textarea')`, "No photos, it was dark"));
    await app.until(`!${view(s.damage)}.querySelector('.akb .btn.pri').disabled && !${view(s.damage)}.querySelector('.akb .akb-up')`, 5_000);
    await app.run(`__go()`);
    await app.run(typeInto(`${part(s.damage, "desc")}.querySelector('textarea')`, "A bollard in the car park"));
    await app.run(`window.__sent.length = 0`);
    await settled(app, `ask:${s.damage}`);
    await app.run(`${view(s.damage)}.querySelector('.akb .btn.pri').click()`);
    await waitFor("the damage answered", () => askRow(app.hub, s.damage)?.state === "answered");
    assert.deepEqual(partOf(app.hub, s.damage, "photo")?.answer?.value, { kind: "text", text: "No photos, it was dark" });

    step("on its card in the thread: upload, a comment beside it, Send file");
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(s.thread)} } })`);
    const card = `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J("Upload the floor plan 1440")})`;
    await app.until(`(() => { const c = ${card}; if (c) c.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.akfu-drop'); })()`, 20_000);
    assert.equal(await app.run(`[...${card}.querySelectorAll('.acts .btn')].find((b) => b.textContent.trim() === 'Send file')?.disabled`), true, "nothing to send yet");
    step("on its card: WebKit's beforepaste said yes to, and a paste of files kept from the thread's composer");
    assert.equal(await app.run(`(() => { const e = new Event('beforepaste', { bubbles: true, cancelable: true }); ${card}.querySelector('.akfu-drop').dispatchEvent(e); return e.defaultPrevented; })()`), true);
    await app.run(`window.__leak = 0; window.__leakOn = () => window.__leak++; document.addEventListener('paste', window.__leakOn)`);
    await app.run(pasteFiles(card, [["floor-plan.pdf", "application/pdf", "%PDF floor plan"]]));
    await app.until(`${chips(card)}.join() === 'floor-plan.pdf'`, 15_000);
    assert.equal(await app.run(`window.__leak`), 0, "the paste never reached the page, where the composer takes stray pastes");
    await app.run(`document.removeEventListener('paste', window.__leakOn)`);
    await app.run(`[...${card}.querySelectorAll('.acts .lk')].find((b) => b.textContent.includes('Add a comment')).click()`);
    await app.until(`!!${card}.querySelector('.anote textarea')`);
    await app.run(typeInto(`${card}.querySelector('.anote textarea')`, "Second floor only"));
    await app.run(`window.__sent.length = 0`);
    await app.run(`[...${card}.querySelectorAll('.acts .btn')].find((b) => b.textContent.trim() === 'Send file').click()`);
    const plan = await waitFor("the plan answered", () => partOf(app.hub, s.card, "plan")?.answer);
    assert.equal(plan.note, "Second floor only");
    assert.equal(plan.value.stored?.[0]?.name, "floor-plan.pdf");
    assert.deepEqual(Object.keys((await app.run(answers))[0][1].value).sort(), ["files", "kind"]);
    // Answered, the card leaves the thread for its answered chip (answered-ask-chip.test.mjs); the answered files' own
    // chips are read on the ask's screen above.
    await app.until(`!${card}?.querySelector('.akfu-drop')`, 15_000);

    step("rewritten by its asker while a file goes up: the landing keeps the rewrite said, and the first Send is refused");
    const rwId = madeId(cmd(app.hub, "ask.raise", { title: "Upload the seating plan 1440", context: "The venue wants the seating plan before it sets the tables.", parts: [{ id: "seat", kind: "file", question: "Upload the seating plan", accept: [".pdf"] }] }, s.thread)) ?? rows(app.hub, "ask").find((a) => a.title === "Upload the seating plan 1440")?.id;
    assert.ok(rwId, "the seating ask");
    const rw = `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J("Upload the seating plan 1440")})`;
    await app.until(`(() => { const c = ${rw}; if (c) c.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.akfu-drop'); })()`, 20_000);
    // What the part was read at: its own revision (`Part.updated_rev`), the one `expect_rev` goes with.
    const readAt = Number(partOf(app.hub, rwId, "seat")?.updated_rev ?? 0);
    await app.run(`__hold()`);
    await app.run(pickFiles(rw, [["seating-old.pdf", "application/pdf", "%PDF seating"]]));
    await app.until(`!!${rw}.querySelector('.akfu-f[data-state="up"]')`, 10_000);
    const rewrote = cmd(app.hub, "ask.update", { ask: rwId, reason: "The venue wants the plan as a picture now.", replace_parts: [{ id: "seat", kind: "file", question: "Upload a photo of the seating plan", accept: ["image/*", ".pdf"] }] }, s.thread);
    assert.ok(rewrote.ok !== false, J(rewrote).slice(0, 400));
    await app.until(`!!${rw}.querySelector('.apchg') && (${rw}.textContent ?? '').includes('Upload a photo of the seating plan')`, 15_000);
    await app.run(`__go()`);
    await app.until(`${chips(rw)}.join() === 'seating-old.pdf' && !${rw}.querySelector('.akfu-f[data-state="up"]')`, 15_000);
    await sleep(300);
    assert.equal(await app.run(`!!${rw}.querySelector('.apchg')`), true, "the landing is not a look: the rewrite is still said");
    await app.run(`window.__sent.length = 0`);
    const sendSeat = `[...${rw}.querySelectorAll('.acts .btn')].find((b) => b.textContent.trim() === 'Send file')`;
    await app.run(`${sendSeat}.click()`);
    await app.until(`(${rw}?.textContent ?? '').includes('This part was just rewritten. Check it, then answer again.')`, 15_000);
    const first = (await app.run(answers))[0]?.[1];
    assert.equal(first?.expect_rev, readAt, `sent with the revision read before the rewrite: ${J(first)}`);
    assert.ok(Number(partOf(app.hub, rwId, "seat")?.updated_rev) > readAt, "the rewrite moved the part on past it");
    assert.ok(!partOf(app.hub, rwId, "seat")?.answer, "nothing taken on a part not looked at");
    assert.equal(await app.run(`!!${rw}.querySelector('.apchg')`), false, "the refusal is the look");
    await app.run(`${sendSeat}.click()`);
    const seat = await waitFor("the seating plan answered", () => partOf(app.hub, rwId, "seat")?.answer);
    assert.equal(seat.value.stored?.[0]?.name, "seating-old.pdf");
    assert.deepEqual(await app.run(bareControls), [], "a bare control");
  } finally {
    await app.close();
  }
});

for (const [width, height] of [
  [1440, 900],
  [834, 1194],
  [390, 844],
]) {
  test(`a file part at ${width}, in Dark and Light: files going, failed and up all fit, every floor of layout-lint held`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    const lint = lintChecks();
    const phone = width <= 600;
    try {
      for (const mode of ["ink", "paper"]) {
        const tag = `${width} ${mode}`;
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        const s = seed(app.hub, tag);
        await app.run(spy);
        await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
        await app.until(`${openGroups} && !!${li(s.receipts)}`, 20_000);
        await app.run(`${li(s.receipts)}.querySelector('.ar').click()`);
        await app.until(`!!${view(s.receipts)}?.querySelector('.akfu-drop')`, 15_000);
        const rc = part(s.receipts, "receipts");
        const long = `${"quarterly-expense-report-for-the-march-offsite-with-every-receipt-".repeat(2)}final.pdf`;
        await app.run(pickFiles(rc, [[long, "application/pdf", "%PDF long"], ["taxi.png", "image/png", PNG]]));
        await app.until(`${chips(rc)}.length === 2`, 15_000);
        await app.run(`window.__failNext = 1`);
        await app.run(pickFiles(rc, [["lost.pdf", "application/pdf", "%PDF lost"]]));
        await app.until(`!!${rc}.querySelector('.akfu-f[data-state="failed"]')`, 10_000);
        await app.run(`__hold()`);
        await app.run(pickFiles(rc, [["going.pdf", "application/pdf", "%PDF going"]]));
        await app.until(`!!${rc}.querySelector('.akfu-f[data-state="up"]')`, 10_000);
        await sleep(200);
        const wide = await app.run(`document.scrollingElement.scrollWidth - window.innerWidth`);
        assert.ok(wide <= 1, `${tag}: the page runs ${wide}px past the screen`);
        const past = await app.run(`(() => { const out = []; const box = ${rc}.getBoundingClientRect(); for (const e of ${rc}.querySelectorAll('.akfu, .akfu *')) { const b = e.getBoundingClientRect(); if (b.width && (b.right > box.right + 0.5 || b.left < box.left - 0.5)) out.push(e.className.baseVal ?? e.className); } return out; })()`);
        assert.deepEqual(past, [], `${tag}: nothing runs past the question`);
        const cut = await app.run(`(() => { const n = [...${rc}.querySelectorAll('.akfu-nm')].find((x) => x.textContent.startsWith('quarterly')); return n.scrollWidth > n.clientWidth && getComputedStyle(n).textOverflow === 'ellipsis'; })()`);
        assert.equal(cut, true, `${tag}: a long name ends in an ellipsis, on one line`);
        assert.deepEqual(await app.run(bareControls), [], `${tag}: a bare control`);
        const issues = [];
        for (const x of await app.run(lint.audit)) issues.push(x);
        const floors = await app.run(lint.floors(phone));
        for (const x of floors.issues) issues.push(x);
        for (const x of floors.taps.cut) issues.push({ rule: "touch-target-cut", detail: x.detail, within: x.within });
        const mine = issues.filter((x) => /akfu|akq|akb|akv/.test(J(x)));
        assert.deepEqual(mine, [], `${tag}: layout-lint`);
        if (phone) {
          const t = await app.run(`[...${rc}.querySelectorAll('.akfu-x, .akfu-r')].map((b) => { const r = b.getBoundingClientRect(); return Math.min(r.width, r.height); })`);
          assert.ok(t.length >= 4 && t.every((v) => v >= 44), `${tag}: every target thumb-sized: ${J(t)}`);
        }
        if (width === 834) {
          // An iPad to a finger: every target of the control thumb-sized too.
          await coarse(app, true);
          try {
            await app.until(`matchMedia('(pointer: coarse)').matches`, 5_000);
            const t = await app.run(`[...${rc}.querySelectorAll('.akfu-x, .akfu-r')].map((b) => { const r = b.getBoundingClientRect(); return Math.min(r.width, r.height); })`);
            assert.ok(t.length >= 4 && t.every((v) => v >= 44), `${tag} coarse: every target thumb-sized: ${J(t)}`);
            assert.ok((await app.run(`${rc}.querySelector('.akfu-drop').getBoundingClientRect().height`)) >= 72, `${tag} coarse: the drop target`);
          } finally {
            await coarse(app, false);
          }
        }
        // Ink and Paper alike: the tokens' own colours, never the browser's.
        const look = await app.run(`(() => { const f = ${rc}.querySelector('.akfu-f'); const d = ${rc}.querySelector('.akfu-drop'); return { chip: getComputedStyle(f).backgroundColor, drop: getComputedStyle(d).borderTopStyle, well: getComputedStyle(d).backgroundColor, on: getComputedStyle(d.closest('.akq-card')).backgroundColor, text: getComputedStyle(d).color }; })()`);
        assert.notEqual(look.chip, "rgba(0, 0, 0, 0)", `${tag}: a chip has its fill`);
        assert.ok(look.drop === "none" && look.well !== look.on && look.well !== "rgba(0, 0, 0, 0)", `${tag}: a well on its question's surface, never a box drawn round it: ${J(look)}`);
        await app.run(`__go()`);
        await app.until(`!${rc}.querySelector('.akfu-f[data-state="up"]')`, 15_000);
      }
    } finally {
      await app.close();
    }
  });
}

/** A file that failed in the foot: its chip is --panel on the bar's --control, and the bar's --step is --panel too, so
 *  the chip takes its own step back. Try again has a fill that stands off the chip's; Remove, hovered by a real mouse,
 *  does too (off a phone: a phone's page is a `mobile` one, where a finger never hovers; there the chip's own --step,
 *  which Remove's hover paints, is what holds it). Then Remove takes the failed file off, leaving the six. */
async function chipSteps(app, foot, tag, phone, left = 6, before = null) {
  await app.run(`window.__failNext = 1`);
  await app.run(pickFiles(foot, [["lost-room.pdf", "application/pdf", "%PDF lost room"]]));
  const failed = `${foot}.querySelector('.akfu-f[data-state="failed"]')`;
  await app.until(`!!${failed}?.querySelector('.akfu-r')`, 10_000);
  await app.run(`${failed}.scrollIntoView({ block: 'nearest' })`);
  await sleep(150);
  const m = await app.run(`(() => {
    const f = ${foot}; const c = ${failed}; const r = c.querySelector('.akfu-r'); const x = c.querySelector('.akfu-x'); const b = x.getBoundingClientRect();
    return { chip: getComputedStyle(c).backgroundColor, bar: getComputedStyle(f).backgroundColor, retry: getComputedStyle(r).backgroundColor,
      remove: getComputedStyle(x).backgroundColor, step: getComputedStyle(c).getPropertyValue('--step').trim(), barStep: getComputedStyle(f).getPropertyValue('--step').trim(),
      say: r.textContent.trim(), x: b.left + b.width / 2, y: b.top + b.height / 2 };
  })()`);
  assert.equal(m.say, "Try again", `${tag}: ${J(m)}`);
  assert.notEqual(m.chip, m.bar, `${tag}: the failed chip's fill stands off the bar's: ${J(m)}`);
  assert.notEqual(m.step, m.barStep, `${tag}: the chip takes its own --step, not the bar's: ${J(m)}`);
  assert.notEqual(m.retry, "rgba(0, 0, 0, 0)", `${tag}: Try again has a fill: ${J(m)}`);
  assert.notEqual(m.retry, m.chip, `${tag}: Try again's fill stands off its chip's: ${J(m)}`);
  assert.equal(m.remove, "rgba(0, 0, 0, 0)", `${tag}: Remove is bare until hovered: ${J(m)}`);
  if (!phone) await hoverRemove(app, failed, tag, m);
  if (before) await before(failed);
  await app.run(`${failed}.querySelector('.akfu-x').click()`);
  await app.until(`!${failed} && ${chips(foot)}.length === ${left}`, 10_000);
}

/** Remove in a failed chip, hovered by a real mouse: a fill of its own, off the chip's, the same step as Try again. */
async function hoverRemove(app, failed, tag, m) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: m.x, y: m.y, button: "none" });
  await sleep(120);
  const h = await app.run(`(() => { const x = ${failed}.querySelector('.akfu-x'); return { on: x.matches(':hover'), fill: getComputedStyle(x).backgroundColor }; })()`);
  try {
    assert.equal(h.on, true, `${tag}: the mouse is on Remove: ${J(h)}`);
    assert.notEqual(h.fill, "rgba(0, 0, 0, 0)", `${tag}: Remove hovered has a fill: ${J(h)}`);
    assert.notEqual(h.fill, m.chip, `${tag}: Remove hovered stands off its chip's fill: ${J({ ...h, chip: m.chip })}`);
    assert.equal(h.fill, m.retry, `${tag}: Remove hovered and Try again are the same step: ${J({ ...h, retry: m.retry })}`);
  } finally {
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 0, y: 0, button: "none" });
  }
}

/** With PILL_SHOTS set (a folder), a picture of what `sel` sits in (its card, 16px round it), for the visual audit. */
async function shot(app, sel, name) {
  const dir = process.env.PILL_SHOTS;
  if (!dir) return;
  const { mkdirSync, writeFileSync } = await import("node:fs");
  const r = await app.run(`(() => { const e = ${sel}; const c = e.closest('article.ask') ?? e; c.scrollIntoView({ block: 'center' }); const b = c.getBoundingClientRect(); return { x: Math.max(0, b.left - 16), y: Math.max(0, b.top - 16), width: Math.min(innerWidth, b.width + 32), height: Math.min(innerHeight, b.height + 32) }; })()`);
  const { data } = await app.send("Page.captureScreenshot", { format: "png", clip: { ...r, scale: 1 } });
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, `${name}.png`), Buffer.from(data, "base64"));
}

/** The same failed chip in an ask opened in a list (`.al .ask`), a card that is itself --control: its markup as drawn
 *  (the card's own chip, copied), set in a list's open ask in the thread (ask.css) and beside the thread (board9c.css).
 *  The chip's fill stands off the card's, it takes its own --step, and Try again and Remove hovered stand off the chip. */
async function listSteps(app, card, failed, tag, phone) {
  for (const where of ["in", "out"]) {
    const t = `${tag} .al .ask ${where}`;
    const m = await app.run(`(() => {
      const c = ${card}; const th = c.closest('.th');
      const ul = document.createElement('ul'); ul.className = 'fx-al';
      ul.style.cssText = 'display:block;flex:none;box-sizing:border-box;width:' + c.getBoundingClientRect().width + 'px;max-width:100%;margin:0;padding:0;list-style:none';
      const li = document.createElement('li'); li.className = 'al'; const a = document.createElement('article'); a.className = 'ask';
      const l = document.createElement('ul'); l.className = 'akfu-l'; l.append(${failed}.cloneNode(true)); a.append(l); li.append(a); ul.append(li);
      if (${J(where)} === 'in') c.after(ul); else th.before(ul);
      ul.scrollIntoView({ block: 'center' });
      const f = l.firstElementChild; const r = f.querySelector('.akfu-r'); const x = f.querySelector('.akfu-x'); const k = f.querySelector('.akfu-k, .akfu-th'); const b = x.getBoundingClientRect();
      return { inThread: !!ul.closest('.th'), card: getComputedStyle(a).backgroundColor, chip: getComputedStyle(f).backgroundColor, retry: getComputedStyle(r).backgroundColor,
        remove: getComputedStyle(x).backgroundColor, mark: getComputedStyle(k).backgroundColor, step: getComputedStyle(f).getPropertyValue('--step').trim(),
        cardStep: getComputedStyle(a).getPropertyValue('--step').trim(), x: b.left + b.width / 2, y: b.top + b.height / 2 };
    })()`);
    try {
      await shot(app, `document.querySelector('.fx-al .akfu-f')`, `al-${where}-${tag.replace(/\W+/g, "-")}`);
      assert.equal(m.inThread, where === "in", `${t}: where the list sits: ${J(m)}`);
      assert.notEqual(m.card, "rgba(0, 0, 0, 0)", `${t}: the open ask is a card of its own fill: ${J(m)}`);
      assert.notEqual(m.chip, m.card, `${t}: the failed chip's fill stands off the card's: ${J(m)}`);
      assert.notEqual(m.step, m.cardStep, `${t}: the chip takes its own --step, not the card's: ${J(m)}`);
      assert.notEqual(m.retry, "rgba(0, 0, 0, 0)", `${t}: Try again has a fill: ${J(m)}`);
      assert.notEqual(m.retry, m.chip, `${t}: Try again's fill stands off its chip's: ${J(m)}`);
      assert.notEqual(m.mark, m.chip, `${t}: a file's mark stands off its chip: ${J(m)}`);
      assert.equal(m.remove, "rgba(0, 0, 0, 0)", `${t}: Remove is bare until hovered: ${J(m)}`);
      if (!phone) await hoverRemove(app, `document.querySelector('.fx-al .akfu-f')`, t, m);
    } finally {
      await app.run(`document.querySelector('.fx-al')?.remove()`);
    }
  }
}

// An ask's card (`article.ask`, a --panel card whose --step is --control), in the thread: a file that failed there has a
// chip of --control, so the chip takes its own step and Try again and Remove hovered stand off it, in Dark and Light at
// each width; and the same chip in an ask opened in a list (`.al .ask`, a --control card) stands off that card.
for (const [width, height] of [
  [1440, 900],
  [834, 1194],
  [390, 844],
]) {
  test(`a file part on its card at ${width}, in Dark and Light: a failed chip's Try again and Remove stand off it`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    const phone = width <= 600;
    try {
      for (const mode of ["ink", "paper"]) {
        const tag = `card ${width} ${mode}`;
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        const s = seed(app.hub, tag);
        await app.run(spy);
        await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(s.thread)} } })`);
        const card = `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(`Upload the floor plan ${tag}`)})`;
        await app.until(`(() => { const c = ${card}; if (c) c.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.akfu-drop'); })()`, 20_000);
        const look = await app.run(`(() => { const c = ${card}; return { bg: getComputedStyle(c).backgroundColor, step: getComputedStyle(c).getPropertyValue('--step').trim(), al: !!c.closest('.al') }; })()`);
        assert.equal(look.al, false, `${tag}: the card stands in the thread, not in a list: ${J(look)}`);
        assert.notEqual(look.bg, "rgba(0, 0, 0, 0)", `${tag}: the card has its fill: ${J(look)}`);
        await chipSteps(app, card, tag, phone, 0, async (failed) => {
          await shot(app, failed, `card-${width}-${mode}`);
          await listSteps(app, card, failed, tag, phone);
        });
      }
    } finally {
      await app.close();
    }
  });
}
