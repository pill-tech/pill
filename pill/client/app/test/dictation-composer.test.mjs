// The composer while the member speaks, and a dictated message once sent (waves/active #19297), against a real hub
// (demo/run.mjs) at 1440 and 390: the recording takes the row of controls over, the words typed before it in view above
// it, Escape cancels and Enter in the bar finishes, the words landed mark the draft Dictated (its ×
// takes the mark off), Send signs the words for the agent (the signature after the words and never in the title), and
// the sent bubble shows the Dictated mark, never the signature, with its word a press away. The recording is staged
// (`__pill.dictation.stage`) with a stand-in voice: no microphone in a headless Chrome.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const SIG = "[Sent with dictation — transcribed from speech; infer obvious speech-to-text typos or homophones from context and clarify anything ambiguous.]";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("dictation takes the composer over, signs what is sent, and marks the bubble", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Dictation", harness: "claude-code" }).answer`);
    assert.ok(made.ok, J(made));
    const T = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${J(T)})`);
    // Kept before the page loads again: the page reads its drafts once.
    await app.run(`(localStorage.setItem('pill:draft:' + ${J(T)}, 'typed first'), true)`);
    await app.run(`location.reload()`).catch(() => {});
    await sleep(800);
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(T)} } })`);
    await app.until(`!!document.querySelector('form.comp [data-mic]') && (document.querySelector('form.comp .rte')?.textContent ?? '').includes('typed first')`, 20_000);
    await app.run(`__pill.dictation.levels("demo")`);

    // Recording: the bar takes the row of controls; the field stays over it, in view, with its words.
    assert.equal(await app.run(`__pill.dictation.stage("recording")`), true);
    await app.until(`!!document.querySelector('form.comp.comp-rec[data-voice-phase=recording] .vcb canvas.vcb-wave')`);
    await sleep(400);
    const rec = await app.run(`(() => {
      const f = document.querySelector('form.comp');
      const rte = f.querySelector('.rte-w');
      const shown = (sel) => { const e = f.querySelector(sel); return !!e && getComputedStyle(e).display !== 'none'; };
      const c = f.querySelector('.vcb-wave');
      const w = rte.getBoundingClientRect(), v = f.querySelector('.vcb').getBoundingClientRect();
      return { rte: !!rte, shown: w.height > 0 && getComputedStyle(rte).visibility === 'visible' && getComputedStyle(rte).opacity === '1', above: Math.round(v.top - w.bottom), chips: shown('.comp-r'), words: rte.textContent, send: shown('.sendc'), tools: shown('.tools'), mic: shown('.vb'),
        canvas: [c.width, c.height, Math.round(c.getBoundingClientRect().width)], timer: f.querySelector('.vcb-time')?.textContent, done: !f.querySelector('.vcb-done').disabled,
        focus: !!document.activeElement?.closest?.('.vcb') };
    })()`);
    assert.ok(rec.rte && rec.shown && rec.above >= -1, `the words in view over the wave: ${J(rec)}`);
    assert.ok(rec.words.includes("typed first"), J(rec));
    assert.deepEqual([rec.send, rec.tools, rec.mic, rec.chips], [false, false, false, false], "Attach, the chips, the mic and Send step aside");
    assert.ok(rec.canvas[0] >= rec.canvas[2] && rec.canvas[2] > 200, `the wave fills the row: ${J(rec.canvas)}`);
    assert.match(rec.timer, /^0:0\d$/);
    assert.ok(rec.done);
    assert.equal(rec.focus, true, "the focus is in the bar");
    // The wave is drawn: some of its pixels are ink.
    const inked = await app.run(`(() => { const c = document.querySelector('.vcb-wave'); const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let n = 0; for (let i = 3; i < d.length; i += 4) if (d[i] > 0) n++; return n; })()`);
    assert.ok(inked > 200, `inked pixels ${inked}`);

    // Escape cancels at once: the row comes back with the typed words.
    await app.run(`(document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.until(`!document.querySelector('form.comp.comp-rec') && !document.querySelector('.vcb')`);
    assert.ok(await app.run(`getComputedStyle(document.querySelector('form.comp .rte-w')).display !== 'none' && document.querySelector('form.comp .rte').textContent.includes('typed first')`));

    // Escape meant for an overlay is the overlay's: the thread's menu opened while it records closes, the recording goes on.
    await app.run(`__pill.dictation.stage("recording")`);
    await app.until(`!!document.querySelector('form.comp.comp-rec .vcb')`);
    const overlay = `[...document.querySelectorAll('[role="dialog"], [role="menu"], [role="listbox"], [data-slot="popover-content"], .upop')].some((e) => e.getClientRects().length > 0)`;
    await app.run(`(document.querySelector('.app.r27>.th>.thh [aria-label=More]').click(), true)`);
    await app.until(overlay);
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!(${overlay})`);
    await sleep(200);
    assert.ok(await app.run(`!!document.querySelector('form.comp.comp-rec[data-voice-phase=recording]')`), "the recording went on under the menu's Escape");
    // Then Escape, with nothing open, cancels it.
    await app.run(`document.querySelector('.vcb').focus()`);
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!document.querySelector('form.comp.comp-rec')`);

    // Enter in the bar finishes (staged: written down next), Cancel still drops it while it is.
    await app.run(`__pill.dictation.stage("recording")`);
    await app.until(`!!document.querySelector('.vcb .vcb-done:not(:disabled)')`);
    await app.run(`(() => { const b = document.querySelector('.vcb'); b.focus(); b.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`document.querySelector('form.comp')?.dataset.voicePhase === 'working' && document.querySelector('.vcb .vcb-st')?.textContent === 'Transcribing…'`);
    // The composer sends: while it is written down its tick is Send, enabled (waves/active #50045); Cancel still drops it.
    assert.ok(await app.run(`!!document.querySelector('.vcb .vcb-done.vcb-send:not(:disabled)') && !document.querySelector('.vcb .vcb-cancel').disabled`));

    // The words land: the draft is Dictated, the pill in the picker's row; its × takes the mark off, a new landing puts it back.
    await app.run(`(() => { const m = document.querySelector('form.comp [data-mic]').dataset.mic; return __pill.dictation.stage(null, { who: m, text: 'ship the fix tonight' }); })()`);
    await app.until(`!!document.querySelector('form.comp .comp-r .vcd-pill') && document.querySelector('form.comp .rte').textContent.includes('ship the fix tonight')`);
    // Given while it was still written down, the words land in the field, which takes the focus back.
    await app.until(`!!document.activeElement?.closest?.('form.comp .rte-w')`, 3_000);
    assert.equal(await app.run(`localStorage.getItem('pill:dictated:' + ${J(T)})`), "1", "kept with the draft");
    await app.run(`(document.querySelector('form.comp .vcd-x').click(), true)`);
    await app.until(`!document.querySelector('form.comp .vcd-pill')`);
    assert.equal(await app.run(`localStorage.getItem('pill:dictated:' + ${J(T)})`), null);
    await app.run(`(() => { const m = document.querySelector('form.comp [data-mic]').dataset.mic; __pill.dictation.stage("recording", { who: m }); return __pill.dictation.stage(null, { who: m, text: 'and the notes' }); })()`);
    await app.until(`!!document.querySelector('form.comp .vcd-pill')`);

    // Send: the words go signed, the signature last; the draft and its mark are cleared.
    await app.run(`(() => { window.__sent = []; const p = __pill.the(); if (!p.__dictSpy) { const o = p.send.bind(p); p.__dictSpy = true; p.send = (n, a, x) => (/^thread\\.(send|steer|send_attached)$/.test(n) && window.__sent.push({ n, text: a?.text }), o(n, a, x)); } return true; })()`);
    await app.run(`(document.querySelector('form.comp button.snd').click(), true)`);
    await app.until(`window.__sent.length > 0`);
    const sent = await app.run(`window.__sent[0]`);
    assert.ok(sent.text.endsWith(`\n\n${SIG}`), J(sent));
    assert.ok(sent.text.includes("typed first") && sent.text.includes("ship the fix tonight") && sent.text.indexOf("and the notes") < sent.text.indexOf(SIG), J(sent));
    assert.equal(sent.text.split(SIG).length, 2, "signed once");
    await app.until(`!document.querySelector('form.comp .vcd-pill') && !localStorage.getItem('pill:dictated:' + ${J(T)})`);

    // The bubble: its words without the signature, the Dictated mark at its foot, clear of the time row; a press opens its word.
    await app.until(`!!document.querySelector('.th .msgs article.me > .me-b > .me-b-dict .me-dict')`, 20_000);
    const b = await app.run(`(() => {
      const me = [...document.querySelectorAll('.th .msgs article.me')].find((e) => e.querySelector('.me-dict'));
      const r = (e) => e.getBoundingClientRect();
      const d = r(me.querySelector('.me-dict')), t = r(me.querySelector('.me-tl')), bub = r(me.querySelector(':scope > .me-b'));
      return { text: me.innerText, overlap: !(d.right <= t.left || t.right <= d.left || d.bottom <= t.top || t.bottom <= d.top), opacity: getComputedStyle(me.querySelector('.me-dict')).opacity, inBubble: d.top >= bub.top && d.bottom <= bub.bottom && d.left >= bub.left && d.right <= bub.right, rowOut: !!me.querySelector(':scope > .me-tl'), foot: !!me.querySelector('.me-foot') };
    })()`);
    assert.ok(b.inBubble, "the mark inside its bubble");
    assert.ok(b.rowOut && !b.foot, "the row under the bubble, a typed message's; no foot of its own");
    assert.ok(!b.text.includes("Sent with dictation —") && !b.text.includes("homophones"), b.text);
    assert.ok(b.text.includes("ship the fix tonight"));
    assert.equal(b.overlap, false);
    assert.equal(b.opacity, "1", "always shown, never only on hover");
    await app.run(`(document.querySelector('.th .msgs article.me .me-dict').click(), true)`);
    await app.until(`!!document.querySelector('.dict-pop')`);
    const pop = await app.run(`document.querySelector('.dict-pop').innerText`);
    assert.match(pop, /Sent with dictation/);
    assert.match(pop, /agent was told this message was spoken/);
    // The thread's title is never the signature.
    assert.ok(!(await app.run(`String(__pill.the().row('thread', ${J(T)})?.title ?? '')`)).includes("dictation"));

    // Edit: the field holds the words alone. The bubble drawn as sent at once carries only a stand-in for Edit (a span);
    // the real button comes with the hub's copy of the message, while the thread is not settled.
    await app.run(`(document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`);
    const edit = `[...document.querySelectorAll('.th .msgs article.me:not(.me-snt)')].find((e) => e.querySelector('.me-dict'))?.querySelector('button.me-edit')`;
    await app.until(`!!(${edit})`, 30_000);
    await app.run(`((${edit}).click(), true)`);
    await app.until(`!!document.querySelector('.me-ed-t')`);
    const v = await app.run(`document.querySelector('.me-ed-t').value`);
    assert.ok(!v.includes("dictation") && v.includes("ship the fix tonight"), v);
    await app.run(`(document.querySelector('.me-ed-a .btn:not(.pri)').click(), true)`);

    // At 390, the pill and the mark stay on the screen.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.run(`location.reload()`).catch(() => {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('form.comp [data-mic]')`, 30_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(T)} } })`);
    await app.until(`!!document.querySelector('.th .msgs article.me .me-dict')`, 20_000);
    await app.run(`__pill.dictation.levels("demo")`);
    await app.run(`(() => { const m = document.querySelector('form.comp [data-mic]').dataset.mic; __pill.dictation.stage("recording", { who: m }); return true; })()`);
    await app.until(`!!document.querySelector('form.comp.comp-rec .vcb')`);
    const phone = await app.run(`(() => { const v = document.querySelector('.vcb').getBoundingClientRect(); const d = document.querySelector('.vcb .vcb-done').getBoundingClientRect(); return { right: v.right, vw: innerWidth, done: [d.width, d.height], over: document.documentElement.scrollWidth - innerWidth }; })()`);
    assert.ok(phone.right <= phone.vw && phone.over <= 0, J(phone));
    assert.deepEqual(phone.done, [44, 44]);
    await app.run(`__pill.dictation.stage(null)`);
  } finally {
    await app.close();
  }
});

