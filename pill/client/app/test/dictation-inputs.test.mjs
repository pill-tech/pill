// Every field that takes spoken words besides the composer takes the composer's bar while its member speaks
// (waves/active #32206), against a real hub (demo/run.mjs) in a headless Chrome at 1440: an ask's comment on its card
// (.anote), a card's answer in words (.comp-t), an Inbox ask's comment
// and answer in words (.akf-r), a note on a page an ask brings (form.cmb), the cite box (.slr) and a notice's comment
// in the Inbox's sheet (.nc-box; at 1200, as from 1240 a notice opens beside the list). On each: the bar takes the row with the field kept, hidden, its typed words intact;
// the first Escape drops the recording and gives the field back its focus (the comment box, the cite box, the sheet
// stay); the second is the field's own; nothing is sent or added from under the bar; Done writes it down
// ("Transcribing…" inside the bar), the words land at the caret, and what is sent is signed as dictated. A private
// value never has a mic. The recording is staged (`__pill.dictation.stage`) with a stand-in voice.
//
// The source checks run without Chrome.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, statSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = (p) => readFileSync(resolve(HERE, "../src", p), "utf8");
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const canDrive =
  !!process.env.CHROME &&
  (() => {
    try {
      return statSync(HUB).isFile();
    } catch {
      return false;
    }
  })();

