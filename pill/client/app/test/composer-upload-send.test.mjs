// Send while a file still uploads (thread/uploadSend.ts, thread/UploadSend.tsx): no error, the composer empties at
// once and the message waits where it will land until its files are kept, then goes on its own.
// - without a page: the files' progress as one (bytes weighed, or a count); the words with each loading chip as the
//   file kept; messages from one draft go in the order sent, one waiting behind another; a failed file puts its message
//   in error, Retry sends only that file again and then the message; Cancel stops what still uploads; Edit gives the
//   message back with its uploads still going, never started over;
// - in the app: a bubble at the thread's end while its file uploads (the composer empty, nothing said wrong), sent once
//   kept; a message sent behind it waits and goes after it; Edit puts the words and the loading chip back in the
//   composer without uploading again; Cancel stops the upload and gives the focus back; a refused upload shows
//   Retry / Edit / Cancel, and Retry uploads only the refused file again; leaving the thread and coming back keeps it;
//   a new discussion's first message waits in the strip over the composer and opens its thread only if the member is
//   still there; a queued one waits in the strip as Next turn; no live region in the words or the thread's foot; 44px
//   actions under a finger, no sideways scroll on a phone; no motion with reduced motion.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { openAppWithRoom as openApp } from "./browser.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ------------------------------------------------------------------------------------------------------ no page

/** Uploads as the test says: each held until `finish(name, ok)`, its progress told by `progress(name, sent)`. */
function fakeUploads() {
  const held = new Map();
  const calls = [];
  globalThis.__fakeUpload = (_send, file, name, _mime, opts) => {
    calls.push(name);
    return new Promise((ok, fail) => {
      held.set(name, { ok, fail, opts, file });
    });
  };
  return {
    calls,
    progress: (name, sent) => held.get(name).opts.onProgress?.(sent),
    finish(name, kept = true) {
      const h = held.get(name);
      held.delete(name);
      if (kept) h.ok({ id: `att_${name.replace(/\W/g, "").toUpperCase().padEnd(26, "0").slice(0, 26)}`, name, mime: h.file.type });
      else h.fail(new Error(`Couldn't upload ${name}`));
    },
    stopped: (name) => held.get(name)?.opts.stopped?.() ?? null,
  };
}

const STUBS = {
  "../sync": "const lineTakesBytes = () => false, mayCrossRelay = () => false, isSlowRelay = () => false, send = () => ({ answer: Promise.resolve({ ok: true }) });",
  "../files/stream": "const directUpload = () => ({ origin: null, ticket: async () => null }), hubPipelinesUploads = () => false, relayFragment = () => 0;",
  "../attach/format": "const plainReason = (r, f) => (typeof r === 'string' && r ? r : f);",
  "../attach/transfer":
    "class UploadStopped extends Error { constructor(n) { super(`Stopped ${n}`); this.name = 'UploadStopped'; } } const DIRECT_UPLOAD_MIN = 1048576; const inTurn = (f) => f(); const pieceBytes = () => 1000; const uploadFile = (...a) => globalThis.__fakeUpload(...a);",
  "../shell/unsaved": "const holdReload = () => { globalThis.__holds = (globalThis.__holds ?? 0) + 1; return () => void globalThis.__holds--; };",
  "../shell/Announcer": "const announce = (t) => void (globalThis.__said ??= []).push(t);",
};
const tick = () => new Promise((r) => setTimeout(r, 0));
const bytes = (n) => new Uint8Array(n);

test("the files' progress as one, and the words with each loading chip as its kept file", async () => {
  const fake = fakeUploads();
  const U = await load("thread/uploadSend", STUBS);
  const big = new U.UploadHandle(new File([bytes(3000)], "film.mov", { type: "video/quicktime" }));
  const small = new U.UploadHandle(new File([bytes(1000)], "notes.pdf", { type: "application/pdf" }));
  await tick();
  assert.deepEqual(U.progressOf([small]), { indeterminate: true, done: 0, files: 1 }, "one sent whole: no measure");
  assert.deepEqual(U.progressOf([big, small]), { pct: 0, files: 2 }, "one going in pieces: measured from its first");
  fake.progress("film.mov", 1500);
  assert.equal(big.pct(), 50);
  assert.deepEqual(U.progressOf([big, small]), { pct: 37, files: 2 }, "weighed by bytes: 1500 of 4000");
  fake.finish("notes.pdf");
  await tick();
  assert.deepEqual(U.progressOf([big, small]), { pct: 62, files: 2 }, "a file kept counts whole");
  const M = await load("thread/composerModel");
  const value = ["see ", { ...M.attChip(big.id, "film.mov", "video/quicktime"), status: "pending" }, " and ", { ...M.attChip(small.id, "notes.pdf", "application/pdf"), status: "pending" }];
  assert.equal(U.resolvedValue(value, [big, small]), null, "one still on its way");
  fake.finish("film.mov");
  await tick();
  const v = U.resolvedValue(value, [big, small]);
  const s = M.serialize(v);
  assert.match(s.text, /^see \[\[pill:att:att_FILMMOV0+:film\.mov\]\] and \[\[pill:att:att_NOTESPDF0+:notes\.pdf\]\]$/, s.text);
  assert.equal(s.attachments.length, 2);
  assert.equal(s.pending, false);
  // A pasted picture that came to nothing is left out, with nothing said.
  const ghost = new U.UploadHandle(Promise.resolve(null));
  await tick();
  assert.equal(ghost.state(), "cancelled");
  assert.equal(ghost.empty, true);
  assert.deepEqual(M.serialize(U.resolvedValue(["hi ", { ...M.attChip(ghost.id, "pasted-image.png"), status: "pending" }], [ghost])).text, "hi ");
});

test("a picture going up has a thumbnail of its own; a CAD drawing typed as a picture has none", async () => {
  fakeUploads();
  const U = await load("thread/uploadSend", STUBS);
  const thumb = (name, type) => {
    const h = new U.UploadHandle(new File([bytes(10)], name, { type }));
    const url = h.thumb();
    h.release();
    return !!url;
  };
  assert.equal(thumb("shot.png", "image/png"), true);
  for (const [name, type] of [["Site.dxf", "image/vnd.dxf"], ["Site.dwg", "image/x-dwg"], ["Site", "image/dwg"]]) assert.equal(thumb(name, type), false, type);
});