// The page's frames, and the wave canvas's ResizeObserver deliveries, held back until `__held.release()`: what a slow or
// throttled host does by chance, done the same way on every host. `step()` runs the frames held so far, once each.
const HOLD = `(() => {
  const RO = window.ResizeObserver, raf = window.requestAnimationFrame, caf = window.cancelAnimationFrame;
  let held = true;
  // Kept on the window, so no two holds of a page give the same id: the page may still keep one from an earlier hold.
  window.__heldNext ??= -1;
  const late = [], frames = new Map(), real = new Map();
  window.ResizeObserver = class extends RO {
    constructor(cb) {
      super((entries, ro) => {
        const deliver = () => cb.call(ro, entries, ro);
        if (held && entries.some((e) => e.target.matches('.vcb-wave'))) late.push(deliver);
        else deliver();
      });
    }
  };
  // A held frame's id is negative: never one the browser gives.
  window.requestAnimationFrame = (cb) => (held ? (frames.set(window.__heldNext, cb), window.__heldNext--) : raf.call(window, cb));
  // Left in place by release(): an id not of this hold goes on to the earlier hold's own, which knows its real frame.
  window.cancelAnimationFrame = (id) => void (frames.delete(id) || caf.call(window, real.get(id) ?? id));
  window.__held = {
    step() {
      const t = performance.now();
      for (const id of [...frames.keys()]) {
        const cb = frames.get(id);
        frames.delete(id);
        cb?.(t);
      }
      return true;
    },
    release() {
      held = false;
      window.ResizeObserver = RO;
      window.requestAnimationFrame = raf;
      for (const deliver of late.splice(0)) deliver();
      for (const [id, cb] of frames) real.set(id, raf.call(window, cb));
      frames.clear();
      return true;
    },
  };
  return true;
})()`;