test("source: one shared takeover, the bar's own Escape, no mic on a secret", () => {
  const host = SRC("dictation/voiceHost.tsx");
  assert.match(host, /export function useVoiceHost\(\)/);
  assert.match(host, /export function VoiceBar\(/);
  assert.match(host, /export function VoiceNotice\(/);
  // Every surface uses it, its mic quiet (the bar draws the wave) and its own.
  for (const f of ["asks/Note.tsx", "attach/CommentBox.tsx", "thread/SelectionMenu.tsx", "asks/Questions.tsx", "asks/AskCard.tsx", "asks/NoticeCommentBox.tsx", "thread/Composer.tsx"]) {
    const src = SRC(f);
    assert.match(src, /useVoiceHost\(\)/, `${f} takes a voice host`);
    if (f !== "thread/Composer.tsx") {
      assert.match(src, /<VoiceBar host=\{voice\}/, `${f} draws the bar`);
      assert.match(src, /<VoiceButton[\s\S]{0,80}id=\{voice\.mic\}[\s\S]{0,20}quiet/, `${f}: its mic is the host's, quiet`);
      assert.match(src, /voice\.on\(\)/, `${f} guards on the recording`);
    }
  }
  // A private value's words never go to a speech model: the card's mic behind its own gate (`spoken`, from
  // `speakable`: never a private or a secret part's), never the files' (`attach`).
  const card = SRC("asks/AskCard.tsx");
  const words = card.slice(card.indexOf("export function Words("), card.indexOf("function useCardNotes("));
  assert.match(card, /export const speakable = \(kind: unknown\): boolean => kind !== "private" && kind !== "secret";/);
  assert.match(words, /const spoken = \(\) => props\.spoken === true;/, "Words: no mic unless asked for");
  assert.match(words, /<Show when=\{spoken\(\)\}>\s*<VoiceButton/, "Words: the mic inside spoken()");
  assert.match(words, /<Show when=\{spoken\(\)\}>\s*<VoiceBar/, "Words: the bar inside spoken()");
  assert.doesNotMatch(words, /<Show when=\{attach\(\)\}>\s*<(VoiceButton|VoiceBar|VoiceNotice)/, "Words: the mic never rides on attach()");
  assert.equal((card.match(/spoken=\{speakable\(s\(\)\.kind\)\}/g) ?? []).length, 2, "both of the card's Words ask speakable()");
  for (const f of ["asks/SecretPart.tsx", "voice/PlayAloud.tsx"]) assert.doesNotMatch(SRC(f), /<VoiceButton|useVoiceHost|VoiceComposerBar/, `${f} untouched`);
  // The bar's keys: one window listener, added as the module loads (before any host's), takes Escape while a bar is live
  // (from inside it always; from anywhere else unless an overlay it is not in is open) and a plain key typed in it.
  const bar = SRC("dictation/VoiceComposerBar.tsx");
  assert.match(bar, /\nif \(typeof window !== "undefined"\) window\.addEventListener\("keydown", heard, true\);/, "registered at the module's top level");
  // The overlay guard is shared with an inline mic's Escape (VoiceButton, Deliverable Notes): the bar imports it.
  assert.match(bar, /import \{ escapeIsBars \} from "\.\/escape";/);
  const guard = SRC("dictation/escape.ts");
  assert.match(guard, /if \(at && bar\.contains\(at\)\) return true;/);
  assert.match(guard, /const home = bar\.parentElement\?\.closest\(OVERLAY\) \?\? null;/, "the overlay the bar stands in");
  assert.match(guard, /home\.compareDocumentPosition\(el\) & Node\.DOCUMENT_POSITION_FOLLOWING/, "only one opened after it is over it");
  assert.match(guard, /if \(from && over\(from\)\) return false;/);
  assert.match(guard, /if \(over\(el\) && !el\.matches\(BESIDE\) && el\.getClientRects\(\)\.length > 0\) return false;/, "a toast is never over the bar");
  // BESIDE names the toasts' host as kit/Toast.tsx does.
  const toastHost = /export const TOAST_HOST = "([^"]+)";/.exec(SRC("kit/Toast.tsx"))?.[1];
  assert.ok(toastHost && guard.includes(`export const BESIDE = "${toastHost}, [data-announcer]";`), `BESIDE follows TOAST_HOST (${toastHost})`);
  assert.match(bar, /e\.key\.length === 1 && !e\.metaKey && !e\.ctrlKey && !e\.altKey && at && live\.el\.contains\(at\)\) e\.stopImmediatePropagation\(\)/);
  assert.doesNotMatch(bar, /document\.addEventListener\("keydown", esc\)|addEventListener\("keydown", own, true\)/, "no per-bar listeners left");
  for (const f of ["asks/NoticeCommentBox.tsx", "attach/CommentBox.tsx", "thread/SelectionMenu.tsx", "dictation/voiceHost.tsx"]) assert.doesNotMatch(SRC(f), /escapeRecording/, `${f}: the per-surface hook is gone`);
  // Full screen never takes the recording's Escape.
  // ...its own note's recording only: one running anywhere else never holds full screen (Review 2 m-b).
  assert.match(SRC("viz/HtmlView.tsx"), /if \(figureEl\?\.querySelector\("\.vcb"\) \|\| \(e\.target instanceof Element && e\.target\.closest\("\.vcb"\)\)\) return;/);
  assert.doesNotMatch(SRC("viz/HtmlView.tsx"), /barLive/);
  // An alert, a modal and a native dialog are overlays too (Review 2 m-c, as PinFrame reads them).
  for (const sel of ['[role="alertdialog"]', "dialog[open]", '[aria-modal="true"]']) assert.ok(guard.includes(sel), `OVERLAY has ${sel}`);
  // The cite box is drawn outside the thread's column (which sizes its own container): never under the sidebar.
  const sm = SRC("thread/SelectionMenu.tsx");
  assert.match(sm, /<Portal mount=\{mountAt\(\)\}>/);
  assert.match(sm, /root\?\.closest<HTMLElement>\('\[role="dialog"\], dialog, \[popover\], \.sheet'\) \?\? root\?\.closest<HTMLElement>\("\.app"\) \?\? document\.body/);
  // Nothing answered from under a recording: the Inbox ask's submit, its answer bar, a script approval's buttons and a
  // card's buttons all wait on `dictatingIn`.
  assert.match(SRC("dictation/voiceHost.tsx"), /export function dictatingIn\(root: Node \| null \| undefined\): boolean/);
  const view = SRC("asks/AskView.tsx");
  assert.match(view, /const dictating = \(\) => dictatingIn\(rootEl\) \|\| dictatingIn\(document\.querySelector\("\.slm"\)\);/, "the ask's own mics, and its cite box's, drawn outside it");
  assert.match(view, /if \(busy\(\) \|\| !answerable\(\) \|\| dictating\(\)\) return;/);
  assert.equal((view.match(/disabled=\{busy\(\) \|\| dictating\(\)\}/g) ?? []).length, 2, "Approve and turn on, Decline");
  assert.match(view, /dictating=\{dictating\(\)\}/);
  assert.match(SRC("asks/Questions.tsx"), /const held = \(\) => props\.busy \|\| !!props\.uploading \|\| !!props\.dictating;/);
  assert.match(card, /const held = \(\) => busy\(\) \|\| going\(\) \|\| dictating\(\);/);
  assert.match(card, /if \(busy\(\) \|\| dictating\(\)\) return;/);
  // A notice's comment: its window Escape is never the recording's; a spoken comment goes signed, and an emptied draft
  // (sent, another notice, the sheet closed) is no longer spoken.
  const nc = SRC("asks/NoticeCommentBox.tsx");
  assert.match(nc, /if \(e\.key !== "Escape" \|\| e\.isComposing \|\| voice\.on\(\)/);
  // Sent at once (main's optimistic send): signed as it was when sent, and refused words come back still spoken.
  assert.match(nc, /const spoken = c\.dictated\(\);/);
  assert.match(nc, /signedIf\(formatNoticeComment\([^]*?\), spoken\)/);
  assert.match(nc, /c\.setDraft\(typed\);\s*c\.setDictated\(spoken\);/);
  assert.match(nc, /unsent\.set\(key, \{ words: typed, why, spoken \}\)/);
  assert.match(nc, /if \(!words \|\| voice\.on\(\)\) return;/);
  assert.match(nc, /setDraft\(t\);\s*if \(!t\.trim\(\)\) setDictated\(false\);/);
  assert.match(nc, /reset: \(\) => \{[^}]*setDictated\(false\);/, "another notice taking the state: not spoken");
  // Reset keyed on a memo of the open notice's id: a Solid 2 effect never compares its compute's value, so a raw arrow
  // would run again as the notices list syncs (another notice arriving) and wipe the words or stop the mic mid-comment.
  const sheet = SRC("asks/NoticeDetailSheet.tsx");
  assert.match(sheet, /const noticeId = createMemo\(\(\) => str\(n\(\)\?\.id\)\);\s*createEffect\(noticeId, \(\) => comment\.reset\(\), \{ defer: true \}\);/);
  assert.doesNotMatch(sheet, /createEffect\(\s*\(\) => str\(n\(\)\?\.id\),/, "never keyed on a raw arrow");
  // Words put away (a card's Cancel, Use the buttons) with no comment left: nothing spoken stays.
  assert.match(SRC("asks/held.ts"), /export function wordsGone\(ask: string, part: string\): Held/);
  assert.match(SRC("asks/AskCard.tsx"), /\.\.\.wordsGone\(/, "Cancel clears the spoken mark");
  // Use the buttons only folds the words away, kept: opened again and sent, they are still spoken (Review 2 m-a).
  assert.match(SRC("asks/Questions.tsx"), /onClick=\{\(\) => hold\(askId\(\), pid\(\), \{ open: false \}\)\}>\s*Use the buttons/);
  assert.doesNotMatch(SRC("asks/Questions.tsx"), /wordsGone/);
  // The bar's rules are the class's own, so a sheet on the page's body draws it too; its middle never lets the word out.
  const css = SRC("design/dictation-wave.css");
  assert.match(css, /\n\.vcb \{[^}]*display: flex;/);
  assert.match(css, /\n\.vcb > \.vcb-mid \{[^}]*overflow: hidden;/);
  assert.match(css, /:is\(\.anote, \.slr, \.akf-r, \.comp-t, \.akd-r\)\.vcb-rec\.vcb-rec > :not\(\.vcb\)/, "outweighs a field's own display (.ask .nt .comp input)");
  assert.match(css, /form\.cmb\.vcb-rec > :is\(textarea, \.cma\)/);
  assert.match(css, /\.nc-box\.vcb-rec > :is\(textarea, \.nc-row\)/);
  assert.match(css, /@media \(pointer: coarse\) \{\s*\.vcb,\s*\.vcb > \.vcb-mid \{\s*min-height: 44px;\s*height: 44px;/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\) \{\s*\.vcb,/);
  // Cancel answers a mouse; the rows keep their height; a notice's bar sits in the field's well.
  assert.match(css, /@media \(hover: hover\) \{\s*\.vcb > \.ib\.vcb-cancel:hover,[^}]*background: var\(--u-hover/);
  assert.match(css, /\.anote\.vcb-rec \{\s*min-height: 40px;/);
  assert.match(css, /\.akf-r\.vcb-rec \{\s*min-height: 44px;/);
  assert.match(css, /\.nc-box\.vcb-rec \{[^}]*background: var\(--u-step\);/);
  assert.doesNotMatch(css, /\u00b7/, "no mid-dot");
});

const WORDS = "spoken words here";

/**
 * One field's takeover, start to end: the typed draft kept under the bar, Escape's first press dropping the recording
 * (the field, and what holds it, still there), Done writing it down inside the bar, the words landing with the draft.
 */
async function exercise(app, L, name, { host, field, mic = host, draft, guard }) {
  const { J, typeInto, stage, probe, escape, sleep } = L;
  const assert2 = (ok, what, v) => assert.ok(ok, `${name}: ${what}${v === undefined ? "" : ` ${J(v)}`}`);
  await app.run(`${field}.focus()`);
  await app.run(typeInto(field, draft));
  await stage(app, mic, "recording");
  await app.until(`!!${host}?.querySelector('.vcb[data-voice-phase=recording]')`, 10_000);
  await app.until(`!!${host}?.querySelector('.vcb')?.contains(document.activeElement)`, 5_000);
  // Its first frames drawn (the canvas sized, the stand-in voice in), however busy the machine.
  await app.until(`${probe(host, field)}.inked > 100`, 8_000).catch(() => {});
  const rec = await app.run(probe(host, field));
  assert2(rec.rec, "the host takes the bar", rec);
  assert2(rec.field && rec.fieldHidden && rec.value === draft, "the field stays, hidden, with the typed words", rec);
  assert2(rec.bar && rec.bar.w >= 150, "the bar has room", rec.bar);
  assert2(rec.inked > 100, "the wave is drawn", rec.inked);
  assert2(/^0:0\d$/.test(rec.time ?? ""), "the time runs", rec.time);
  assert2(rec.timeNums.includes("tabular-nums"), "tabular numerals", rec.timeNums);
  assert2(rec.doneDisabled === false, "Done is on");
  assert2(rec.midOverflow === "hidden", "the middle holds its word", rec.midOverflow);
  assert2(rec.overlap.length === 0, "nothing under the bar shows through", rec.overlap);
  assert2(rec.docHScroll <= 0, "no sideways scroll", rec.docHScroll);
  assert2(!rec.midDot, "no mid-dot");
  // Nothing is sent from under it.
  if (guard) await guard();

  // Escape, once: the recording goes, the field and its words come back with the focus; what holds it stays.
  await escape(app);
  await app.until(`!${host}?.querySelector('.vcb') && !${host}?.classList.contains('vcb-rec')`, 5_000);
  assert2(await app.run(`!!${host} && ${field}.value === ${J(draft)}`), "Escape keeps the box and its words");
  await app.until(`document.activeElement === ${field}`, 5_000);

  // Done: written down inside the bar, then the words at the caret, after the draft.
  await app.run(`(() => { const f = ${field}; f.setSelectionRange(f.value.length, f.value.length); return true; })()`);
  await stage(app, mic, "recording");
  await app.until(`!!${host}?.querySelector('.vcb .vcb-done:not(:disabled)')`, 5_000);
  await app.run(`${host}.querySelector('.vcb .vcb-done').click()`);
  await app.until(`${host}?.querySelector('.vcb')?.dataset.voicePhase === 'working'`, 5_000);
  await sleep(250);
  const work = await app.run(probe(host, field));
  assert2(work.status === "Transcribing…", "Transcribing…", work.status);
  assert2(work.statusInside, "the word stays inside the bar's middle", work);
  assert2(/gradient/.test(work.mask ?? ""), "the wave clears under the word", work.mask);
  assert2(work.doneDisabled === true, "Done rests while it is written down");
  assert2(work.focusInBar, "the bar keeps the focus while it is written down", work);
  await stage(app, mic, null, WORDS);
  await app.until(`!${host}?.querySelector('.vcb') && (${field}?.value ?? '').includes(${J(WORDS)})`, 5_000);
  const after = await app.run(`${field}.value`);
  assert2(after.startsWith(draft) && after.trim().endsWith(WORDS), "the words land after the draft", after);
  await app.until(`document.activeElement === ${field}`, 5_000);
  assert2(await app.run(`${field}.getClientRects().length > 0`), "the field is back");
}

test("every voice input besides the composer takes the bar, keeps its words, and signs what it sends", { skip: canDrive ? false : "needs CHROME and a built pill-hub", timeout: 420_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const L = await import("./dictation-inputs-lib.mjs");
  const { J, SIG, rows, typeInto, press, escape, stage, sleep, card, pressKey } = L;
  const app = await openApp({ width: 1440, height: 900, hover: true, threads: 1, signal: t.signal });
  const step = (what) => console.log(`step: ${what}`);
  const answerOf = (title) => rows(app.hub, "ask").find((a) => a.title === title)?.parts?.[0]?.answer ?? null;
  const waitFor = async (what, get, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = get();
      if (v) return v;
      if (Date.now() > end) throw new Error(`timed out: ${what}`);
      await sleep(150);
    }
  };
  try {
    const s = L.seedAsks(app, "d1");
    await L.settle(app, `__pill.dictation.levels("demo")`);

    step("an ask's comment on its card (.anote)");
    {
      const f = await L.openNote(app, s);
      const approve = `[...${card(s.note)}.querySelectorAll('.acts .btn')].find((b) => b.textContent.trim() === 'Approve')`;
      await exercise(app, L, "note", {
        ...f,
        draft: "Hold it",
        // The card's Approve waits beside a recording comment: neither a click nor A answers from under it.
        guard: async () => {
          assert.equal(await app.run(`${approve}.disabled`), true, "Approve waits while the comment records");
          await app.run(`${approve}.click()`);
          await pressKey(app, "a");
          await sleep(500);
          assert.equal(answerOf(s.note), null, "nothing answered from under the bar");
          assert.equal(await app.run(`${f.host}.querySelector('.vcb')?.dataset.voicePhase`), "recording", "the recording goes on");
        },
      });
      assert.equal(await app.run(`${approve}.disabled`), false, "Approve is back once the recording is gone");
      await app.run(press(card(s.note), ".acts .btn", "Approve"));
      const a = await waitFor("the approval answered", () => answerOf(s.note));
      assert.ok(String(a.note ?? "").startsWith("Hold it"), J(a));
      assert.ok(String(a.note ?? "").trimEnd().endsWith(SIG), `the spoken comment is signed: ${J(a)}`);
    }

    step("a card's answer in words (.comp-t), Send held while it records");
    {
      const f = await L.openWords(app, s);
      const send = `${card(s.words)}.querySelector('form.nt .acts .btn.pri')`;
      await exercise(app, L, "card words", {
        ...f,
        draft: "Courtesy waiver",
        guard: async () => {
          assert.equal(await app.run(`${send}.disabled`), true, "Send is held while it records");
          assert.equal(await app.run(`getComputedStyle(${card(s.words)}.querySelector('form.nt .acts .vb')).display`), "none", "the card's mic steps aside");
          await app.run(`${card(s.words)}.querySelector('form.nt').requestSubmit()`);
          await sleep(500);
          assert.equal(answerOf(s.words), null, "nothing sent from under the bar");
          // One recording at a time: another field's mic waits.
          const others = await app.run(`[...document.querySelectorAll('.vb button[aria-pressed]')].filter((b) => !${f.mic}.contains(b) && b.getClientRects().length > 0).map((b) => b.disabled)`);
          assert.ok(others.every(Boolean), `other mics wait: ${J(others)}`);
        },
      });
      await app.run(`${send}.click()`);
      const a = await waitFor("the words answered", () => answerOf(s.words));
      assert.equal(a.value?.kind, "text", J(a));
      assert.ok(a.value.text.startsWith("Courtesy waiver") && a.value.text.trimEnd().endsWith(SIG), `signed: ${J(a)}`);
    }

    step("an Inbox ask's comment (.akf-r), and its answer in words");
    {
      // The answer bar's buttons wait while its field records: a click, A, J or K (the bar has the keys) answer nothing
      // and never move to another ask.
      const inboxGuard = (f, title) => async () => {
        assert.equal(await app.run(`[...${f.view}.querySelectorAll('.akb .akb-acts .btn')].every((b) => b.disabled)`), true, "the answer bar's buttons wait");
        await app.run(`${f.view}.querySelector('.akb .btn.pri').click()`);
        for (const k of ["a", "j", "k"]) await pressKey(app, k);
        await sleep(500);
        assert.equal(answerOf(title), null, "nothing answered from under the bar");
        assert.equal(await app.run(`!!${f.view} && ${f.host}?.querySelector('.vcb')?.dataset.voicePhase`), "recording", "the ask stays, still recording");
      };
      const f = await L.openInboxField(app, s, false);
      await exercise(app, L, "inbox comment", { ...f, draft: "After lunch", guard: inboxGuard(f, s.inbox) });
      // The column keeps the field, Attach and the mic in room beside the buttons, the bar too.
      const room = await app.run(`(() => { const r = ${f.host}.getBoundingClientRect(); return Math.round(r.width); })()`);
      assert.ok(room >= 240, `the comment's row has room: ${room}`);
      const id = rows(app.hub, "ask").find((a) => a.title === s.inbox).id;
      await app.until(`globalThis.__pillFocus ? __pillFocus.pressCounts(${J(`ask:${id}`)}, performance.now()) : true`, 10_000);
      await app.run(`${f.view}.querySelector('.akb .btn.pri').click()`);
      const a = await waitFor("the approval answered", () => answerOf(s.inbox));
      assert.ok(String(a.note ?? "").trimEnd().endsWith(SIG), `signed: ${J(a)}`);

      const w = await L.openInboxField(app, s, true);
      await exercise(app, L, "inbox words", { ...w, draft: "Release 7", guard: inboxGuard(w, s.inboxText) });
      const tid = rows(app.hub, "ask").find((a) => a.title === s.inboxText).id;
      await app.until(`globalThis.__pillFocus ? __pillFocus.pressCounts(${J(`ask:${tid}`)}, performance.now()) : true`, 10_000);
      await app.until(`${w.view}.querySelector('.akb .btn.pri')?.textContent.trim() === 'Send answer'`);
      await app.run(`${w.view}.querySelector('.akb .btn.pri').click()`);
      const t = await waitFor("the words answered", () => answerOf(s.inboxText));
      assert.ok(t.value?.text?.startsWith("Release 7") && t.value.text.trimEnd().endsWith(SIG), `signed: ${J(t)}`);
    }

    step("a private value has no mic, before Answer in words and after");
    {
      const view = await L.openAskView(app, s.secret);
      assert.equal(await app.run(`${view}.querySelectorAll('.vb, [data-mic]').length`), 0, "no mic on a private value");
      if (await app.run(`!!${view}.querySelector('.akv-ctl')`)) {
        await app.run(press(`${view}.querySelector('.akv-ctl')`, ".acts .lk", "Answer in words"));
        await app.until(`!!${view}.querySelector('.akv-ctl form :is(input, textarea)')`);
        assert.equal(await app.run(`${view}.querySelectorAll('.vb, [data-mic]').length`), 0, "no mic on a private value's words");
      }
    }

    step("a note on a page an ask brings (form.cmb): Escape twice, the box goes on the second");
    {
      const f = await L.openPageNote(app);
      const notes = `${f.pgr}.querySelectorAll('.pgn li').length`;
      const before = await app.run(notes);
      await exercise(app, L, "page note", {
        ...f,
        draft: "Which runs",
        guard: async () => {
          assert.equal(await app.run(`getComputedStyle(${f.host}.querySelector('.cmw')).display !== 'none'`), true, "what it is on stays");
          await app.run(`${f.host}.requestSubmit()`);
          await sleep(500);
          assert.equal(await app.run(notes), before, "nothing added from under the bar");
        },
      });
      await escape(app);
      await app.until(`!${f.host}`, 5_000);
    }

    step("the cite box (.slr): the quote stays, Escape twice closes it on the second");
    {
      const f = await L.openCite(app);
      // What is cited: quotes in the words (Track 5) and any still waiting on the draft's list for the field to take.
      const cited = `(document.querySelectorAll('#msg .ich[data-type=quote]').length + Object.entries(localStorage).filter(([k]) => k.startsWith('pill:cites:')).reduce((n, [, v]) => n + JSON.parse(v || '[]').length, 0))`;
      const before = await app.run(cited);
      await exercise(app, L, "cite", {
        ...f,
        draft: "why this",
        guard: async () => {
          assert.equal(await app.run(`document.querySelector('.slm .ctq').getClientRects().length > 0`), true, "the quote stays");
          await app.run(`document.querySelector('.slm form.slc').requestSubmit()`);
          await sleep(300);
          assert.equal(await app.run(cited), before, "nothing cited from under the bar");
          assert.equal(await app.run(`!!document.querySelector('.slm')`), true);
        },
      });
      await escape(app);
      await app.until(`!document.querySelector('.slm')`, 5_000);
    }

    step("a notice's comment in the Inbox's sheet (.nc-box): the sheet stays, the comment goes signed");
    {
      await L.setWidth(app, 1200);
      const f = await L.openNotice(app, s);
      // What goes to the thread, read off the page's way to the worker.
      await app.run(`(() => { if (window.__ncSent) return true; window.__ncSent = []; const real = Worker.prototype.postMessage; Worker.prototype.postMessage = function (m, ...rest) { try { const j = JSON.stringify(m); if (j && j.includes('"thread.send"')) window.__ncSent.push(j); } catch {} return real.call(this, m, ...rest); }; return true; })()`);
      await exercise(app, L, "notice comment", {
        ...f,
        draft: "Split by region",
        guard: async () => {
          await app.run(`[...${f.host}.querySelectorAll('.nc-acts button')].find((b) => /^Send/.test(b.textContent.trim())).click()`);
          await sleep(500);
          assert.equal(await app.run(`window.__ncSent.length`), 0, "nothing sent from under the bar");
        },
      });
      assert.equal(await app.run(`!!document.querySelector('.u-sheet.mbi-sheet .nc-box')`), true, "Escape folded nothing");
      await app.run(`[...${f.host}.querySelectorAll('.nc-acts button')].find((b) => /^Send/.test(b.textContent.trim())).click()`);
      await app.until(`window.__ncSent.length === 1 && !document.querySelector('.nc-box')`, 15_000);
      const sent = await app.run(`window.__ncSent[0]`);
      assert.ok(sent.includes("Split by region") && sent.includes(SIG.slice(1, 40)), `signed: ${sent.slice(0, 400)}`);
      // Escape twice on a fresh one: the first drops a recording, the second folds the field, the sheet stays.
      const g = await L.openNotice(app, s);
      await app.run(typeInto(g.field, "again"));
      await stage(app, g.host, "recording");
      await app.until(`!!${g.host}?.querySelector('.vcb')?.contains(document.activeElement)`, 5_000);
      await escape(app);
      await app.until(`!${g.host}?.querySelector('.vcb') && document.activeElement === ${g.field}`, 5_000);
      await escape(app);
      await app.until(`!document.querySelector('.nc-box') && !!document.querySelector('.u-sheet.mbi-sheet')`, 5_000);
    }
  } finally {
    await app.close();
  }
});

test("nothing goes from under a recording, Escape is the recording's wherever the focus went, and a spoken mark never outlives its words", { skip: canDrive ? false : "needs CHROME and a built pill-hub", timeout: 420_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const L = await import("./dictation-inputs-lib.mjs");
  const { J, SIG, rows, typeInto, escape, stage, sleep, card, pressKey, hover } = L;
  const app = await openApp({ width: 1440, height: 900, hover: true, threads: 1, signal: t.signal });
  const step = (what) => console.log(`step: ${what}`);
  const askOf = (id) => rows(app.hub, "ask").find((a) => a.id === id);
  const live = (host) => `(${host}?.querySelector('.vcb')?.dataset.voicePhase ?? null)`;
  // The focus moved off the bar onto the host itself (the sheet, the ask, full screen), as a press on the
  // host's own ground leaves it: never out of the host (a sheet folds when the focus leaves it).
  const focusOn = (el) => `(() => { const e = ${el}; if (!e) return false; if (!e.hasAttribute('tabindex')) e.setAttribute('tabindex', '-1'); e.focus({ preventScroll: true }); return document.activeElement === e; })()`;
  try {
    const s = L.seedAsks(app, "d2");
    await L.settle(app, `__pill.dictation.levels("demo")`);

    step("Cancel answers a mouse: the warm hover ground");
    {
      const f = await L.openNote(app, s);
      await app.run(`${f.field}.focus()`);
      await stage(app, f.host, "recording");
      await app.until(`${live(f.host)} === 'recording'`, 10_000);
      const cancel = `${f.host}.querySelector('.vcb .vcb-cancel')`;
      // On screen first, where a pointer can come to rest on it.
      await app.run(L.intoView(f.host));
      await sleep(400);
      const rest = await app.run(`getComputedStyle(${cancel}).backgroundColor`);
      await hover(app, cancel);
      await sleep(250);
      const on = await app.run(`getComputedStyle(${cancel}).backgroundColor`);
      assert.ok(!/^(transparent|rgba\(0, 0, 0, 0\))$/.test(on) && on !== rest, `Cancel has a hover ground: ${rest} -> ${on}`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
      await escape(app);
      await app.until(`${live(f.host)} === null`, 5_000);
    }

    step("a script approval's comment: Approve and turn on and Decline wait, a click or A approves nothing");
    {
      const f = await L.openScript(app, s);
      const btns = `[...${f.view}.querySelectorAll('.akv-scb .akb-acts .btn')]`;
      await app.run(`${f.field}.focus()`);
      await app.run(typeInto(f.field, "Only after the backup"));
      await stage(app, f.host, "recording");
      await app.until(`${live(f.host)} === 'recording'`, 10_000);
      // The bar has the keys (a fresh ask view may still be placing its own focus as it settles).
      await app.run(`(${f.host}.querySelector('.vcb').focus(), true)`);
      await app.until(`!!${f.host}.querySelector('.vcb').contains(document.activeElement)`, 5_000);
      assert.deepEqual(await app.run(`${btns}.map((b) => [b.textContent.trim(), b.disabled])`), [["Approve and turn on", true], ["Decline", true]], "both wait");
      await app.run(`${btns}.forEach((b) => b.click())`);
      await pressKey(app, "a");
      await sleep(600);
      assert.equal(askOf(f.id)?.state, "open", "nothing approved from under the bar");
      assert.equal(await app.run(live(f.host)), "recording", "the recording goes on");
      const state = `({ view: !!${f.view}, phase: ${live(f.host)}, value: ${f.field}?.value ?? null, focus: document.activeElement?.className || document.activeElement?.tagName, inBar: !!${f.host}?.querySelector('.vcb')?.contains(document.activeElement), overlays: [...document.querySelectorAll('[role="dialog"], [role="menu"], [role="listbox"], [data-slot="popover-content"], .upop, [popover]')].filter((e) => e.getClientRects().length > 0).map((e) => (e.className || e.tagName) + '|' + (e.getAttribute('role') ?? '')) })`;
      console.log(`script approval before Escape: ${J(await app.run(state))}`);
      await escape(app);
      await app.until(`${live(f.host)} === null`, 5_000).catch(async () => {
        throw new Error(`Escape left the recording on: ${J(await app.run(state))}`);
      });
      assert.equal(await app.run(`${f.field}?.value ?? null`), "Only after the backup", `the field and its words stay: ${J(await app.run(state))}`);
      assert.deepEqual(await app.run(`${btns}.map((b) => b.disabled)`), [false, false], "back once the recording is gone");
    }

    step("Escape with the focus off the bar, on the ask's own screen: the recording goes, the ask and its words stay");
    {
      await L.setWidth(app, 1200);
      const f = await L.openInboxField(app, s, false, s.inbox2);
      await app.run(`${f.field}.focus()`);
      await app.run(typeInto(f.field, "Saturday only"));
      await stage(app, f.host, "recording");
      await app.until(`${live(f.host)} === 'recording'`, 10_000);
      assert.equal(await app.run(focusOn(f.view)), true, "the focus is on the ask, off the bar");
      await escape(app);
      await app.until(`${live(f.host)} === null`, 5_000);
      await sleep(300);
      assert.equal(await app.run(`!!${f.view} && ${f.field}?.value`), "Saturday only", "the ask and its words stay");
    }

    step("Escape with the focus off the bar, in a notice's sheet: the recording goes, the comment and the sheet stay");
    {
      await L.setWidth(app, 1200);
      const f = await L.openNotice(app, s);
      await app.run(typeInto(f.field, "kept"));
      await stage(app, f.host, "recording");
      await app.until(`${live(f.host)} === 'recording'`, 10_000);
      assert.equal(await app.run(focusOn(`document.querySelector('.u-sheet.mbi-sheet')`)), true, "the focus is on the sheet, off the bar");
      console.log(`notice sheet before Escape: ${J(await app.run(`[...document.querySelectorAll('[role="dialog"], [role="menu"], [role="listbox"], [data-slot="popover-content"], .upop, [popover]')].filter((e) => e.getClientRects().length > 0).map((e) => (e.className || e.tagName) + '|' + (e.getAttribute('role') ?? '') + '|' + (e.contains(${f.host}) ? 'holds-bar' : (e.compareDocumentPosition(${f.host}) & 4 ? 'before' : 'after')))`))}`);
      await escape(app);
      await app.until(`${live(f.host)} === null`, 5_000);
      await sleep(300);
      assert.equal(await app.run(`!!document.querySelector('.u-sheet.mbi-sheet') && ${f.field}?.value`), "kept", "the sheet, the comment and its words stay");
    }

    step("a spoken comment on notice A, the sheet closed, then a typed one on notice B: B goes unsigned");
    {
      await app.run(`(() => { if (window.__ncSent) return true; window.__ncSent = []; const real = Worker.prototype.postMessage; Worker.prototype.postMessage = function (m, ...rest) { try { const j = JSON.stringify(m); if (j && j.includes('"thread.send"')) window.__ncSent.push(j); } catch {} return real.call(this, m, ...rest); }; return true; })()`);
      const a = await L.openNotice(app, s);
      await app.run(typeInto(a.field, ""));
      await stage(app, a.host, "recording");
      await stage(app, a.host, null, "spoken on A");
      await app.until(`(${a.field}?.value ?? '').includes('spoken on A')`, 5_000);
      // Escape folds the comment, the next closes the sheet: A's comment never sent.
      await app.until(`document.activeElement === ${a.field}`, 5_000);
      await escape(app);
      await app.until(`!document.querySelector('.u-sheet.mbi-sheet .nc-box')`, 5_000);
      await escape(app);
      await app.until(`!document.querySelector('.u-sheet.mbi-sheet')`, 5_000);
      const sentBefore = await app.run(`window.__ncSent.length`);
      const b = await L.openNotice(app, { project: s.project });
      await app.run(`${b.field}.focus()`);
      await app.run(typeInto(b.field, "Ship it"));
      await app.run(`[...${b.host}.querySelectorAll('.nc-acts button')].find((x) => /^Send/.test(x.textContent.trim())).click()`);
      await app.until(`window.__ncSent.length > ${sentBefore}`, 15_000);
      const sent = await app.run(`window.__ncSent.at(-1)`);
      assert.ok(sent.includes("Ship it"), sent.slice(0, 300));
      assert.ok(!sent.includes(SIG.slice(1, 40)), `typed words go unsigned: ${sent.slice(0, 400)}`);
      assert.ok(!sent.includes("spoken on A"), "A's words never went");
      await L.setWidth(app, 1440);
    }

    step("a note on a view in full screen: Escape drops the recording (full screen stays), with the focus in the bar or off it; then the note; then full screen");
    {
      const id = rows(app.hub, "ask").find((x) => x.title === s.view)?.id;
      const view = await L.openAskView(app, id);
      const FULL_BTN = `${view}?.querySelector('.vhv .vtb button[aria-label="Full screen"]')`;
      await app.until(`!!${FULL_BTN}`, 20_000);
      await app.run(`${FULL_BTN}.click()`);
      const full = `document.querySelector('.vhv-scrim > .vhv.vfull')`;
      // Settled (its page handed to the frame, the focus on Done), as a member finds it, before a Pick.
      await app.until(`!!${full}?.querySelector('iframe') && document.activeElement === ${full}.querySelector('.vhv-close')`, 15_000);
      const noteBtn = `${full}?.querySelector('.vpk .lk')`;
      await app.until(`!!${noteBtn}`, 10_000);
      await app.run(`${noteBtn}.click()`);
      await app.until(`${noteBtn}.getAttribute('aria-pressed') === 'true'`);
      // The heading picked in the view's own page (a sandboxed frame, a target of its own): pressed again until the note
      // opens, as a frame still starting may not have heard the Pick yet.
      for (let i = 0; i < 6 && !(await app.run(`!!${full}?.querySelector('form.cmb textarea')`)); i++) {
        await sleep(500);
        if ((await app.run(`${noteBtn}?.getAttribute('aria-pressed')`)) !== "true") await app.run(`${noteBtn}.click()`);
        await L.inViewFrames(app, `(() => { const h = document.querySelector('h1'); if (h) h.click(); return !!h; })()`);
        await app.until(`!!${full}.querySelector('form.cmb textarea')`, 1_500).catch(() => {});
        if (await app.run(`!!${full}?.querySelector('form.cmb textarea')`)) break;
        // And a real press on the heading, where the frame draws it (16px in, its first line).
        const at = await app.run(`(() => { const r = ${full}.querySelector('iframe').getBoundingClientRect(); return { x: Math.round(r.left + 40), y: Math.round(r.top + 30) }; })()`);
        for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
        await app.until(`!!${full}.querySelector('form.cmb textarea')`, 1_500).catch(() => {});
      }
      await app.until(`!!${full}.querySelector('form.cmb textarea')`, 5_000);
      const host = `${full}?.querySelector('form.cmb')`;
      const field = `${full}?.querySelector('form.cmb textarea')`;
      await app.run(`${field}.focus()`);
      // Focus in the bar.
      await stage(app, host, "recording");
      await app.until(`${live(host)} === 'recording' && !!${host}.querySelector('.vcb').contains(document.activeElement)`, 10_000);
      await escape(app);
      await app.until(`${live(host)} === null`, 5_000);
      await sleep(300);
      assert.equal(await app.run(`!!${full} && !!${host}`), true, "Escape #1: the recording went; full screen and the note stay");
      // Focus off the bar (on the page).
      await stage(app, host, "recording");
      await app.until(`${live(host)} === 'recording'`, 10_000);
      assert.equal(await app.run(focusOn(full)), true, "the focus is on full screen, off the bar");
      await escape(app);
      await app.until(`${live(host)} === null`, 5_000).catch(async () => {
        const seen = await app.run(`[...document.querySelectorAll('[role="dialog"], [role="menu"], [role="listbox"], [data-slot="popover-content"], .upop, [popover]')].filter((e) => e.getClientRects().length > 0).map((e) => (e.className || e.tagName) + '|' + (e.getAttribute('role') ?? '') + '|' + (e.contains(${host}) ? 'holds-bar' : (e.compareDocumentPosition(${host}) & 4 ? 'before' : 'after')))`);
        throw new Error(`Escape off the bar in full screen left the recording on; overlays: ${J(seen)}; focus: ${await app.run(`document.activeElement?.className`)}`);
      });
      await sleep(300);
      assert.equal(await app.run(`!!${full} && !!${host}`), true, "off the bar too: full screen and the note stay");
      // Then the note (empty), then full screen: one step at a time.
      await app.until(`document.activeElement === ${field}`, 5_000);
      await escape(app);
      await app.until(`!${host}`, 5_000);
      assert.equal(await app.run(`!!${full}`), true, "Escape #2 closes the empty note alone");
      await escape(app);
      await app.until(`!document.querySelector('.vhv.vfull')`, 5_000);
      assert.equal(askOf(id)?.state, "open", "the ask stays open");
    }
  } finally {
    await app.close();
  }
});