test("messages from one draft go in the order sent; a failed file is sent again alone; Cancel and Edit", async () => {
  const fake = fakeUploads();
  const U = await load("thread/uploadSend", STUBS);
  const M = await load("thread/composerModel");
  const sent = [];
  const dispatch = (label) => async (text, inline) => (sent.push({ label, text, attachments: inline.attachments ?? [] }), null);
  const base = { thread: "thr_X", key: "thr_X", placement: "bubble", how: "send", cites: [], notes: [], refs: [], tagPicks: [], dictated: false, brief: null, about: null, carriesMore: false };
  const chip = (h, name) => ({ ...M.attChip(h.id, name, "image/png"), status: "pending" });

  step("A waits on a large file, B on a small one: B waits behind A");
  const a = new U.UploadHandle(new File([bytes(5000)], "a.png", { type: "image/png" }));
  const b = new U.UploadHandle(new File([bytes(10)], "b.png", { type: "image/png" }));
  const A = U.sendWhenUploaded({ ...base, value: ["first ", chip(a, "a.png")], handles: [a], dispatch: dispatch("A") });
  const B = U.sendWhenUploaded({ ...base, value: ["second ", chip(b, "b.png")], handles: [b], dispatch: dispatch("B") });
  assert.equal(a.owner, "outgoing");
  assert.ok(globalThis.__holds >= 2, "a reload waits while they wait");
  fake.finish("b.png");
  await tick();
  await tick();
  assert.deepEqual(sent, [], "B's file kept, but A is still on its way");
  assert.equal(B.phase(), "uploading");
  assert.equal(U.waitsBehind("thr_X"), true, "a message sent now waits behind them");
  fake.finish("a.png");
  for (let i = 0; i < 5; i++) await tick();
  assert.deepEqual(sent.map((s) => s.label), ["A", "B"]);
  assert.match(sent[0].text, /^first \[\[pill:att:att_APNG0+:a\.png\]\]$/);
  assert.equal(sent[1].attachments.length, 1);
  assert.equal(U.outgoing().length, 0);
  assert.equal(globalThis.__holds, 0, "every hold let go");
  assert.ok(globalThis.__said.includes("Sent"));

  step("a failed file: its message in error, kept whole; Retry sends only that one again, then the message");
  sent.length = 0;
  fake.calls.length = 0;
  const ok = new U.UploadHandle(new File([bytes(10)], "ok.png", { type: "image/png" }));
  const bad = new U.UploadHandle(new File([bytes(10)], "bad.png", { type: "image/png" }));
  const C = U.sendWhenUploaded({ ...base, value: ["two ", chip(ok, "ok.png"), " ", chip(bad, "bad.png")], handles: [ok, bad], dispatch: dispatch("C") });
  fake.finish("ok.png");
  fake.finish("bad.png", false);
  for (let i = 0; i < 3; i++) await tick();
  assert.equal(C.phase(), "error");
  assert.equal(C.error(), "Couldn't upload bad.png");
  assert.equal(C.sendFailed(), false);
  assert.ok(globalThis.__said.includes("Upload failed"));
  assert.deepEqual(sent, []);
  fake.calls.length = 0;
  U.retryOutgoing(C.id);
  await tick();
  assert.deepEqual(fake.calls, ["bad.png"], "only the failed file goes up again");
  assert.equal(C.phase(), "uploading");
  fake.finish("bad.png");
  for (let i = 0; i < 5; i++) await tick();
  assert.deepEqual(sent.map((s) => [s.label, s.attachments.length]), [["C", 2]]);

  step("refused at the hub's send: error; Retry sends it again with nothing uploaded again");
  sent.length = 0;
  let refuse = true;
  const r = new U.UploadHandle(new File([bytes(10)], "r.png", { type: "image/png" }));
  const R = U.sendWhenUploaded({ ...base, value: [chip(r, "r.png")], handles: [r], dispatch: async (text, inline) => (refuse ? "That thread is gone" : (sent.push({ label: "R", text, attachments: inline.attachments }), null)) });
  fake.finish("r.png");
  for (let i = 0; i < 5; i++) await tick();
  assert.equal(R.phase(), "error");
  assert.equal(R.sendFailed(), true);
  assert.equal(R.error(), "That thread is gone");
  refuse = false;
  fake.calls.length = 0;
  U.retryOutgoing(R.id);
  for (let i = 0; i < 5; i++) await tick();
  assert.deepEqual(fake.calls, []);
  assert.deepEqual(sent.map((s) => s.label), ["R"]);

  step("Cancel: what still uploads stops, its bytes are let go, the message is gone");
  const c = new U.UploadHandle(new File([bytes(10)], "c.png", { type: "image/png" }));
  const Cx = U.sendWhenUploaded({ ...base, value: [chip(c, "c.png")], handles: [c], dispatch: dispatch("Cx") });
  assert.equal(fake.stopped("c.png"), false);
  assert.ok(U.localFiles.has(c.id));
  U.cancelOutgoing(Cx.id);
  assert.equal(fake.stopped("c.png"), true, "its next piece is never sent");
  assert.equal(c.state(), "cancelled");
  assert.equal(U.localFiles.has(c.id), false);
  assert.equal(U.outgoing().length, 0);
  assert.ok(globalThis.__said.includes("Send cancelled"));

  step("Edit: given back to its draft, a kept file as its chip, one still going as its loading chip, never started over; each the message's until the field claims it");
  const done = new U.UploadHandle(new File([bytes(10)], "done.png", { type: "image/png" }));
  const going = new U.UploadHandle(new File([bytes(10)], "going.png", { type: "image/png" }));
  const E = U.sendWhenUploaded({ ...base, value: ["look ", chip(done, "done.png"), " ", chip(going, "going.png")], handles: [done, going], cites: [{ id: "c1", excerpt: "x", comment: "" }], tagPicks: ["k"], dictated: true, dispatch: dispatch("E") });
  fake.finish("done.png");
  await tick();
  fake.calls.length = 0;
  U.editOutgoing(E.id);
  const g = U.editBackFor("thr_X");
  assert.ok(g);
  assert.equal(U.outgoing().length, 0);
  assert.equal(going.owner, "outgoing", "the message's until a field claims it");
  assert.deepEqual(g.handles.map((h) => h.id), [done.id, going.id], "the kept file's upload goes back too, so the field lets its bytes go");
  assert.deepEqual(g.value.filter((s) => typeof s === "object").map((s) => [s.value.slice(0, 4), s.status ?? null]), [["att_", null], [going.id.slice(0, 4), "pending"]]);
  assert.deepEqual([g.cites.length, g.tagPicks, g.dictated], [1, ["k"], true]);
  assert.deepEqual(fake.calls, [], "nothing uploaded again");
  U.takeEditBack("thr_X");
  assert.equal(U.editBackFor("thr_X"), null);
  fake.finish("going.png");
  await tick();
  assert.deepEqual(sent.filter((s) => s.label === "E"), [], "an edited message is never sent by itself");
});

test("what draws a message next is let in the same beat its bubble goes: no task between them; failed, as it fails", async () => {
  const fake = fakeUploads();
  const U = await load("thread/uploadSend", STUBS);
  const M = await load("thread/composerModel");
  const base = { thread: "thr_G", key: "thr_G", placement: "bubble", how: "send", cites: [], notes: [], refs: [], tagPicks: [], dictated: false, brief: null, about: null, carriesMore: false };
  for (const why of [null, "That thread is gone"]) {
    const h = new U.UploadHandle(new File([bytes(10)], "g.png", { type: "image/png" }));
    const seen = [];
    const look = () => seen.push([U.outgoing().length, U.outgoing()[0]?.phase() ?? null]);
    const item = U.sendWhenUploaded({
      ...base,
      value: ["go ", { ...M.attChip(h.id, "g.png", "image/png"), status: "pending" }],
      handles: [h],
      // Read in a microtask of the run's own: anything a later task did would not be in yet.
      dispatch: async (_text, _inline, gone) => (gone(() => queueMicrotask(look)), look(), why),
    });
    fake.finish("g.png");
    for (let i = 0; i < 5; i++) await tick();
    assert.deepEqual(seen, [[1, "sending"], why ? [1, "error"] : [0, null]], String(why));
    if (why) U.cancelOutgoing(item.id);
  }
});

// ---------------------------------------------------------------------------------------------------------- the app

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const spy = `(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`;
/** Every upload's answer held until `releaseUp(name, ok)`: then the hub's own (kept), or a refusal. */
const gate = `(() => { const p = __pill.the(); if (p.__gated) return true; p.__gated = p.send; const o = p.send.bind(p); window.__held = []; window.__ups = []; p.send = (n, a, x) => { if (n !== 'attachment.upload') return o(n, a, x); window.__ups.push(a.name); let res; const answer = new Promise((r) => (res = r)); window.__held.push({ name: a.name, go: (ok) => (ok ? o(n, a, x).answer.then(res) : res({ ok: false, reason: 'The hub could not keep it' })) }); return { id: 'held', answer }; }; return true; })()`;
const releaseUp = (name, ok = true) => `(() => { const i = window.__held.findIndex((h) => h.name === ${J(name)}); if (i < 0) return false; const [h] = window.__held.splice(i, 1); h.go(${ok}); return true; })()`;
const ungate = `(() => { const p = __pill.the(); for (const h of window.__held ?? []) h.go(true); window.__held = []; if (p.__gated) (p.send = p.__gated, delete p.__gated); return true; })()`;
const sends = `window.__sent.filter(([n]) => ['thread.send', 'thread.steer', 'thread.send_attached'].includes(n)).map(([n, a]) => ({ n, text: String(a.text ?? ''), attachments: a.attachments ?? [], steer: !!a.steer }))`;
const setMsg = (v) => `(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(v)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); const r = document.createRange(); r.selectNodeContents(t); r.collapse(false); const s = getSelection(); s.removeAllRanges(); s.addRange(r); return true; })()`;
const msg = `document.querySelector('#msg').value`;
const why = `document.querySelector('.comp .why')?.textContent ?? ''`;
const said = `document.querySelector('[data-announcer=polite]')?.textContent ?? ''`;
const PNG = [137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13];
/** A file pasted into the words, as a screenshot is. */
const paste = (name, mime = "image/png", size = 0) =>
  `(() => { const t = document.querySelector('#msg'); t.focus(); const d = new DataTransfer(); d.items.add(new File([${size ? `new Uint8Array(${size})` : `new Uint8Array(${J(PNG)})`}], ${J(name)}, { type: ${J(mime)} })); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`;
const submit = `(document.querySelector('form.comp:not([data-parked] *)').requestSubmit(), true)`;
const bubble = `document.querySelector('.th .msgs .me-up')`;
const liveInside = `document.querySelectorAll(':is(#msg, .th-foot) :is([aria-live]:not([aria-live=off]), [role=status], [role=alert], [role=log], output)').length`;
const pendingChip = `document.querySelector('#msg .ich[data-pending]')`;

async function home(app) {
  const threads = rows(app.hub, "thread").filter((t) => !t.origin?.hidden && t.state !== "archived" && !t.parent);
  const t = threads.find((x) => !x.project) ?? threads[0];
  await app.run(`__pill.go({ project: ${J(t.project ?? null)}, screen: { kind: "thread", id: ${J(t.id)} } })`);
  await app.until(`!!document.querySelector('.th #msg')`, 20_000);
  await app.until(`!document.querySelector('.th .live')`, 30_000).catch(() => {});
  return t;
}