// The wave as drawn: the canvas's pixels, its layout box and its box on the screen, and its tallest bar in CSS pixels.
const WAVE = `(() => {
  const c = document.querySelector('.vcb-wave');
  const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
  let tallest = 0, inked = 0;
  for (let x = 0; x < c.width; x++) {
    let n = 0;
    for (let y = 0; y < c.height; y++) if (d[(y * c.width + x) * 4 + 3] > 0) n++;
    inked += n;
    tallest = Math.max(tallest, n);
  }
  return { px: [c.width, c.height], box: [c.clientWidth, c.clientHeight], want: [Math.round(c.clientWidth * devicePixelRatio), Math.round(c.clientHeight * devicePixelRatio)],
    onScreen: c.getBoundingClientRect().width, inked, tallest: tallest / devicePixelRatio };
})()`;

test("the wave's canvas has its real size from its first frame, however late the page's observers and frames", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Dictation size", harness: "claude-code" }).answer`);
    assert.ok(made.ok, J(made));
    const T = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${J(T)})`);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(T)} } })`);
    await app.until(`!!document.querySelector('form.comp [data-mic]')`, 20_000);

    const bar = async (phase, levels) => {
      await app.run(`__pill.dictation.levels(${levels})`);
      assert.equal(await app.run(`__pill.dictation.stage(${J(phase)})`), true);
      await app.until(`!!document.querySelector('form.comp.comp-rec[data-voice-phase=${phase}] .vcb-wave')`);
    };
    const down = async () => {
      await app.run(`__pill.dictation.stage(null)`);
      await app.run(`__pill.dictation.levels(null)`);
      await app.until(`!document.querySelector('.vcb')`);
    };
    const sized = (w) => {
      assert.ok(w.box[0] > 200, `the wave fills the row: ${J(w)}`);
      assert.deepEqual(w.px, w.want, `the canvas at its box's size, not the default 300x150: ${J(w)}`);
    };

    for (const [phase, levels] of [["starting", "null"], ["recording", '"demo"']])
      await t.test(`${phase}, with no observer delivered and no frame run`, async () => {
        await app.run(HOLD);
        try {
          await bar(phase, levels);
          const w = await app.run(WAVE);
          sized(w);
          assert.ok(w.inked > 200, `drawn: ${J(w)}`);
        } finally {
          await app.run(`__held.release()`);
          await down();
        }
      });

    await t.test("reduced motion, straight into recording: the first still frame has its bars", async () => {
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
      await app.run(HOLD);
      try {
        // Mounted with no stand-in voice, as with a real microphone (a stand-in's first frame measures by itself).
        await bar("recording", "null");
        await app.run(`__pill.dictation.levels(() => 1)`);
        await app.run(`__held.step()`);
        const w = await app.run(WAVE);
        sized(w);
        assert.ok(w.tallest > w.box[1] / 2, `a loud voice's bars, not the baseline ticks: ${J(w)}`);
      } finally {
        await app.run(`__held.release()`);
        await down();
        await app.send("Emulation.setEmulatedMedia", { features: [] });
      }
    });

    await t.test("a host scaled as the bar mounts: the canvas keeps its layout size", async () => {
      await app.run(`(document.querySelector('form.comp').style.transform = 'scale(0.5)', true)`);
      try {
        await bar("recording", '"demo"');
        const w = await app.run(WAVE);
        assert.ok(w.onScreen < w.box[0] * 0.6, `the host is scaled: ${J(w)}`);
        sized(w);
      } finally {
        await app.run(`(document.querySelector('form.comp').style.transform = '', true)`);
        await down();
      }
    });

    await t.test("a frame id kept from an earlier hold cancels its own frame, never a later hold's", async () => {
      try {
        // In one go, so neither hold has a frame of the page's before these.
        const r = await app.run(`(() => {
          window.__ran = [];
          ${HOLD};
          const earlier = requestAnimationFrame(() => __ran.push('earlier'));
          __held.release();
          ${HOLD};
          const later = requestAnimationFrame(() => __ran.push('later'));
          cancelAnimationFrame(earlier);
          __held.step();
          return { earlier, later, ran: [...__ran] };
        })()`);
        assert.ok(r.earlier < 0 && r.later < r.earlier, `the ids go on from the earlier hold's: ${J(r)}`);
        assert.deepEqual(r.ran, ["later"], J(r));
      } finally {
        await app.run(`__held.release()`);
      }
      // The earlier frame was the browser's once released: two real frames on, it still has not run.
      await app.run(`(requestAnimationFrame(() => requestAnimationFrame(() => __ran.push('real'))), true)`);
      await app.until(`__ran.includes('real')`);
      assert.deepEqual(await app.run(`__ran`), ["later", "real"]);
    });
  } finally {
    await app.close();
  }
});
