// A title-only notice in its sheet (`NoticeDetailSheet`, itm_01MA5F9SZMTJZ94AAZ60CAFR66): a notice that is one line —
// every hub `rule-use:` notice is — has no words under its head, so the sheet closes up on its actions (`mbi-solo`)
// rather than keep the room a body would fill. A notice with words keeps that room, and one with many words scrolls
// its body behind the actions. Measured on every surface the sheet is drawn on: the desktop (1200x900, a mouse; a window of 1240 and over opens it beside the list instead, `shell/inboxSplit.ts`), the
// tablet (834x1194, a finger) and the phone (390x844, a finger), Dark and Light. A comment box opened on a
// title-only notice takes its room back (`mbi-solo` lifts while it is drawn) and gives it up again once Escape folds it;
// where the hub offers the reply line (`asks_notices_ux_v2`), the line is in the foot from the start and the sheet stays closed up.
// And when it was sent, opened eight days on: under a finger (the iPad as the phone) the moment itself ("15 Dec, 14:03"),
// under a mouse the list's own words (the day) with the moment in their tooltip; left to right and right to left.
//
// With NOTICE_SOLO_SHOTS=<folder> it keeps each sheet's picture (UI Quality Gate Step 3), and with NOTICE_SOLO_B64=1
// prints each as a small JPEG on one `IMG:<name>.jpg:<base64>` line, so the pictures outlive a sandbox.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const SHOTS = process.env.NOTICE_SOLO_SHOTS ? resolve(process.env.NOTICE_SOLO_SHOTS) : null;
const B64 = process.env.NOTICE_SOLO_B64 === "1";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;
const FINGER = [
  { name: "hover", value: "none" },
  { name: "pointer", value: "coarse" },
  { name: "any-hover", value: "none" },
  { name: "any-pointer", value: "coarse" },
];
const DEVICES = [
  { name: "desktop", size: { width: 1200, height: 900, deviceScaleFactor: 0, mobile: false }, touch: false },
  { name: "tablet", size: { width: 834, height: 1194, deviceScaleFactor: 0, mobile: false }, touch: true },
  { name: "phone", size: { width: 390, height: 844, deviceScaleFactor: 2, mobile: true }, touch: true },
];

const SOLO = "A standing approval was used: Writing to people outside is fine";
const WORDS = "Backups finished on all three machines\n\nThe nightly snapshot took 6m 12s; nothing else to do.";
const LONG = ["Nightly export report", "", ...Array.from({ length: 60 }, (_, i) => `- shard ${i + 1} moved to \`cold-eu-2\``)].join("\n");

function seed(hub) {
  const name = "Solo sheet";
  const p = made(cmd(hub, "project.create", { name })) ?? rows(hub, "project").find((x) => x.name === name)?.id;
  assert.ok(p, "project made");
  const t = made(cmd(hub, "thread.create", { project: p, title: "Solo thread", harness: "claude-code" })) ?? rows(hub, "thread").find((x) => x.title === "Solo thread")?.id;
  assert.ok(t, "thread made");
  const post = (text, key) => {
    cmd(hub, "notice.post", { project: p, thread: t, text, key }, t);
    const n = rows(hub, "notice").find((x) => x.text === text);
    assert.ok(n, `${key} posted`);
    return n.id;
  };
  // Oldest first, so the title-only notice leads the list.
  const long = post(LONG, "ns-long");
  const words = post(WORDS, "ns-words");
  const solo = post(SOLO, "ns-solo");
  return { project: p, solo, words, long };
}