test("in a thread: sent at once as a bubble while its file uploads; behind it, Edit, Cancel, Retry", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const t = await home(app);
    await app.run(spy);
    await app.run(gate);

    step("Send while a picture uploads: no error, the composer empty at once, the bubble at the thread's end");
    await app.run(setMsg("see this"));
    await app.run(paste("shot.png"));
    await app.until(`${pendingChip} && window.__ups.length === 1`, 10_000);
    await app.run(submit);
    await app.until(`!!${bubble}`, 5_000);
    assert.equal(await app.run(why), "", "nothing said wrong");
    assert.equal(await app.run(msg), "", "the composer emptied at once");
    assert.equal(await app.run(`document.querySelectorAll('#msg [data-token-type=att]').length`), 0);
    const b1 = await app.run(`(() => { const b = ${bubble}; return { words: b.querySelector('.utx')?.textContent.trim(), chip: b.querySelector('.up-ch .echt')?.textContent, spin: !!b.querySelector('.up-ch .icsp'), st: b.querySelector('.me-up-st').textContent.trim(), acts: [...b.querySelectorAll('.me-up-act button')].map((x) => x.textContent.trim() || x.getAttribute('aria-label')), last: b === document.querySelector('.th .msgs').lastElementChild || !b.nextElementSibling?.matches('.me') }; })()`);
    assert.deepEqual(b1, { words: "see this", chip: "shot.png", spin: true, st: "Uploading", acts: ["Edit", "Cancel send"], last: true }, J(b1));
    assert.deepEqual(await app.run(sends), [], "nothing sent while it uploads");
    assert.equal(await app.run(liveInside), 0, "no live region in the words or the thread's foot");

    step("a message sent behind it waits, drawn after it; both go in order once the picture is kept");
    await app.run(setMsg("more"));
    await app.run(submit);
    await app.until(`document.querySelectorAll('.th .msgs .me-up').length === 2`, 5_000);
    assert.equal(await app.run(`document.querySelectorAll('.th .msgs .me-up')[1].querySelector('.me-up-st').textContent.trim()`), "Waiting");
    assert.deepEqual(await app.run(sends), []);
    await app.run(releaseUp("shot.png"));
    const two = await app.until(`(() => { const s = ${sends}; return s.length === 2 ? s : false; })()`, 15_000);
    assert.equal(two[0].n, "thread.send_attached");
    assert.match(two[0].text, /^see this ?\[\[pill:att:att_[0-9A-Z]{26}:shot\.png\]\]$/, J(two));
    assert.equal(two[0].attachments.length, 1);
    assert.ok(two[0].text.includes(two[0].attachments[0]));
    assert.equal(two[1].text, "more", "after it");
    await app.until(`!${bubble}`, 10_000);
    await app.until(`[...document.querySelectorAll('.th .msgs .me')].some((m) => m.textContent.includes('see this'))`, 15_000);
    assert.equal(await app.run(`window.__ups.length`), 1, "uploaded once");

    step("Edit while it uploads: the words and the loading chip back in the composer, its upload going on, never again");
    await app.run(`(window.__sent.length = 0, window.__ups.length = 0, true)`);
    await app.run(setMsg("edit me"));
    await app.run(paste("edit.png"));
    await app.until(`${pendingChip} && window.__ups.length === 1`, 10_000);
    await app.run(submit);
    await app.until(`!!${bubble}`, 5_000);
    await app.run(setMsg(""));
    await app.run(`(${bubble}.querySelector('.me-up-b').click(), true)`);
    await app.until(`!${bubble} && !!${pendingChip}`, 5_000);
    assert.match(await app.run(`document.querySelector('#msg').textContent`), /edit me/);
    assert.equal(await app.run(`document.activeElement?.closest('#msg') ? true : document.activeElement?.id === 'msg'`), true, "the words have the focus");
    await app.run(releaseUp("edit.png"));
    await app.until(`!${pendingChip} && /\\[\\[pill:att:att_[0-9A-Z]{26}:edit\\.png\\]\\]/.test(${msg})`, 10_000);
    assert.equal(await app.run(`window.__ups.length`), 1, "the upload was not started again");
    assert.deepEqual(await app.run(sends), [], "an edited message is not sent by itself");

    step("Cancel: the upload stops, the bubble goes, the focus is back in the words");
    await app.run(setMsg(""));
    await app.run(`(window.__ups.length = 0, true)`);
    await app.run(paste("gone.png"));
    await app.until(`${pendingChip} && window.__ups.length === 1`, 10_000);
    await app.run(submit);
    await app.until(`!!${bubble}`, 5_000);
    await app.run(`(${bubble}.querySelector('.me-up-x').focus(), ${bubble}.querySelector('.me-up-x').click(), true)`);
    await app.until(`!${bubble}`, 5_000);
    await app.until(`${said} === 'Send cancelled'`, 3_000);
    assert.equal(await app.run(`document.activeElement?.id === 'msg' || !!document.activeElement?.closest('#msg')`), true);
    await app.run(releaseUp("gone.png"));
    await sleep(500);
    assert.deepEqual(await app.run(sends), [], "never sent");

    step("refused: the bubble says so with Retry, Edit and Cancel; Retry uploads only that file again, then sends");
    await app.run(`(window.__ups.length = 0, true)`);
    await app.run(setMsg("two files"));
    await app.run(paste("fine.png"));
    await app.run(paste("refused.pdf", "application/pdf"));
    await app.until(`window.__ups.length === 2`, 10_000);
    await app.run(submit);
    await app.until(`!!${bubble}`, 5_000);
    assert.match(await app.run(`${bubble}.querySelector('.me-up-st').textContent.trim()`), /^Uploading\s*[12] of 2$/);
    await app.run(releaseUp("fine.png"));
    await app.run(releaseUp("refused.pdf", false));
    await app.until(`${bubble}?.dataset.phase === 'error'`, 10_000);
    const failed = await app.run(`(() => { const b = ${bubble}; return { st: b.querySelector('.me-up-st').textContent.trim(), fail: !!b.querySelector('.me-up-st .up-fail'), acts: [...b.querySelectorAll('.me-up-act button')].map((x) => x.textContent.trim() || x.getAttribute('aria-label')) }; })()`);
    assert.deepEqual(failed, { st: "The hub could not keep it", fail: true, acts: ["Retry", "Edit", "Cancel send"] }, J(failed));
    await app.run(`(${bubble}.querySelector('.me-up-retry').focus(), ${bubble}.querySelector('.me-up-retry').click(), true)`);
    await app.until(`window.__ups.length === 3`, 5_000);
    await app.until(`document.activeElement?.matches('.me-up-b') && !!document.activeElement.closest('.me-up')`, 3_000);
    assert.deepEqual(await app.run(`[...${bubble}.querySelectorAll('.me-up-act button')].map((x) => x.textContent.trim() || x.getAttribute('aria-label'))`), ["Edit", "Cancel send"], "Retry gone, the focus on Edit");
    assert.equal(await app.run(`window.__ups[2]`), "refused.pdf", "only the refused file again");
    await app.run(releaseUp("refused.pdf"));
    const retried = await app.until(`(() => { const s = ${sends}.filter((x) => x.text.startsWith('two files')); return s.length ? s : false; })()`, 15_000);
    assert.equal(retried[0].attachments.length, 2, J(retried));
    await app.until(`!${bubble}`, 10_000);

    step("a file kept before Send and one still going: both drawn with their pictures; sent, the focus back in the words");
    await app.run(`(window.__sent.length = 0, window.__ups.length = 0, true)`);
    await app.run(setMsg("both"));
    await app.run(paste("early.png"));
    await app.until(`window.__ups.length === 1`, 10_000);
    await app.run(releaseUp("early.png"));
    await app.until(`!${pendingChip} && /early\.png/.test(${msg})`, 10_000);
    await app.run(paste("late.png"));
    await app.until(`${pendingChip} && window.__ups.length === 2`, 10_000);
    await app.run(submit);
    await app.until(`!!${bubble}`, 5_000);
    const pics = await app.run(`[...${bubble}.querySelectorAll('.up-ch')].map((c) => [c.querySelector('.echt')?.textContent, !!c.querySelector('img.icth')?.getAttribute('src'), c.dataset.state])`);
    assert.deepEqual(pics, [["early.png", true, "done"], ["late.png", true, "uploading"]], J(pics));
    await app.run(`(${bubble}.querySelector('.me-up-b').focus(), true)`);
    await app.run(releaseUp("late.png"));
    await app.until(`${sends}.some((s) => s.text.startsWith('both') && s.attachments.length === 2)`, 15_000);
    await app.until(`!${bubble}`, 10_000);
    await app.until(`document.activeElement?.id === 'msg' || !!document.activeElement?.closest('#msg')`, 3_000);

    step("left and come back while it uploads: the bubble is still there, and it goes");
    const other = rows(app.hub, "thread").find((x) => x.id !== t.id && !x.origin?.hidden && x.state !== "archived" && !x.parent);
    await app.run(`(window.__sent.length = 0, true)`);
    await app.run(setMsg("away"));
    await app.run(paste("away.png"));
    await app.until(`!!${pendingChip}`, 10_000);
    await app.run(submit);
    await app.until(`!!${bubble}`, 5_000);
    await app.run(`__pill.go({ project: ${J(other.project ?? null)}, screen: { kind: "thread", id: ${J(other.id)} } })`);
    await app.until(`!${bubble}`, 10_000);
    await app.run(`__pill.go({ project: ${J(t.project ?? null)}, screen: { kind: "thread", id: ${J(t.id)} } })`);
    await app.until(`!!${bubble}`, 10_000);
    await app.run(releaseUp("away.png"));
    await app.until(`${sends}.some((s) => s.text.startsWith('away'))`, 15_000);
    await app.until(`!${bubble}`, 10_000);

    step("Review 2 N3: a loading chip taken off stops its upload at its next piece, and nothing is said");
    await app.run(ungate);
    await app.run(setMsg(""));
    // Each piece of a large file answered by "the hub" after a while (no direct upload ticket: over the line), counted.
    await app.run(`(() => { const p = __pill.the(); p.__beforeFake = p.send; p.__beforeRead = p.read; const o = p.send.bind(p); const r = p.read.bind(p); window.__pieces = []; p.read = (n, a) => (n === 'files.upload_ticket' ? Promise.reject(new Error('no ticket')) : r(n, a)); p.send = (n, a, x) => { if (n === 'attachment.upload' && a.upload_id) { window.__pieces.push({ offset: a.offset, done: a.done }); return { answer: new Promise((res) => setTimeout(() => res(a.done ? { ok: true, output: { id: 'att_fake', name: 'film.mov', mime: 'video/quicktime' } } : { ok: true, output: { kind: 'done' } }), 400)) }; } return o(n, a, x); }; return true; })()`);
    await app.run(paste("film.mov", "video/quicktime", 40 * 1024 * 1024));
    await app.until(`!!${pendingChip} && window.__pieces.length >= 1`, 15_000);
    await app.run(`(document.querySelector('#msg .ich[data-pending] [aria-label^="Remove"]').click(), true)`);
    await app.until(`!${pendingChip}`, 3_000);
    const at = await app.run(`window.__pieces.length`);
    await sleep(2000);
    const stopped = await app.run(`({ pieces: window.__pieces.length, done: window.__pieces.some((x) => x.done), chips: document.querySelectorAll('#msg .ich[data-token-type=att]').length, why: ${why} })`);
    assert.ok(stopped.pieces <= at + 1, `at most the piece already on its way: ${J({ at, ...stopped })}`);
    assert.equal(stopped.done, false, "never finished");
    assert.equal(stopped.chips, 0);
    assert.ok(!/film\.mov|Stopped/.test(stopped.why), `nothing said for an upload taken off: ${J(stopped.why)}`);
    await app.run(`(() => { const p = __pill.the(); p.send = p.__beforeFake; p.read = p.__beforeRead; delete p.__beforeFake; delete p.__beforeRead; return true; })()`);

    step("Review 2 N1: a file kept after Edit but before its composer took the words back: its chip, never stopped or stuck");
    await app.run(gate);
    await app.run(`(window.__sent.length = 0, window.__ups.length = 0, true)`);
    await app.run(setMsg("late claim"));
    await app.run(paste("late-claim.png"));
    await app.until(`${pendingChip} && window.__ups.length === 1`, 10_000);
    await app.run(submit);
    await app.until(`!!${bubble}`, 5_000);
    // Edit pressed in the thread while no composer of it shows (its words wait for one): the thread left first, then
    // Edit, as the thread's bubble would press it (the store's own, for tests: nothing of the thread is on screen).
    const lateId = await app.run(`__pillUploadSend.items().find((i) => i.thread === ${J(t.id)})?.id ?? null`);
    assert.ok(lateId, "waiting in the store");
    await app.run(`__pill.go({ project: ${J(other.project ?? null)}, screen: { kind: "thread", id: ${J(other.id)} } })`);
    await app.until(`!${bubble} && __pillRoute.place().screen?.id === ${J(other.id)}`, 10_000);
    assert.equal(await app.run(`__pillUploadSend.editOutgoing(${J(lateId)}, ${J(t.id)})`), t.id, "back to the thread's draft, unclaimed");
    assert.equal(await app.run(`__pillUploadSend.items().length`), 0);
    await app.run(releaseUp("late-claim.png"));
    await sleep(500);
    await app.run(`__pill.go({ project: ${J(t.project ?? null)}, screen: { kind: "thread", id: ${J(t.id)} } })`);
    await app.until(`!!document.querySelector('.th #msg') && /late claim/.test(document.querySelector('#msg').textContent)`, 10_000);
    await app.until(`!${pendingChip} && /\\[\\[pill:att:att_[0-9A-Z]{26}:late-claim\\.png\\]\\]/.test(${msg})`, 10_000);
    assert.equal(await app.run(`!!${bubble}`), false, "edited back, not waiting");
    assert.equal(await app.run(`window.__ups.length`), 1, "the upload was not started again");
    await app.run(submit);
    await app.until(`${sends}.some((s) => s.text.startsWith('late claim') && s.attachments.length === 1)`, 15_000);
  } finally {
    await app.close();
  }
});

test("sent once its file is kept: its bubble gives way to the sent one with nothing between them, never neither, never both", async (t) => {
  // Room for its turn to start: behind the demo's own turns it waits for a slot, the queue's to show (`SlotWait`).
  const app = await openApp({ signal: t.signal });
  try {
    const id = await app.run(`__pill.the().newId("thr_")`);
    assert.equal((await app.run(`__pill.the().send("thread.create", { id: ${J(id)}, project: null, title: "Upload hand-off", model: "Sonnet 5.5", harness: "claude-code" }).answer`)).ok, true);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await app.until(`!!document.querySelector('.th #msg') && !!__pill.the().row('thread', ${J(id)})`, 20_000);
    await app.run(gate);
    await app.run(setMsg("hand this over"));
    await app.run(paste("hand.png"));
    await app.until(`${pendingChip} && window.__ups.length === 1`, 10_000);
    await app.run(submit);
    await app.until(`!!${bubble}`, 5_000);
    // Read after every change to the thread, before the page can paint it: a gap of one flush is seen for sure.
    await app.run(`(() => {
      const w = (window.__hand = { looks: 0, none: 0, most: 0, seen: [], rows: [] });
      const look = () => {
        const mes = [...document.querySelectorAll('.th article.me')].filter((e) => e.textContent.includes('hand this over'));
        const strip = [...document.querySelectorAll('.qs .qt')].filter((e) => e.textContent.includes('hand this over')).length;
        w.looks++;
        if (!mes.length) w.none++;
        w.most = Math.max(w.most, mes.length + strip);
        const as = mes.map((e) => (e.matches('.me-up') ? 'upload' : e.hasAttribute('data-pending') ? 'sent' : 'copy')).join('+') + (strip ? '+strip' : '');
        if (w.seen.at(-1) === as) return;
        w.seen.push(as);
        // What the row said as each came, for a failure's message.
        const r = __pill.the().row('thread', location.hash.split('/t/')[1]?.split(/[/?]/)[0]);
        w.rows.push([as, Math.round(performance.now()), r?.state, r?.turn_message ?? null, (r?.queued ?? []).map((q) => [q.id, !!q.local])]);
      };
      look();
      new MutationObserver(look).observe(document.body, { childList: true, subtree: true });
      return true;
    })()`);
    await app.run(releaseUp("hand.png"));
    await app.until(`[...document.querySelectorAll('.th article.me:not(.me-snt)')].some((e) => e.textContent.includes('hand this over'))`, 60_000);
    const w = await app.run(`window.__hand`);
    console.log(`upload hand-off: ${J(w)}`);
    assert.equal(w.none, 0, `never neither: ${J(w)}`);
    assert.equal(w.most, 1, `never both: ${J(w)}`);
    assert.equal(w.seen[0], "upload", J(w));
    assert.equal(w.seen.at(-1), "copy", J(w));
  } finally {
    await app.run(ungate).catch(() => {});
    await app.close();
  }
});