/** The open sheet, measured: its head, its who-and-when line, its body and the top of its actions. */
const MEASURE = `(() => {
  const s = document.querySelector('.u-sheet.mbi-sheet');
  if (!s) return null;
  const r = (e) => (e ? e.getBoundingClientRect() : null);
  // The head's title words, not its box: the box keeps its own padding under them.
  const head = r(s.querySelector('.u-sheet-h > h2')), meta = r(s.querySelector('.u-sheet-b > .mbi-sm')), body = s.querySelector('.u-sheet-b');
  const words = r(s.querySelector('.mbi-words'));
  const btns = [...s.querySelectorAll('.u-sheet-f button')].map(r);
  const foot = Math.min(...btns.map((b) => b.top));
  const sheet = r(s);
  const at = s.querySelector('.mbi-sm > time.mbi-at'), when = r(at);
  // Where each of its characters is drawn, first to last: right to left, words left to the page's order change places.
  const text = document.createTreeWalker(at, NodeFilter.SHOW_TEXT).nextNode();
  const xs = [...text.data].map((_, i) => { const g = document.createRange(); g.setStart(text, i); g.setEnd(text, i + 1); return g.getBoundingClientRect(); }).filter((b) => b.width > 0).map((b) => b.left);
  // How far each line's words are from the start of where it should be, by the direction: the title's on the body's own line, who
  // sent it from the mark before it, the first of its words in the body.
  const rtl = getComputedStyle(s).direction === 'rtl';
  const said = (e) => { const g = document.createRange(); g.selectNodeContents(e); return g.getBoundingClientRect(); };
  const from = (w, b) => Math.round(rtl ? b.right - w.right : w.left - b.left);
  const who = said(s.querySelector('.mbi-who')), mark = r(s.querySelector('.mbi-sm > .mbi-pi')), h2 = s.querySelector('.u-sheet-h > h2');
  const p = s.querySelector('.mbi-words p') ?? s.querySelector('.mbi-words');
  return {
    titleStart: from(said(h2), mark), whoFromMark: Math.round(rtl ? mark.left - who.right : who.left - mark.right), wordsStart: p ? from(said(p), r(p)) : null,
    when: at.textContent.trim(), tip: at.title, whenInOrder: xs.length > 1 && xs.every((x, i) => i === 0 || x > xs[i - 1]), whenLines: at.getClientRects().length, whenIn: when.left >= sheet.left && when.right <= sheet.right,
    solo: s.classList.contains('mbi-solo'),
    words: !!words,
    headGap: Math.round(meta.top - head.bottom),
    footGap: Math.round(foot - (words ? words.bottom : meta.bottom)),
    metaToFoot: Math.round(foot - meta.bottom),
    scrolls: body.scrollHeight > body.clientHeight + 1,
    // What a failure needs to say: the body's own box, and whether this Chrome counts as a finger's.
    box: [body.clientHeight, body.scrollHeight], coarse: matchMedia('(any-hover: none), (pointer: coarse)').matches,
    sheetTop: Math.round(sheet.top), sheetBottom: Math.round(sheet.bottom), sheetH: Math.round(sheet.height), vh: innerHeight,
    buttons: btns.length,
    // What a finger reaches of Copy ID, up and down from its middle.
    copy: (() => { const b = s.querySelector('.mbi-cp'), q = r(b), x = q.left + q.width / 2, y = q.top + q.height / 2, on = (d) => b.contains(document.elementFromPoint(x, y + d)); let n = on(0) ? 1 : 0; for (let d = 1; on(d); d++) n++; for (let d = 1; on(-d); d++) n++; return n; })(),
  };
})()`;