test("a new discussion's first message waits in the strip; opens its thread only while the member is still there", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('#msg')`, 20_000);
    await app.run(spy);
    await app.run(gate);

    step("sent while its file uploads: the strip over the composer, the screen stays");
    await app.run(setMsg("start with this"));
    await app.run(paste("brief.png"));
    await app.until(`!!${pendingChip}`, 10_000);
    await app.run(submit);
    await app.until(`!!document.querySelector('.cmp > .cmp-up .cmp-up-i')`, 5_000);
    const strip = await app.run(`(() => { const s = document.querySelector('.cmp-up .cmp-up-i'); return { tx: s.querySelector('.cmp-up-tx')?.textContent, chip: s.querySelector('.up-ch .echt')?.textContent, st: s.querySelector('.me-up-st').textContent.trim(), tag: !!s.querySelector('.cmp-up-tag') }; })()`);
    assert.deepEqual(strip, { tx: "start with this", chip: "brief.png", st: "Uploading", tag: false }, J(strip));
    assert.equal(await app.run(msg), "");
    assert.equal(await app.run(`__pillRoute.place().screen?.kind ?? location.hash`), "new");
    assert.equal(await app.run(`window.__sent.filter(([n]) => n === 'thread.create').length`), 0, "no thread made before its files are kept");

    step("a second message from the new discussion: waits behind the first, in the strip, for the same thread");
    await app.run(setMsg("and one more thing"));
    await app.run(submit);
    await app.until(`document.querySelectorAll('.cmp-up .cmp-up-i').length === 2`, 5_000);
    assert.equal(await app.run(msg), "");
    assert.equal(await app.run(`window.__sent.filter(([n]) => n === 'thread.create').length`), 0);

    step("kept while the member is still there: one thread made, both sent into it in order, opened once");
    await app.run(releaseUp("brief.png"));
    const both = await app.until(`(() => { const s = window.__sent.filter(([n]) => n === 'thread.send_attached'); return s.length === 2 ? s.map(([, a]) => a) : false; })()`, 15_000);
    const made = both[0];
    assert.match(made.text, /^start with this ?\[\[pill:att:att_[0-9A-Z]{26}:brief\.png\]\]$/);
    assert.equal(both[1].text, "and one more thing");
    assert.equal(both[1].thread, made.thread, "into the same thread");
    const creates = await app.run(`window.__sent.filter(([n]) => n === 'thread.create').map(([, a]) => a.id)`);
    assert.deepEqual(creates, [made.thread], "one thread made, never a hidden second");
    await app.until(`__pillRoute.place().screen?.id === ${J(made.thread)}`, 10_000);

    step("kept after the member went elsewhere: still made and sent, the screen left where it is");
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('#msg')`, 20_000);
    await app.run(`(window.__sent.length = 0, true)`);
    await app.run(setMsg("later"));
    await app.run(paste("later.png"));
    await app.until(`!!${pendingChip}`, 10_000);
    await app.run(submit);
    await app.until(`!!document.querySelector('.cmp-up')`, 5_000);
    const t = rows(app.hub, "thread").find((x) => !x.origin?.hidden && x.state !== "archived" && !x.parent);
    await app.run(`__pill.go({ project: ${J(t.project ?? null)}, screen: { kind: "thread", id: ${J(t.id)} } })`);
    await app.until(`__pillRoute.place().screen?.id === ${J(t.id)}`, 10_000);
    await app.run(releaseUp("later.png"));
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send_attached' && String(a.text).startsWith('later'))`, 15_000);
    await sleep(800);
    assert.equal(await app.run(`__pillRoute.place().screen?.id`), t.id, "never taken from where the member went");
  } finally {
    await app.run(ungate).catch(() => {});
    await app.close();
  }
});

/** The next `thread.send_attached` refused by "the hub" (never sent), counted with the rest in `window.__sent`. */
const refuseAttachedOnce = `(() => { const p = __pill.the(); if (p.__refusing) return true; const o = p.send.bind(p); p.__refusing = p.send; window.__refuse = 1; p.send = (n, a, x) => { if (n === 'thread.send_attached' && window.__refuse > 0) { window.__refuse--; window.__sent.push([n, a]); return { id: p.newId('cmd_'), answer: Promise.resolve({ ok: false, reason: 'refused for the test' }) }; } return o(n, a, x); }; return true; })()`;
const unrefuse = `(() => { const p = __pill.the(); if (p.__refusing) (p.send = p.__refusing, delete p.__refusing); return true; })()`;

test("a new discussion's first message refused while it uploaded: its empty thread goes (only if empty), the strip shows Retry, and Retry opens a fresh one", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('#msg')`, 20_000);
    await app.run(spy);
    await app.run(gate);
    await app.run(refuseAttachedOnce);

    step("sent while its file uploads, the hub refuses the message once the file is kept");
    await app.run(setMsg("refuse this one"));
    await app.run(paste("refused.png"));
    await app.until(`!!${pendingChip}`, 10_000);
    await app.run(submit);
    await app.until(`!!document.querySelector('.cmp > .cmp-up .cmp-up-i')`, 5_000);
    await app.run(releaseUp("refused.png"));
    const removed = await app.until(`(() => { const r = window.__sent.find(([n]) => n === 'thread.remove'); return r ? r[1] : false; })()`, 15_000);
    const creates = await app.run(`window.__sent.filter(([n]) => n === 'thread.create').map(([, a]) => a.id)`);
    assert.deepEqual(creates, [removed.thread], "the thread made for it is the one removed");
    assert.equal(removed.only_if_empty, true, "removed only if it is empty");

    step("the strip says why and offers Retry; the screen stays on New; the hub removed the empty thread");
    await app.until(`!!document.querySelector('.cmp-up .cmp-up-i[data-phase=error] .me-up-retry')`, 10_000);
    const st = await app.run(`document.querySelector('.cmp-up .cmp-up-i .me-up-st').textContent.trim()`);
    assert.match(st, /Refused for the test/i, st);
    assert.equal(await app.run(`__pillRoute.place().screen?.kind ?? location.hash`), "new");
    let left = true;
    for (let i = 0; i < 40 && left; i++) {
      left = rows(app.hub, "thread").some((x) => x.id === removed.thread);
      if (left) await sleep(250);
    }
    assert.equal(left, false, "the hub removed it: it held nothing");

    step("Retry: a fresh thread, the message sent into it, opened");
    await app.run(`(document.querySelector('.cmp-up .me-up-retry').click(), true)`);
    const fresh = await app.until(`(() => { const c = window.__sent.filter(([n]) => n === 'thread.create').map(([, a]) => a.id); return c.length === 2 ? c[1] : false; })()`, 15_000);
    assert.notEqual(fresh, removed.thread, "a fresh id");
    const sent = await app.until(`(() => { const s = window.__sent.filter(([n, a]) => n === 'thread.send_attached' && a.thread === ${J("__FRESH__")}); return s.length ? s[0][1] : false; })()`.replace(J("__FRESH__"), J(fresh)), 15_000);
    assert.match(sent.text, /^refuse this one ?\[\[pill:att:att_[0-9A-Z]{26}:refused\.png\]\]$/);
    await app.until(`__pillRoute.place().screen?.id === ${J(fresh)}`, 10_000);
    assert.equal(await app.run(`window.__sent.filter(([n]) => n === 'thread.remove').length`), 1, "removed once, never the fresh one");
  } finally {
    await app.run(unrefuse).catch(() => {});
    await app.run(ungate).catch(() => {});
    await app.close();
  }
});

/** The first `thread.send_attached` held unsent until `window.__heldA[0].refuse()`: then "the hub" refuses it. */
const holdAttachedOnce = `(() => { const p = __pill.the(); if (p.__holdingA) return true; const o = p.send.bind(p); p.__holdingA = p.send; window.__heldA = []; p.send = (n, a, x) => { if (n === 'thread.send_attached' && !window.__heldA.done) { window.__heldA.done = true; window.__sent.push([n, a]); let res; const answer = new Promise((r) => (res = r)); window.__heldA.push({ a, refuse: () => res({ ok: false, reason: 'refused for the test' }) }); return { id: p.newId('cmd_'), answer }; } return o(n, a, x); }; return true; })()`;
const unhold = `(() => { const p = __pill.the(); for (const h of window.__heldA ?? []) h.refuse(); if (p.__holdingA) (p.send = p.__holdingA, delete p.__holdingA); return true; })()`;

test("a new discussion's first message refused after the member wrote in its thread: kept, its Retry in the thread over what waits, sent into that thread (#36383 minor 1)", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('#msg')`, 20_000);
    await app.run(spy);
    await app.run(gate);
    await app.run(holdAttachedOnce);

    step("A sent from New while its file uploads; kept, its thread made, its message held at the hub");
    await app.run(setMsg("lead message"));
    await app.run(paste("lead.png"));
    await app.until(`!!${pendingChip}`, 10_000);
    await app.run(submit);
    await app.until(`!!document.querySelector('.cmp > .cmp-up .cmp-up-i')`, 5_000);
    await app.run(releaseUp("lead.png"));
    const tid = await app.until(`(() => { const c = window.__sent.find(([n]) => n === 'thread.create'); return c && window.__heldA.length ? c[1].id : false; })()`, 15_000);

    step("the member opens that thread and sends B there: it waits behind A, their one lane");
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(tid)} } })`);
    await app.until(`!!document.querySelector('.th #msg')`, 20_000);
    await app.run(setMsg("follow-up message"));
    await app.run(submit);
    // A, still on its way, is drawn there too once something from the thread waits behind it (`heldInThread`).
    await app.until(`document.querySelectorAll('.th .msgs .me-up').length === 2`, 5_000);
    assert.equal(await app.run(`document.querySelectorAll('.th .msgs .me-up')[1].querySelector('.me-up-st').textContent.trim()`), "Waiting");

    step("the hub refuses A: no thread.remove, the thread kept, A drawn in it with Retry over B waiting");
    await app.run(`(window.__heldA[0].refuse(), true)`);
    await app.until(`document.querySelectorAll('.th .msgs .me-up').length === 2 && !!document.querySelectorAll('.th .msgs .me-up')[0].querySelector('.me-up-retry')`, 10_000);
    const drawn = await app.run(`[...document.querySelectorAll('.th .msgs .me-up')].map((b) => ({ retry: !!b.querySelector('.me-up-retry'), st: b.querySelector('.me-up-st').textContent.trim() }))`);
    assert.equal(drawn[0].retry, true, J(drawn));
    assert.match(drawn[0].st, /Refused for the test/i, J(drawn));
    assert.deepEqual([drawn[1].retry, drawn[1].st], [false, "Waiting"], J(drawn));
    assert.equal(await app.run(`window.__sent.filter(([n]) => n === 'thread.remove').length`), 0, "a thread the member wrote in is never removed");
    assert.ok(rows(app.hub, "thread").some((x) => x.id === tid), "the hub still has it");
    assert.equal(await app.run(`__pillRoute.place().screen?.id`), tid, "the member stays where they are");

    step("Retry from the thread: A sent into that same thread, never a second; then B");
    await app.run(`(document.querySelectorAll('.th .msgs .me-up')[0].querySelector('.me-up-retry').click(), true)`);
    const both = await app.until(`(() => { const s = window.__sent.filter(([n, a]) => n === 'thread.send_attached').map(([, a]) => a); return s.length === 3 ? s : false; })()`, 15_000);
    assert.deepEqual(both.map((a) => a.thread), [tid, tid, tid], "every send into the kept thread");
    assert.match(both[1].text, /^lead message ?\[\[pill:att:att_[0-9A-Z]{26}:lead\.png\]\]$/);
    assert.equal(both[2].text, "follow-up message", "B after A");
    assert.equal(await app.run(`window.__sent.filter(([n]) => n === 'thread.create').length`), 1, "one thread made");
    await app.until(`!document.querySelector('.th .msgs .me-up')`, 15_000);
  } finally {
    await app.run(unhold).catch(() => {});
    await app.run(ungate).catch(() => {});
    await app.close();
  }
});

test("queued while a turn runs: the strip says Next turn, and it queues once kept", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const t = await home(app);
    await app.run(spy);
    cmd(app.hub, "thread.send", { thread: t.id, text: "show me a long stream 600" });
    const queueBtn = `[...document.querySelectorAll('.comp .sendc > button.btn')].find((b) => b.textContent.trim() === 'Queue')`;
    await app.until(`!!(${queueBtn})`, 60_000);
    await app.run(gate);
    await app.run(setMsg("after this turn"));
    await app.run(paste("next.png"));
    await app.until(`!!${pendingChip}`, 10_000);
    await app.run(`((${queueBtn}).click(), true)`);
    await app.until(`!!document.querySelector('.cmp-up .cmp-up-tag')`, 5_000);
    assert.equal(await app.run(`document.querySelector('.cmp-up .cmp-up-tag').textContent`), "Next turn");
    assert.equal(await app.run(`!!${bubble}`), false, "queued: in the strip, not a bubble");
    await app.run(releaseUp("next.png"));
    const q = await app.until(`(() => { const s = ${sends}.find((x) => x.text.startsWith('after this turn')); return s ?? false; })()`, 15_000);
    assert.equal(q.steer, false, "queued, never steered");
    await app.until(`!document.querySelector('.cmp-up')`, 10_000);
    cmd(app.hub, "thread.interrupt", { thread: t.id });
  } finally {
    await app.close();
  }
});

test("under a finger and on a phone: 44px actions, no sideways scroll; reduced motion stills the hairline", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "prefers-reduced-motion", value: "reduce" }] });
    await home(app);
    await app.run(spy);
    await app.run(gate);
    await app.run(setMsg("from a phone with a rather long line of words to see how it wraps beside its picture"));
    await app.run(paste("phone.png"));
    await app.until(`!!${pendingChip}`, 10_000);
    await app.run(submit);
    await app.until(`!!${bubble}`, 5_000);
    const m = await app.run(`(() => { const b = ${bubble}; const acts = [...b.querySelectorAll('.me-up-act button')].map((x) => { const r = x.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; }); const fill = getComputedStyle(b.querySelector('.me-up-fill')); const spin = getComputedStyle(b.querySelector('.up-ch .icsp')); return { acts, over: document.documentElement.scrollWidth > innerWidth || b.getBoundingClientRect().right > innerWidth + 0.5, anim: [fill.animationName, spin.animationName] }; })()`);
    for (const [w, h] of m.acts) assert.ok(w >= 44 && h >= 44, `44px actions: ${J(m)}`);
    assert.equal(m.over, false, J(m));
    assert.deepEqual(m.anim, ["none", "none"], J(m));
    assert.equal(await app.run(liveInside), 0);
    await app.run(releaseUp("phone.png"));
    await app.until(`!${bubble}`, 15_000);
  } finally {
    await app.close();
  }
});

test("Step 4: Retry of 2 failed files, nothing taken back while sending, the reload held in error, strict order", async () => {
  const fake = fakeUploads();
  const U = await load("thread/uploadSend", STUBS);
  const M = await load("thread/composerModel");
  const sent = [];
  const dispatch = (label) => async (text, inline) => (sent.push({ label, text, attachments: inline.attachments ?? [] }), null);
  const base = { thread: "thr_Y", key: "thr_Y", placement: "bubble", how: "send", newThread: null, cites: [], notes: [], refs: [], tagPicks: [], dictated: false, brief: null, about: null, carriesMore: false };
  const chip = (h, name) => ({ ...M.attChip(h.id, name, "image/png"), status: "pending" });
  const settle = async () => {
    for (let i = 0; i < 6; i++) await tick();
  };
  globalThis.__holds = 0;

  step("two files refused: Retry starts both again and the message waits for both, never back in error at once");
  const x = new U.UploadHandle(new File([bytes(10)], "x.png", { type: "image/png" }));
  const y = new U.UploadHandle(new File([bytes(10)], "y.png", { type: "image/png" }));
  const XY = U.sendWhenUploaded({ ...base, value: ["pair ", chip(x, "x.png"), chip(y, "y.png")], handles: [x, y], dispatch: dispatch("XY") });
  fake.finish("x.png", false);
  fake.finish("y.png", false);
  await settle();
  assert.equal(XY.phase(), "error");
  assert.equal(XY.error(), "2 uploads failed");
  assert.equal(globalThis.__holds, 1, "a reload is still held while it failed: what it carries is only here");
  fake.calls.length = 0;
  U.retryOutgoing(XY.id);
  assert.deepEqual(fake.calls, ["x.png", "y.png"], "both started again");
  assert.equal(XY.phase(), "uploading", "uploading, not snapped back to error by the second still failed");
  await settle();
  assert.equal(XY.phase(), "uploading");
  fake.finish("x.png");
  await settle();
  assert.equal(XY.phase(), "uploading", "one kept, one still going");
  fake.finish("y.png");
  await settle();
  assert.deepEqual(sent.map((s) => [s.label, s.attachments.length]), [["XY", 2]], "sent once both are kept");
  assert.equal(globalThis.__holds, 0, "let go once sent");

  step("while it is being sent: Edit and Cancel do nothing, it is sent and gone");
  sent.length = 0;
  let answer;
  const s1 = new U.UploadHandle(new File([bytes(10)], "s.png", { type: "image/png" }));
  const S = U.sendWhenUploaded({ ...base, value: [chip(s1, "s.png")], handles: [s1], dispatch: () => new Promise((r) => (answer = r)) });
  fake.finish("s.png");
  await settle();
  assert.equal(S.phase(), "sending");
  U.cancelOutgoing(S.id);
  U.editOutgoing(S.id);
  assert.equal(U.outgoing().length, 1, "still there");
  assert.equal(U.editBackFor("thr_Y"), null, "nothing given back");
  assert.equal(s1.state(), "done");
  answer(null);
  await settle();
  assert.equal(U.outgoing().length, 0);

  step("strict order: a failed message holds every one sent after it until it is Retried, Edited or Cancelled");
  sent.length = 0;
  const h1 = new U.UploadHandle(new File([bytes(10)], "h1.png", { type: "image/png" }));
  const H = U.sendWhenUploaded({ ...base, value: ["head ", chip(h1, "h1.png")], handles: [h1], dispatch: dispatch("H") });
  const T = U.sendWhenUploaded({ ...base, value: ["tail"], handles: [], dispatch: dispatch("T") });
  fake.finish("h1.png", false);
  await settle();
  assert.equal(H.phase(), "error");
  assert.equal(T.phase(), "uploading");
  assert.deepEqual(sent, [], "the later one never goes before the failed one");
  assert.equal(U.waitsBehind("thr_Y"), true, "a message sent now waits too");
  U.cancelOutgoing(H.id);
  await settle();
  assert.deepEqual(sent.map((s) => s.label), ["T"], "goes once the failed one is cancelled");

  step("Edit hands back a kept file's upload too; Edits for two drafts are each kept for their own composer");
  const k1 = new U.UploadHandle(new File([bytes(10)], "k1.png", { type: "image/png" }));
  const k3 = new U.UploadHandle(new File([bytes(10)], "k3.png", { type: "image/png" }));
  const k2 = new U.UploadHandle(new File([bytes(10)], "k2.png", { type: "image/png" }));
  const A = U.sendWhenUploaded({ ...base, value: [chip(k1, "k1.png"), chip(k3, "k3.png")], handles: [k1, k3], dispatch: dispatch("A"), thread: "thr_A", key: "thr_A" });
  const B = U.sendWhenUploaded({ ...base, value: [chip(k2, "k2.png")], handles: [k2], dispatch: dispatch("B"), thread: "thr_B", key: "thr_B" });
  fake.finish("k1.png");
  await settle();
  U.editOutgoing(A.id);
  U.editOutgoing(B.id);
  assert.deepEqual(U.editBackFor("thr_A")?.handles.map((h) => h.id), [k1.id, k3.id]);
  assert.deepEqual(U.editBackFor("thr_B")?.handles.map((h) => h.id), [k2.id]);
  assert.equal(U.localFiles.has(k1.resolved().id), true, "the kept file's bytes still held for the field");
  U.takeEditBack("thr_A");
  assert.equal(U.editBackFor("thr_A"), null);
  assert.ok(U.editBackFor("thr_B"), "the other draft's Edit stays");
  U.takeEditBack("thr_B");
  fake.finish("k2.png");
  fake.finish("k3.png");
  await settle();
  assert.equal(globalThis.__holds, 0);
});

test("Step 4: a new discussion's messages share one thread: made by the first, the rest sent into it", async () => {
  const fake = fakeUploads();
  const U = await load("thread/uploadSend", STUBS);
  const M = await load("thread/composerModel");
  const calls = [];
  const lead = U.newThread("thr_NEW");
  // As the composer's: made by whichever goes while the thread is not yet made, sent into it after.
  const dispatch = (label) => async (text) => {
    if (!lead.made()) (calls.push(["create", lead.id, label]), lead.setMade(true));
    calls.push(["send", lead.id, label, text]);
    return null;
  };
  const base = { thread: null, key: "new:home", placement: "strip", how: "send", cites: [], notes: [], refs: [], tagPicks: [], dictated: false, brief: null, about: null, carriesMore: false };
  const f = new U.UploadHandle(new File([bytes(10)], "f.png", { type: "image/png" }));
  assert.equal(U.leadFor("new:home"), null);
  const First = U.sendWhenUploaded({ ...base, newThread: lead, value: ["first ", { ...M.attChip(f.id, "f.png", "image/png"), status: "pending" }], handles: [f], dispatch: dispatch("1") });
  assert.equal(U.leadFor("new:home"), lead, "a second send from the new discussion goes to the same thread");
  assert.equal(U.waitsBehind(lead.id), true);
  const Second = U.sendWhenUploaded({ ...base, newThread: U.leadFor("new:home"), value: ["second"], handles: [], dispatch: dispatch("2") });
  for (let i = 0; i < 4; i++) await tick();
  assert.deepEqual(calls, [], "the second waits behind the first");
  assert.deepEqual(U.outgoingStrip("new:home").map((i) => i.id), [First.id, Second.id]);
  fake.finish("f.png");
  for (let i = 0; i < 8; i++) await tick();
  assert.deepEqual(calls.map((c) => c.slice(0, 3)), [["create", "thr_NEW", "1"], ["send", "thr_NEW", "1"], ["send", "thr_NEW", "2"]], "one thread made, both sent into it");
  assert.equal(U.outgoing().length, 0);

  step("the first edited back before its thread is made: the second makes it, still only one");
  calls.length = 0;
  const lead2 = U.newThread("thr_TWO");
  const dispatch2 = (label) => async () => {
    if (!lead2.made()) (calls.push(["create", label]), lead2.setMade(true));
    calls.push(["send", label]);
    return null;
  };
  const g = new U.UploadHandle(new File([bytes(10)], "g.png", { type: "image/png" }));
  const One = U.sendWhenUploaded({ ...base, newThread: lead2, value: [{ ...M.attChip(g.id, "g.png", "image/png"), status: "pending" }], handles: [g], dispatch: dispatch2("1") });
  const h = new U.UploadHandle(new File([bytes(10)], "h.png", { type: "image/png" }));
  const Two = U.sendWhenUploaded({ ...base, newThread: lead2, value: [{ ...M.attChip(h.id, "h.png", "image/png"), status: "pending" }], handles: [h], dispatch: dispatch2("2") });
  U.editOutgoing(One.id);
  U.takeEditBack("new:home");
  fake.finish("h.png");
  for (let i = 0; i < 8; i++) await tick();
  assert.deepEqual(calls, [["create", "2"], ["send", "2"]]);
  assert.equal(U.outgoingBubbles("thr_TWO").length, 0);
  void Two;
  fake.finish("g.png");
  await tick();
});

test("Review 2 N2: a new discussion's message waiting behind a lead that landed stays in its strip until it goes, drawn in the thread too", async () => {
  const fake = fakeUploads();
  const U = await load("thread/uploadSend", STUBS);
  const M = await load("thread/composerModel");
  const base = { thread: null, key: "new:home", placement: "strip", how: "send", cites: [], notes: [], refs: [], tagPicks: [], dictated: false, brief: null, about: null, carriesMore: false };
  const lane = U.newThread("thr_N2");
  let answer;
  // As the composer's: the thread made, then the message on its way to it (the hub's answer held here).
  const A = U.sendWhenUploaded({ ...base, newThread: lane, value: ["lead"], handles: [], dispatch: () => (lane.setMade(true), new Promise((r) => (answer = r))) });
  const f = new U.UploadHandle(new File([bytes(10)], "n2.png", { type: "image/png" }));
  const B = U.sendWhenUploaded({ ...base, newThread: U.leadFor("new:home") ?? lane, value: ["follower ", { ...M.attChip(f.id, "n2.png", "image/png"), status: "pending" }], handles: [f], dispatch: async () => null });
  for (let i = 0; i < 4; i++) await tick();
  assert.deepEqual([A.phase(), lane.made(), lane.landed()], ["sending", true, false]);
  assert.deepEqual(U.outgoingStrip("new:home").map((i) => i.id), [A.id, B.id], "made, not yet taken: both still in the strip");
  assert.deepEqual(U.outgoingBubbles("thr_N2"), []);

  step("the lead taken (the member typed meanwhile, so not taken there): the follower stays in New's strip, and is drawn in the thread too");
  lane.setLanded(true);
  answer(null);
  for (let i = 0; i < 4; i++) await tick();
  assert.deepEqual(U.outgoing().map((i) => i.id), [B.id]);
  assert.deepEqual(U.outgoingStrip("new:home").map((i) => i.id), [B.id], "never drawn only in a thread out of sight");
  assert.deepEqual(U.outgoingBubbles("thr_N2").map((i) => i.id), [B.id], "and in the thread, for one who goes there");
  fake.finish("n2.png");
  for (let i = 0; i < 6; i++) await tick();
  assert.equal(U.outgoing().length, 0);
  assert.deepEqual(U.outgoingStrip("new:home"), [], "gone from the strip once sent");
});

test("Step 4: a lead refused into a thread written in meanwhile: never removed, the lane keeps its id, New's strip keeps it, Retry sends into it", async () => {
  fakeUploads();
  const U = await load("thread/uploadSend", STUBS);
  const P = await load("thread/pending");
  const calls = [];
  // As the composer's lane (`sendLater`): made by the first that goes, its first message refused, the thread removed
  // only while it holds nothing (`untouched`), taken (`landed`) once the hub took one of its messages.
  let refuse = true;
  let row = { state: "asleep", queued: [], last_seq: 1 };
  const lane = (lead) => (label) => async () => {
    const makes = !lead.made();
    const id = lead.id;
    if (makes) (calls.push(["create", id, label]), lead.setMade(true));
    calls.push(["send", id, label]);
    if (refuse) {
      if (makes && P.untouched(id, { id, ...row }, { cmd: `cmd_${label}` })) (calls.push(["remove", id]), (lead.id = `${id}_FRESH`), lead.setMade(false));
      return "Refused";
    }
    lead.setLanded(true);
    return null;
  };
  const base = { thread: null, key: "new:home", placement: "strip", how: "send", cites: [], notes: [], refs: [], tagPicks: [], dictated: false, brief: null, about: null, carriesMore: false };
  const kept = U.newThread("thr_KEPT");
  const A = U.sendWhenUploaded({ ...base, newThread: kept, value: ["first"], handles: [], dispatch: lane(kept)("A") });
  assert.equal(U.leadFor("new:home"), kept);
  const B = U.sendWhenUploaded({ ...base, newThread: U.leadFor("new:home"), value: ["second"], handles: [], dispatch: lane(kept)("B") });
  for (let i = 0; i < 6; i++) await tick();
  assert.deepEqual(calls, [["create", "thr_KEPT", "A"], ["send", "thr_KEPT", "A"]], "its transcript holds something (last_seq 1): no thread.remove");
  assert.deepEqual([kept.id, kept.made(), kept.landed()], ["thr_KEPT", true, false], "the lane keeps its id");
  assert.deepEqual([A.phase(), A.sendFailed(), A.error()], ["error", true, "Refused"]);
  assert.deepEqual(U.outgoingStrip("new:home").map((i) => i.id), [A.id, B.id], "still in New's strip, failed, the second waiting behind it");
  assert.equal(U.outgoingBubbles("thr_KEPT").length, 0, "never drawn in a thread the member was not taken to");
  assert.equal(U.leadFor("new:home"), null, "a new send from New starts its own thread");

  step("Retry: into the kept thread, never a second; the second after it");
  refuse = false;
  calls.length = 0;
  U.retryOutgoing(A.id);
  for (let i = 0; i < 8; i++) await tick();
  assert.deepEqual(calls, [["send", "thr_KEPT", "A"], ["send", "thr_KEPT", "B"]]);
  assert.equal(kept.landed(), true);
  assert.equal(U.outgoing().length, 0);

  step("the same refusal on a thread that holds nothing: it goes, and Retry makes a fresh one");
  refuse = true;
  row = { state: "asleep", queued: [], last_seq: 0 };
  calls.length = 0;
  const gone = U.newThread("thr_GONE");
  const C = U.sendWhenUploaded({ ...base, newThread: gone, value: ["third"], handles: [], dispatch: lane(gone)("C") });
  for (let i = 0; i < 6; i++) await tick();
  assert.deepEqual(calls, [["create", "thr_GONE", "C"], ["send", "thr_GONE", "C"], ["remove", "thr_GONE"]]);
  assert.deepEqual([gone.id, gone.made()], ["thr_GONE_FRESH", false]);
  assert.deepEqual(U.outgoingStrip("new:home").map((i) => i.id), [C.id]);
  refuse = false;
  calls.length = 0;
  U.retryOutgoing(C.id);
  for (let i = 0; i < 6; i++) await tick();
  assert.deepEqual(calls, [["create", "thr_GONE_FRESH", "C"], ["send", "thr_GONE_FRESH", "C"]], "a fresh id");
  assert.equal(U.outgoing().length, 0);
});

test("Step 4 (#36383 minor 1): a kept lead is drawn in its thread while a message from there waits behind it; Edit goes to that thread unless it carries an ask or brief", async () => {
  fakeUploads();
  const U = await load("thread/uploadSend", STUBS);
  const base = { key: "new:home", placement: "strip", how: "send", cites: [], notes: [], refs: [], tagPicks: [], dictated: false, brief: null, about: null, carriesMore: false };
  const lead = U.newThread("thr_HELD");
  let refuse = true;
  const sent = [];
  const lane = (label) => async () => {
    if (!lead.made()) lead.setMade(true);
    sent.push(label);
    if (refuse) return "Refused";
    lead.setLanded(true);
    return null;
  };
  const A = U.sendWhenUploaded({ ...base, thread: null, newThread: lead, value: ["first"], handles: [], dispatch: lane("A") });
  for (let i = 0; i < 6; i++) await tick();
  assert.equal(A.phase(), "error");
  assert.deepEqual(U.outgoingBubbles("thr_HELD").map((i) => i.id), [], "nothing from the thread waits: drawn in New's strip alone");
  // The member opened the thread (listed at once) and sent B there: it waits behind A in their one lane.
  const B = U.sendWhenUploaded({ ...base, thread: "thr_HELD", key: "thr_HELD", placement: "bubble", newThread: null, value: ["second"], handles: [], dispatch: lane("B") });
  for (let i = 0; i < 4; i++) await tick();
  assert.equal(U.waitsBehind("thr_HELD"), true);
  assert.deepEqual(U.outgoingBubbles("thr_HELD").map((i) => i.id), [A.id, B.id], "A, failed with Retry, over B waiting, in the thread");
  assert.deepEqual(U.outgoingStrip("new:home").map((i) => i.id), [A.id], "and still in New's strip");
  assert.deepEqual(sent, ["A"], "B held behind A");

  step("Edit on the kept lead (words alone) pressed in the thread: back to the kept thread's composer, never New's (a second thread)");
  assert.equal(U.editOutgoing(A.id, "thr_HELD"), "thr_HELD");
  assert.ok(U.editBackFor("thr_HELD"), "the kept thread's draft");
  assert.equal(U.editBackFor("new:home"), null);
  U.takeEditBack("thr_HELD");
  for (let i = 0; i < 6; i++) await tick();
  assert.deepEqual(sent, ["A", "B"], "B goes once A is out of its way");
  refuse = false;
  U.retryOutgoing(B.id);
  for (let i = 0; i < 6; i++) await tick();
  assert.equal(U.outgoing().length, 0);

  step("a kept lead carrying a brief, Edit pressed in its thread: back to New, the one composer that holds it");
  refuse = true;
  const lead2 = U.newThread("thr_HELD2");
  const brief = { project: null, kind: "New role", title: "R", facts: [], instruction: "Write it" };
  const C = U.sendWhenUploaded({ ...base, thread: null, newThread: lead2, brief, carriesMore: true, value: ["with a brief"], handles: [], dispatch: async () => (lead2.setMade(true), "Refused") });
  for (let i = 0; i < 6; i++) await tick();
  assert.equal(C.phase(), "error");
  assert.equal(U.editOutgoing(C.id, "thr_HELD2"), "new:home", "the caller opens New");
  assert.ok(U.editBackFor("new:home"), "New's draft");
  assert.equal(U.editBackFor("thr_HELD2"), null);
  U.takeEditBack("new:home");
});

test("Step 4b (#36910 P2-1): Edit goes back where it was pressed, never by its thread's state alone", async () => {
  fakeUploads();
  const U = await load("thread/uploadSend", STUBS);
  const base = { thread: null, key: "new:home", placement: "strip", how: "send", cites: [], notes: [], refs: [], tagPicks: [], dictated: false, brief: null, about: null, carriesMore: false };

  step("(1) a kept lead, Edit pressed in New's strip (nothing from its thread waits): New's draft, where the member is");
  const kept = U.newThread("thr_K1");
  const A = U.sendWhenUploaded({ ...base, newThread: kept, value: ["kept lead"], handles: [], dispatch: async () => (kept.setMade(true), "Refused") });
  for (let i = 0; i < 6; i++) await tick();
  assert.deepEqual([A.phase(), kept.made(), kept.landed()], ["error", true, false]);
  assert.deepEqual(U.outgoingStrip("new:home").map((i) => i.id), [A.id]);
  assert.equal(U.editOutgoing(A.id), "new:home");
  assert.ok(U.editBackFor("new:home"), "New's draft");
  assert.equal(U.editBackFor("thr_K1"), null, "never the kept thread's, unseen");
  U.takeEditBack("new:home");

  step("(2) the same, Edit pressed in the thread it is drawn in: that thread's draft");
  const kept2 = U.newThread("thr_K2");
  const A2 = U.sendWhenUploaded({ ...base, newThread: kept2, value: ["kept lead two"], handles: [], dispatch: async () => (kept2.setMade(true), "Refused") });
  for (let i = 0; i < 6; i++) await tick();
  assert.equal(U.editOutgoing(A2.id, "thr_K2"), "thr_K2");
  assert.ok(U.editBackFor("thr_K2"));
  assert.equal(U.editBackFor("new:home"), null);
  U.takeEditBack("thr_K2");

  step("(3) a follower edited while its lead is made and on its way, then the lead refused and its empty thread removed: New's draft, never the removed id");
  const lane = U.newThread("thr_GONE1");
  let answer;
  const lead = U.sendWhenUploaded({
    ...base,
    newThread: lane,
    value: ["lead"],
    handles: [],
    dispatch: () => {
      lane.setMade(true);
      return new Promise((r) => (answer = r));
    },
  });
  const follower = U.sendWhenUploaded({ ...base, newThread: U.leadFor("new:home") ?? lane, value: ["follower words"], handles: [], dispatch: async () => null });
  for (let i = 0; i < 4; i++) await tick();
  assert.deepEqual([lead.phase(), lane.made(), follower.phase()], ["sending", true, "uploading"], "the lead on its way, the follower waiting behind it");
  assert.equal(U.editOutgoing(follower.id), "new:home", "pressed in New's strip");
  // The lead's thread is taken back (refused, it held nothing): the lane starts over under a fresh id.
  lane.id = "thr_FRESH1";
  lane.setMade(false);
  answer("Refused");
  for (let i = 0; i < 4; i++) await tick();
  const back = U.editBackFor("new:home");
  assert.ok(back, "the follower's words wait for New's composer");
  assert.deepEqual(back.value, ["follower words"]);
  assert.equal(U.editBackFor("thr_GONE1"), null, "never under the removed thread's id");
  U.takeEditBack("new:home");
  U.cancelOutgoing(lead.id);
  U.cancelOutgoing(A2.id);
  assert.equal(U.outgoing().length, 0);
});

test("Step 4: a reload stays held (unsaved) while a message failed on its files, until Cancel lets it go", async () => {
  const fake = fakeUploads();
  const { "../shell/unsaved": _real, ...stubs } = STUBS;
  const [U, Un] = await loadMany(["thread/uploadSend", "shell/unsaved"], stubs);
  const M = await load("thread/composerModel");
  const h = new U.UploadHandle(new File([bytes(10)], "u.png", { type: "image/png" }));
  const base = { thread: "thr_U", key: "thr_U", placement: "bubble", how: "send", newThread: null, cites: [], notes: [], refs: [], tagPicks: [], dictated: false, brief: null, about: null, carriesMore: false };
  const I = U.sendWhenUploaded({ ...base, value: [{ ...M.attChip(h.id, "u.png", "image/png"), status: "pending" }], handles: [h], dispatch: async () => null });
  assert.equal(Un.unsaved(), true, "held while it uploads");
  fake.finish("u.png", false);
  for (let i = 0; i < 4; i++) await tick();
  assert.equal(I.phase(), "error");
  assert.equal(Un.unsaved(), true, "still held once it failed");
  U.cancelOutgoing(I.id);
  assert.equal(Un.unsaved(), false, "let go with it");
});