for (const line of [true, false])
test(`a title-only notice's sheet closes up on its actions; one with words keeps its room and scrolls when long — desktop, tablet, phone, Dark and Light${line ? "" : "; answered through Comment"}`, { timeout: 900_000 }, async (t) => {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(had || "{}"), PILL_HUB_FEATURES: line ? "asks_notices_ux_v2" : "-asks_notices_ux_v2" });
  t.after(() => {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  });
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  // A mouse for the desktop, said to Chrome as it starts (left to itself, a headless one may have none); touch emulation is a
  // finger over it on the tablet and the phone.
  const app = await openApp({ width: 1200, height: 900, hover: true, signal: t.signal });
  const measured = {};
  try {
    const s = seed(app.hub);
    for (const d of DEVICES) {
      await app.send("Emulation.setDeviceMetricsOverride", d.size);
      await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      for (const [mode, theme] of [
        ["ink", "dark"],
        ["paper", "light"],
      ]) {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
        await app.send("Emulation.setEmulatedMedia", { features: d.touch ? FINGER : [] });
        await app.run(`(window.__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } }), true)`);
        const phone = d.name === "phone";
        const face = (id) => (phone ? `document.querySelector('.main.mbi li.mbi-no[data-notice-id=${J(id)}] > .mbi-face')` : `document.querySelector('.main.akn li.akno[data-notice-id=${J(id)}] > .akno-face')`);
        if (phone) {
          await app.until(`!!document.querySelector('.main.mbi #mbi-tab-notices')`, 20_000);
          await app.run(`(document.querySelector('.main.mbi #mbi-tab-notices').click(), true)`);
        }
        await app.until(`!!${face(s.solo)} && !!${face(s.words)} && !!${face(s.long)}`, 20_000);
        const open = async (id, kind) => {
          await app.run(`${face(id)}.click()`);
          await app.until(`!!document.querySelector('.u-sheet.mbi-sheet .u-sheet-f button')`, 10_000);
          await app.run(`Promise.race([Promise.all(document.getAnimations().map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
          await sleep(250);
          const m = await app.run(MEASURE);
          const name = `${d.name}-${theme}-${kind}`;
          measured[name] = m;
          if (SHOTS) {
            await app.shot(join(SHOTS, `${name}.png`));
            if (B64) {
              const v = await app.run(`({ w: innerWidth, h: innerHeight, dpr: devicePixelRatio })`);
              const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: Number(process.env.NOTICE_SOLO_Q ?? 50), clip: { x: 0, y: 0, width: v.w, height: v.h, scale: 1 / v.dpr } });
              console.log(`IMG:${name}.jpg:${g.data}`);
            }
          }
          await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true`);
          await app.until(`!document.querySelector('.u-sheet.mbi-sheet')`, 5_000);
          await sleep(300);
          return { m, tag: `${name}: ${J(m)}` };
        };

        // Title-only: no body, the who-and-when line stands on the actions, about the head's own gap over it — never
        // the 32-44px of dead room a body's margins left (12 under the line, 12-20 under the body, 8-12 over the foot).
        const solo = await open(s.solo, "solo");
        assert.ok(solo.m.solo && !solo.m.words, `a title-only notice draws no body and closes up: ${solo.tag}`);
        assert.ok(solo.m.metaToFoot >= 8 && solo.m.metaToFoot <= 20, `its actions stand on its line, no dead gap: ${solo.tag}`);
        assert.ok(Math.abs(solo.m.metaToFoot - solo.m.headGap) <= 12, `balanced over and under the line: ${solo.tag}`);
        assert.ok(!solo.m.scrolls, `nothing to scroll: ${solo.tag}`);
        assert.equal(solo.m.coarse, d.touch, `drawn for its own pointer: ${solo.tag}`);
        assert.ok(solo.m.copy >= (d.touch ? 43 : 24), `Copy ID, a finger's 44: ${solo.tag}`);

        // A comment box on the title-only notice: drawn, the sheet takes its room back around it; folded by Escape
        // (the sheet stays open), it closes up on its actions again.
        await app.run(`${face(s.solo)}.click()`);
        await app.until(`!!document.querySelector('.u-sheet.mbi-sheet.mbi-solo .u-sheet-f button')`, 10_000);
        await app.run(`Promise.race([Promise.all(document.getAnimations().map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
        if (line) {
          // Written in, the line grows the foot, never the body: still closed up; Escape leaves the line, the sheet and its words stay.
          const LINE = `document.querySelector('.u-sheet.mbi-sheet .u-sheet-f .nc-line textarea')`;
          await app.run(`(${LINE}.focus(), true)`);
          await app.send("Input.insertText", { text: "Thanks, noted" });
          await sleep(250);
          const written = await app.run(MEASURE);
          const wtag = `${d.name}-${theme}-line: ${J(written)}`;
          measured[`${d.name}-${theme}-line`] = written;
          assert.ok(written.solo && !written.words && written.metaToFoot >= 8 && written.metaToFoot <= 20, `closed up on the line being written: ${wtag}`);
          assert.ok(written.sheetTop >= 0 && written.sheetBottom <= written.vh, `inside the screen: ${wtag}`);
          for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
          await app.until(`document.activeElement !== ${LINE} && ${LINE}?.value === 'Thanks, noted'`, 5_000);
        } else {
          await app.run(`[...document.querySelectorAll('.u-sheet.mbi-sheet .u-sheet-f button')].find((b) => b.textContent.trim() === 'Comment').click()`);
          await app.until(`!!document.querySelector('.u-sheet.mbi-sheet .nc-box textarea')`, 5_000);
          await sleep(250);
          const boxed = await app.run(`(() => {
            const s = document.querySelector('.u-sheet.mbi-sheet');
            const meta = s.querySelector('.u-sheet-b > .mbi-sm').getBoundingClientRect(), box = s.querySelector('.nc-box').getBoundingClientRect();
            const foot = Math.min(...[...s.querySelectorAll('.u-sheet-f button')].map((b) => b.getBoundingClientRect().top));
            return { solo: s.classList.contains('mbi-solo'), boxH: Math.round(box.height), metaToBox: Math.round(box.top - meta.bottom), boxToFoot: Math.round(foot - box.bottom) };
          })()`);
          const btag = `${d.name}-${theme}-comment: ${J(boxed)}`;
          measured[`${d.name}-${theme}-comment`] = boxed;
          assert.ok(!boxed.solo && boxed.boxH > 0, `the comment box drawn, the sheet no longer closed up: ${btag}`);
          assert.ok(boxed.metaToBox >= 16 && boxed.boxToFoot >= 16, `room over and under the comment box: ${btag}`);
          await app.run(`(document.querySelector('.u-sheet.mbi-sheet .nc-box textarea').focus(), true)`);
          for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
          await app.until(`!document.querySelector('.u-sheet.mbi-sheet .nc-box') && !!document.querySelector('.u-sheet.mbi-sheet.mbi-solo')`, 5_000);
          await sleep(250);
          const folded = await app.run(MEASURE);
          const ftag = `${d.name}-${theme}-comment-folded: ${J(folded)}`;
          measured[`${d.name}-${theme}-comment-folded`] = folded;
          // Under a finger 20: Copy ID's own 44 reaches down to the actions.
          assert.ok(folded.solo && !folded.words && folded.metaToFoot >= 12 && folded.metaToFoot <= (d.touch ? 20 : 16), `folded by Escape, the sheet open and closed up again: ${ftag}`);
        }
        await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true`);
        await app.until(`!document.querySelector('.u-sheet.mbi-sheet')`, 5_000);
        await sleep(300);

        // With words: the body's own room under them, as before.
        const words = await open(s.words, "words");
        assert.ok(!words.m.solo && words.m.words, `a notice with words keeps its body: ${words.tag}`);
        assert.ok(words.m.footGap >= 16, `its words keep their room over the actions: ${words.tag}`);
        assert.ok(words.m.sheetH > solo.m.sheetH, `taller than the title-only sheet: ${words.tag} vs ${solo.tag}`);

        // Eight days on (the page's clock alone, moved for as long as the sheet is open): the day a mouse reads, with the
        // moment in its tooltip; a finger has no tooltip, so it reads the moment.
        await app.run(`(() => { const now = Date.now; globalThis.__now = now; Date.now = () => now.call(Date) + 8 * 864e5; return true; })()`);
        try {
          for (const way of ["ltr", "rtl"]) {
            if (way === "rtl") await app.run(`document.documentElement.dir = 'rtl'; true`);
            const late = await open(s.words, way === "rtl" ? "week-old-rtl" : "week-old");
            const want = d.touch ? /^\d{1,2} [A-Z][a-z]{2}( \d{4})?, \d{2}:\d{2}$/ : /^\d{1,2} [A-Z][a-z]{2}( \d{4})?$/;
            assert.match(late.m.when, want, `when, ${d.touch ? "the moment itself" : "the day"}: ${late.tag}`);
            assert.match(late.m.tip, /^[A-Z][a-z]{2}, \d{1,2} [A-Z][a-z]{2} \d{4}, \d{2}:\d{2}:\d{2}$/, `the moment in full in its tooltip: ${late.tag}`);
            assert.ok(late.m.whenInOrder, `its words drawn in their own order, ${way}: ${late.tag}`);
            assert.deepEqual([late.m.titleStart, late.m.whoFromMark, late.m.wordsStart], [0, 8, 0], `${way}: the title and its words on one line at the start, who sent it beside its mark: ${late.tag}`);
            assert.ok(late.m.whenLines === 1 && late.m.whenIn, `on one line, inside the sheet: ${late.tag}`);
          }
        } finally {
          await app.run(`document.documentElement.removeAttribute('dir'); Date.now = globalThis.__now; true`);
        }

        // Many words: the body scrolls behind the actions, the sheet inside the screen.
        const long = await open(s.long, "long");
        assert.ok(!long.m.solo && long.m.words && long.m.scrolls, `a long notice's body scrolls: ${long.tag}`);
        assert.ok(long.m.sheetTop >= 0 && long.m.sheetBottom <= long.m.vh + 1 && long.m.buttons >= 1, `its sheet and actions inside the screen: ${long.tag}`);
      }
    }
  } finally {
    await app.close();
    if (SHOTS) writeFileSync(join(SHOTS, "measured.json"), J(measured, null, 2));
    console.log(`NOTICE_SOLO_MEASURED ${J(measured)}`);
  }
});
