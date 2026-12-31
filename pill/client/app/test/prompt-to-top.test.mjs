// Prompt-to-Top (Track #6, thread/promptAnchor.ts), as a person meets it: a message sent from the end of a long thread
// is put at the top of the thread's screen with room below it, and its reply unfolds down into that room while the
// screen stays still; once the reply fills the screen the screen parks (never chasing the end line by line) and Jump to
// latest is offered; Jump to latest takes the reader to the end and the thread follows it again; a thread opened again
// opens at its end. A steer sent while the reply streams is never held at the top: the end, the live words above it. A
// short reply finishing under its prompt moves nothing. A fold opened in the reply while its prompt is held keeps it held.
// A steer sent before the reply fills the screen lets go of the held prompt. Find revealing an earlier message lets go of a held prompt, never
// snapped back. Only the message's words come in moving (`me-in`), and not at all under reduced motion. Real input
// over the browser's own protocol, against a real hub, at a desktop's size with a mouse and a tablet's and a phone's
// under a finger, in Ink and Paper.
//
// PROMPT_TOP_SHOTS=<dir>: each size and mode drawn just after Send, parked mid-stream, steered, done, steered early and
// with a long run opened, with a manifest.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
/** What asks the stand-in node for a long reply streamed a few characters at a time (demo/seed.mjs `STREAM_ASK`). */
const STREAM_ASK = "show me a long stream";
const MSGS = `document.querySelector('.th .msgs')`;
const JUMP = `document.querySelector('.th .desk-dn')`;
const SHOTS = process.env.PROMPT_TOP_SHOTS ? resolve(process.env.PROMPT_TOP_SHOTS) : "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const manifest = { shots: [], checks: [] };

/** Where the thread stands now, and the message sent last (`mark`) on its screen. */
const STATE = (mark) => `(() => {
  const s = ${MSGS}, b = s.getBoundingClientRect();
  const me = [...s.querySelectorAll(':scope > article.me')].filter((a) => a.textContent.includes(${J(mark)})).pop();
  const r = me ? me.getBoundingClientRect() : null;
  return { top: Math.round(s.scrollTop), gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), h: s.scrollHeight, c: s.clientHeight, jump: !!${JUMP}, anchor: s.dataset.anchor ?? null, reach: !!s.querySelector(':scope > .th-reach[data-reach]'), meTop: r && Math.round(r.top - b.top), inset: Math.round(parseFloat(getComputedStyle(s).paddingTop)), pending: !!me?.dataset.pending, words: me ? getComputedStyle(me.querySelector('.me-b') ?? me).animationName : null };
})()`;

/** Every frame as it is about to be drawn (a resize watch fed a resize each frame), from here until `FRAMES_OFF`. */
const FRAMES_ON = (mark) => `(() => {
  const s = ${MSGS};
  if (!window.__pbox) {
    const box = (window.__pbox = document.createElement('div'));
    box.style.cssText = 'position:fixed;left:0;top:0;height:1px;width:1px;opacity:0;pointer-events:none';
    document.body.append(box);
    new ResizeObserver(() => {
      if (!window.__pon) return;
      const me = [...s.querySelectorAll(':scope > article.me')].filter((a) => a.textContent.includes(window.__pmark)).pop();
      // The first turn across the top of the screen and its place: what the reader reads there.
      const bt = s.getBoundingClientRect().top;
      const k = [...s.querySelectorAll(':scope > [data-k], :scope > article.me')].find((a) => a.getBoundingClientRect().bottom > bt + 1);
      window.__pf.push({ t: Math.round(performance.now()), top: Math.round(s.scrollTop), gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), h: s.scrollHeight, c: s.clientHeight, jump: !!${JUMP}, anchor: s.dataset.anchor ?? null, reach: s.querySelector(':scope > .th-reach')?.getAttribute('data-reach') ?? null, room: s.querySelector(':scope > .th-reach')?.offsetHeight ?? null, meTop: me ? Math.round(me.getBoundingClientRect().top - bt) : null, pend: me ? !!me.dataset.pending : null, k: k ? (k.dataset.k ?? k.dataset.pending ?? '?') : null, ky: k ? Math.round(k.getBoundingClientRect().top - bt) : null, n: s.children.length });
    }).observe(box);
  }
  window.__pmark = ${J(mark)};
  window.__pf = [];
  window.__pon = true;
  let n = 0;
  const tick = () => { window.__pbox.style.width = ((++n % 2) + 1) + 'px'; if (window.__pon) requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
  return true;
})()`;
const FRAMES_OFF = `(window.__pon = false, window.__pf.slice())`;

async function rest(hub, id) {
  for (let i = 0; i < 300; i++) {
    const t = rows(hub, "thread").find((x) => x.id === id);
    if (t && t.state !== "running" && t.state !== "queued" && !t.turn) return;
    if (i % 25 === 0) cmd(hub, "thread.interrupt", { thread: id });
    await sleep(200);
  }
  throw new Error(`the thread did not come to rest`);
}

/** The turn left to end on its own (a short reply), never stopped: at rest within a minute. */
async function ended(hub, id) {
  for (let i = 0; i < 300; i++) {
    const t = rows(hub, "thread").find((x) => x.id === id);
    if (t && t.state !== "running" && t.state !== "queued" && !t.turn) return;
    await sleep(200);
  }
  throw new Error(`the short reply did not end on its own`);
}

for (const vp of [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`a message sent is put at the top, its reply unfolds below and parks once it fills the screen; Jump to latest follows again (${vp.name} ${vp.width}x${vp.height}${vp.finger ? " touch" : ""})`, { timeout: 600_000 }, async (t) => {
    const app = await openApp({ width: vp.width, height: vp.height, signal: t.signal });
    const base = `http://127.0.0.1:${app.port}/`;
    const fails = [];
    try {
      const coarse = async () => {
        if (!vp.finger) return;
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      };
      const tap = async (expr) => {
        const p = await app.run(`(() => { const r = (${expr}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        if (vp.finger) {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        } else {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y });
          for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: "left", clickCount: 1 });
        }
      };
      /** The composer's words, typed as a person does. */
      const typeIn = async (text) => {
        await app.until(`!!document.querySelector('.th #msg')?.__api`, 10_000);
        await app.run(`(() => { const m = document.querySelector('.th #msg'); m.focus(); m.__api.focus(); return true; })()`);
        await app.send("Input.insertText", { text });
        await app.until(`document.querySelector('.th #msg').textContent.includes(${J(text)})`, 5_000);
      };
      const shot = async (file, what) => {
        if (!SHOTS) return;
        const g = await app.send("Page.captureScreenshot", { format: "png" });
        writeFileSync(join(SHOTS, file), Buffer.from(g.data, "base64"));
        manifest.shots.push({ file, what });
      };

      // A thread long enough to scroll, at rest.
      const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Prompt to top", harness: "claude-code" }).answer`);
      assert.equal(made.ok, true, J(made));
      const id = made.output.row.id;
      await app.until(`!!__pill.the().row('thread', ${J(id)})`);
      cmd(app.hub, "thread.send", { thread: id, text: `${STREAM_ASK} 600` });
      await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
      await app.until(`(() => { const s = ${MSGS}; return !!s && s.scrollHeight > s.clientHeight * 3; })()`, 180_000);
      await rest(app.hub, id);

      for (const mode of ["ink", "paper"]) {
        const tag = `${vp.name}-${mode}`;
        // Under reduced motion in Paper: the message comes in still.
        const reduce = mode === "paper";
        await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}` });
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .app') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        await coarse();
        await app.send("Emulation.setEmulatedMedia", {
          features: [
            ...(vp.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : []),
            { name: "prefers-reduced-motion", value: reduce ? "reduce" : "no-preference" },
          ],
        });

        step(`${tag}: a thread opened again opens at its end`);
        await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
        await app.until(`!!${MSGS} && location.hash.includes(${J(id)}) && ${MSGS}.querySelectorAll(':scope > [data-k]').length > 0`, 30_000);
        const opened = await app
          .until(`(() => { const s = ${MSGS}; const g = s.scrollHeight - s.clientHeight - s.scrollTop; return g <= 2 && !${JUMP} && !s.dataset.anchor && { gap: Math.round(g) }; })()`, 15_000)
          .catch(async () => app.run(STATE("")));
        manifest.checks.push({ tag, what: "opened at its end", ...opened });
        if (!(opened.gap <= 2 && !opened.jump && !opened.anchor)) fails.push({ tag, what: "opened at its end", opened });
        await sleep(800);

        step(`${tag}: a message sent from the end lands at the top of the screen`);
        const mark = `${STREAM_ASK} 600 (${vp.name}, ${mode}): walk me through every part, in order`;
        await app.until(`!!document.querySelector('.th #msg')?.__api`, 10_000);
        await app.run(`(() => { const m = document.querySelector('.th #msg'); m.focus(); m.__api.focus(); return true; })()`);
        await app.send("Input.insertText", { text: mark });
        await app.until(`document.querySelector('.th #msg').textContent.includes(${J(mark)})`, 5_000);
        await app.run(FRAMES_ON(mark));
        await tap(`document.querySelector('.th .sendc .snd')`);
        const landed = await app
          // Read between frames, a layout the resize watches have not answered yet can be caught: what is judged is a
          // settled frame (every frame drawn is judged below, from FRAMES_ON).
          .until(`(() => { const s = ${STATE(mark)}; return s.anchor === 'anchored' && s.meTop !== null && s.meTop >= 0 && s.meTop <= s.inset + 16 && s.gap <= 2 && !s.jump && s; })()`, 15_000)
          .catch(async () => app.run(STATE(mark)));
        manifest.checks.push({ tag, what: "sent: at the top", ...landed });
        if (!(landed.anchor === "anchored" && landed.meTop !== null && landed.meTop >= 0 && landed.meTop <= landed.inset + 16)) fails.push({ tag, what: "sent: the message at the top of the screen", landed });
        if (!(landed.gap <= 2 && !landed.jump)) fails.push({ tag, what: "sent: the room reaches the screen's foot, Jump to latest not offered", landed });
        // Only its words come in moving: not at all under reduced motion.
        // (Its copy, come in its place, comes in still: only the bubble drawn as sent is judged for the entrance.)
        if (reduce ? landed.words !== "none" : landed.pending && landed.words !== "me-in") fails.push({ tag, what: `sent: its words' entrance ${reduce ? "off under reduced motion" : "on"}`, words: landed.words, pending: landed.pending });
        await sleep(450);
        const sent = await app.run(STATE(mark));
        await shot(`prompt-top-sent-${tag}.png`, `${vp.name} ${mode}: right after Send, the message at the top with room below for its reply`);

        // A fold in the reply opened while it streams under the held prompt (a run of work, a thought: Review 2 P2-A):
        // the row opens down into the room, the prompt still held, and the reply still parks once it fills the screen
        // (judged in every frame below), never followed line by line.
        step(`${tag}: a fold in the streaming reply opened while its prompt is held: still held, then parks`);
        // A closed fold in the reply below the held prompt, on screen (never the last reply's, above it).
        const FOLD = `(() => {
          const s = ${MSGS}, b = s.getBoundingClientRect();
          const me = [...s.querySelectorAll(':scope > article.me')].filter((a) => a.textContent.includes(${J(mark)})).pop();
          if (!me) return null;
          const under = me.getBoundingClientRect().bottom;
          for (const a of s.querySelectorAll(':scope > article.ag')) {
            if (a.getBoundingClientRect().top < under) continue;
            const f = [...a.querySelectorAll('button[aria-expanded="false"]')].find((x) => { const r = x.getBoundingClientRect(); return r.height > 0 && r.top > b.top && r.bottom < b.bottom; });
            if (f) return f;
          }
          return null;
        })()`;
        const foldAt = await app.until(`(() => { const s = ${STATE(mark)}; return s.anchor === 'anchored' && !!(${FOLD}) && s; })()`, 8_000).catch(async () => ({ missing: true, ...(await app.run(STATE(mark))) }));
        if (foldAt.missing) fails.push({ tag, what: "fold: a fold in the reply to open while its prompt is held", foldAt });
        else {
          await tap(FOLD);
          await sleep(400);
          const afterFold = await app.run(STATE(mark));
          manifest.checks.push({ tag, what: "fold opened while held", foldAt, afterFold });
          // Held still, or parked by the reply (with the row) filling the screen: never let go of to follow the end.
          if (!(afterFold.anchor === "anchored" || afterFold.anchor === "parked") || afterFold.meTop === null || Math.abs(afterFold.meTop - foldAt.meTop) > 2) fails.push({ tag, what: "fold: the prompt still held where it was", foldAt, afterFold });
        }

        step(`${tag}: the reply unfolds below it, the screen still, then parks once it fills the screen`);
        const parked = await app
          .until(`(() => { const s = ${STATE(mark)}; return s.anchor === 'parked' && s.jump && s; })()`, 120_000)
          .catch(async () => app.run(STATE(mark)));
        if (!(parked.anchor === "parked" && parked.jump)) fails.push({ tag, what: "parked with Jump to latest once the reply fills the screen", parked });
        await sleep(1_500);
        const later = await app.run(STATE(mark));
        const frames = await app.run(FRAMES_OFF);
        // From the frame it landed at the top on, nothing the reader reads moved: anchored, the message stays where it
        // landed on screen (within 2px; a turn above it growing is made up for by the scroll, off screen); parked, the
        // scroll stays where it parked; while the reply grew by more than a screen below it.
        const from = frames.findIndex((f) => f.anchor === "anchored" && f.meTop !== null && f.meTop <= landed.inset + 16);
        const tail = from < 0 ? [] : frames.slice(from);
        const firstParked = tail.find((f) => f.anchor === "parked");
        const moved = tail.filter((f) =>
          f.anchor === "anchored" ? f.meTop === null || Math.abs(f.meTop - tail[0].meTop) > 2 : f.anchor === "parked" ? Math.abs(f.top - firstParked.top) > 2 : true,
        );
        const grew = later.h - sent.h;
        manifest.checks.push({ tag, what: "parked", parked, later, frames: tail.length, moved: moved.length, grew });
        if (!(tail.length > 10 && moved.length === 0)) fails.push({ tag, what: "the screen still from Send to parked and after: never chasing the end", frames: tail.length, moved: moved.slice(0, 4), first: tail[0] });
        if (!(Math.abs(later.top - parked.top) <= 2 && later.h > parked.h && later.jump && later.anchor === "parked")) fails.push({ tag, what: "parked: the reply goes on below the fold, the screen stays", parked, later });
        // While anchored, the room reached the screen's foot: no gap, no Jump to latest.
        const anchoredOff = tail.filter((f) => f.anchor === "anchored" && (f.gap > 2 || f.jump));
        if (anchoredOff.length) fails.push({ tag, what: "anchored: no gap below the room, Jump to latest not offered", off: anchoredOff.slice(0, 4) });
        // The room's box laid out at the room the thread wrote, in every frame drawn (never a height a frame stale).
        const staleRoom = frames.filter((f) => (f.reach === null ? f.room !== null && f.room !== 0 : f.room !== Number(f.reach)));
        if (staleRoom.length || !frames.some((f) => f.reach !== null)) fails.push({ tag, what: "the room's box at the room written, in every frame", stale: staleRoom.slice(0, 4) });
        // One fade the words pass under: the Desk's own (thread-reading.css), or, under a band laid over the foot on its own
        // ground, that band's at its top edge (canvas.css); what is under the fade is still pressed.
        const FADE = `(() => {
          const d = document.querySelector('.th > .desk'), o = d.querySelector(':scope > .desk-band.over'), b = ${MSGS}.getBoundingClientRect();
          const on = (c) => c.content !== 'none' && c.content !== 'normal' && c.display !== 'none';
          const own = getComputedStyle(d, '::before'), band = o && getComputedStyle(o, '::before'), foot = getComputedStyle(document.querySelector('.th > .tf-foot'), '::before');
          const ground = !!o && getComputedStyle(o).backgroundColor !== 'rgba(0, 0, 0, 0)';
          const at = document.elementFromPoint(b.left + b.width / 2, (ground ? Math.min(b.bottom, o.getBoundingClientRect().top) : b.bottom) - 6);
          return { over: !!o, ground, own: on(own), band: !!o && on(band), foot: on(foot), h: Math.round(parseFloat((ground ? band : own).height)) || 0, under: !!at && ${MSGS}.contains(at), wide: document.querySelector('.th').scrollWidth - document.querySelector('.th').clientWidth };
        })()`;
        const fade = await app.run(FADE);
        manifest.checks.push({ tag, what: "the fold fades while parked", ...fade });
        if (!(fade.own && fade.band === fade.ground && !fade.foot && fade.h === 28 && fade.under && fade.wide <= 0)) fails.push({ tag, what: "parked: one fade at the fold, a press there still the reply's", fade });
        await shot(`prompt-top-parked-${tag}.png`, `${vp.name} ${mode}: parked mid-stream, the reply filling the screen, Jump to latest offered`);

        step(`${tag}: Jump to latest takes the reader to the end, and the thread follows it again`);
        await tap(JUMP);
        const back = await app
          .until(`(() => { const s = ${STATE(mark)}; return s.gap <= 2 && !s.jump && !s.anchor && s; })()`, 10_000)
          .catch(async () => app.run(STATE(mark)));
        if (!(back.gap <= 2 && !back.jump && !back.anchor)) fails.push({ tag, what: "Jump to latest: at the end", back });
        const unfaded = await app.run(FADE);
        if (unfaded.over || unfaded.band || unfaded.foot) fails.push({ tag, what: "Jump to latest: the laid-over band gone, its fade with it", unfaded });
        const follows = await app
          .until(`(() => { const s = ${STATE(mark)}; return s.h > ${back.h} + 120 && s.gap <= 2 && !s.jump && s; })()`, 30_000)
          .catch(async () => app.run(STATE(mark)));
        if (!(follows.h > back.h + 120 && follows.gap <= 2 && !follows.jump)) fails.push({ tag, what: "Jump to latest: the reply followed to its end again", back, follows });
        manifest.checks.push({ tag, what: "jump to latest", back, follows });
        // The stand-in's scripted reply never takes a steer, so the tab keeps drawing it as sent (kept for a reload,
        // pending.ts): let go of, and the thread opened afresh, so the next scenes show only what they are about.
        const reopen = async () => {
          await app.run(`(sessionStorage.removeItem('pill.pending-steers.v1'), true)`);
          await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}` });
          await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .app') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
          await coarse();
          await app.send("Emulation.setEmulatedMedia", {
            features: [
              ...(vp.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : []),
              { name: "prefers-reduced-motion", value: reduce ? "reduce" : "no-preference" },
            ],
          });
          await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
          await app.until(`(() => { const s = ${MSGS}; return !!s && s.querySelectorAll(':scope > [data-k]').length > 0 && s.scrollHeight - s.clientHeight - s.scrollTop <= 2 && !s.querySelector(':scope > article.me[data-pending]'); })()`, 30_000);
          await sleep(800);
        };

        step(`${tag}: a steer sent while the reply streams is never held at the top: the end, the live words above it`);
        const steerMark = `Also flag anything risky (${vp.name}, ${mode})`;
        await typeIn(steerMark);
        await app.run(FRAMES_ON(steerMark));
        await tap(`document.querySelector('.th .sendc .snd')`);
        const steered = await app
          .until(`(() => { const s = ${STATE(steerMark)}; return s.meTop !== null && s.gap <= 2 && !s.jump && s; })()`, 15_000)
          .catch(async () => app.run(STATE(steerMark)));
        await sleep(1_200);
        const steerFrames = await app.run(FRAMES_OFF);
        const steerLater = await app.run(`(() => {
          const s = ${MSGS}, b = s.getBoundingClientRect();
          const me = [...s.querySelectorAll(':scope > article.me')].filter((a) => a.textContent.includes(${J(steerMark)})).pop();
          const r = me && me.getBoundingClientRect();
          // The live reply's words on screen above the steer: some of a reply drawn between the top and the steer.
          const above = r ? [...s.querySelectorAll(':scope > article.ag')].some((a) => { const q = a.getBoundingClientRect(); return q.bottom > b.top + 24 && q.top < r.top; }) : false;
          return { ...${STATE(steerMark)}, above, inView: !!r && r.top >= b.top - 1 && r.bottom <= b.bottom + 1 };
        })()`);
        manifest.checks.push({ tag, what: "steer while streaming", steered, steerLater, anchored: steerFrames.filter((f) => f.anchor).length });
        if (steerFrames.some((f) => f.anchor) || steerLater.anchor) fails.push({ tag, what: "steer: never held at the top", frames: steerFrames.filter((f) => f.anchor).slice(0, 3), steerLater });
        if (!(steered.gap <= 2 && !steered.jump && steerLater.inView && steerLater.above)) fails.push({ tag, what: "steer: at the end, the steer in sight, the live reply above it", steered, steerLater });
        await shot(`prompt-top-steer-${tag}.png`, `${vp.name} ${mode}: a steer sent while the reply streams, kept at the end with the live reply above it`);
        await rest(app.hub, id);
        await reopen();

        step(`${tag}: a short reply that finishes under its prompt: nothing moves as it ends, the room left in place`);
        // The stand-in's short reply (demo/seed.mjs `TIMES_ASK`, asked word for word): a few lines, shorter than a screen.
        const shortMark = "show me the times";
        await typeIn(shortMark);
        await app.run(FRAMES_ON(shortMark));
        await tap(`document.querySelector('.th .sendc .snd')`);
        const shortLanded = await app
          .until(`(() => { const s = ${STATE(shortMark)}; return s.anchor && s.meTop !== null && s.meTop <= s.inset + 16 && s.gap <= 2 && s; })()`, 15_000)
          .catch(async () => app.run(STATE(shortMark)));
        await ended(app.hub, id);
        await sleep(1_000);
        const shortDone = await app.run(STATE(shortMark));
        const shortFrames = await app.run(FRAMES_OFF);
        // Judged from the first frame drawn where it landed (`shortLanded`, the entrance over), never a frame on its way.
        const from2 = shortFrames.findIndex((f) => f.meTop !== null && Math.abs(f.meTop - shortLanded.meTop) <= 2);
        const firstMove = from2 < 0 ? -1 : shortFrames.findIndex((f, i) => i > from2 && (f.meTop === null || Math.abs(f.meTop - shortLanded.meTop) > 2));
        const shortMoved = from2 < 0 ? [{ none: true }] : shortFrames.slice(from2).filter((f) => f.meTop === null || Math.abs(f.meTop - shortLanded.meTop) > 2);
        const around = firstMove < 0 ? [] : shortFrames.slice(Math.max(0, firstMove - 4), firstMove + 4);
        manifest.checks.push({ tag, what: "short reply done", shortLanded, shortDone, moved: shortMoved.length, around });
        if (!(shortLanded.meTop !== null && shortLanded.meTop <= shortLanded.inset + 16)) fails.push({ tag, what: "short reply: its prompt at the top", shortLanded });
        if (shortMoved.length) fails.push({ tag, what: "short reply: its prompt never moved on screen, through its end", moved: shortMoved.length, around });
        if (shortDone.anchor === "anchored") fails.push({ tag, what: "short reply: let go of once its turn ended", shortDone });
        // Shorter than the screen: it never parked, so nothing is below the fold and Jump to latest is never offered.
        if (shortDone.jump || shortFrames.slice(Math.max(0, from2)).some((f) => f.anchor === "parked" || f.jump)) fails.push({ tag, what: "short reply: never parked, Jump to latest never offered", shortDone });
        await shot(`prompt-top-short-done-${tag}.png`, `${vp.name} ${mode}: a short reply finished under its prompt, the room below left calm`);

        // A tall fold opened in the finished reply, its room still drawn, the turns grown past the room (Review 2b P2):
        // the row pressed stays where it is on screen, never flung up as the end is followed, and Jump to latest offered.
        // The stand-in's short turn has only a one-line run of work: made tall here, as a long run's open list is.
        step(`${tag}: a tall fold opened under a finished short reply, past its room: the row pressed stays put`);
        const RUN = `(() => { const s = ${MSGS}, b = s.getBoundingClientRect(); const a = [...s.querySelectorAll(':scope > article.ag')].pop(); const f = a && [...a.querySelectorAll('[data-work] button.fold[aria-expanded="false"]')].find((x) => { const r = x.getBoundingClientRect(); return r.height > 0 && r.top > b.top && r.bottom < b.bottom; }); return f || null; })()`;
        const hasRun = await app.until(`!!${RUN}`, 5_000).catch(() => false);
        if (!hasRun) fails.push({ tag, what: "tall fold: a closed run of work in the finished reply, on screen", state: await app.run(STATE(shortMark)) });
        else {
          const runKey = await app.run(`${RUN}.closest('[data-work]').dataset.work`);
          const ROW = `${MSGS}.querySelector('[data-work="' + CSS.escape(${J(runKey)}) + '"]')`;
          const rowY = `(() => { const r = ${ROW}; return r ? Math.round(r.getBoundingClientRect().top - ${MSGS}.getBoundingClientRect().top) : null; })()`;
          const beforeFold = { y: await app.run(rowY), ...(await app.run(STATE(shortMark))) };
          await app.run(`(() => { const st = document.createElement('style'); st.id = 'pt-tall-run'; st.textContent = '.th .msgs [data-work="' + CSS.escape(${J(runKey)}) + '"] ul.wl{min-height:2400px}'; document.head.append(st); return true; })()`);
          await tap(RUN);
          await sleep(1_000);
          const afterFold = { y: await app.run(rowY), ...(await app.run(STATE(shortMark))) };
          manifest.checks.push({ tag, what: "tall fold past the room", beforeFold, afterFold });
          if (!(beforeFold.reach && afterFold.h > beforeFold.h + 1_000)) fails.push({ tag, what: "tall fold: opened past the room still drawn under the finished reply", beforeFold, afterFold });
          if (!(afterFold.y !== null && beforeFold.y !== null && Math.abs(afterFold.y - beforeFold.y) <= 2 && afterFold.jump)) fails.push({ tag, what: "tall fold: the row pressed stays where it was, Jump to latest offered", beforeFold, afterFold });
          await app.run(`(document.getElementById('pt-tall-run')?.remove(), true)`);
          await sleep(300);
        }

        // For the eye: the same with a long run's own rows (demo/seed.mjs `LONG_RUN_ASK`, one fold of 40 actions).
        if (SHOTS) {
          await reopen();
          const runMark = "show me a long run of work 40";
          await typeIn(runMark);
          await tap(`document.querySelector('.th .sendc .snd')`);
          await app.until(`(() => { const s = ${STATE(runMark)}; return s.anchor && s.meTop !== null && s.meTop <= s.inset + 16; })()`, 15_000);
          await ended(app.hub, id);
          await app.until(`!!${RUN}`, 5_000);
          await tap(RUN);
          await app.until(`!!${JUMP}`, 5_000);
          await sleep(600);
          await shot(`prompt-top-tall-fold-${tag}.png`, `${vp.name} ${mode}: a long run opened under a finished reply, the row pressed where it was, Jump to latest offered`);
          await reopen();
        }

        // A steer sent early, the prompt still held with the room drawn below its first words (Review 2 m2): let go of,
        // the room with it, and the end followed as for any steer: the steer in sight under the live reply.
        step(`${tag}: a steer sent before the reply fills the screen lets go of the held prompt: the end, the steer in sight`);
        const earlyMark = `${STREAM_ASK} 600 (${vp.name}, ${mode}, early steer): walk me through every part`;
        await typeIn(earlyMark);
        await tap(`document.querySelector('.th .sendc .snd')`);
        const earlyHeld = await app
          .until(`(() => { const s = ${STATE(earlyMark)}; return s.anchor === 'anchored' && s.reach && s.meTop !== null && s.meTop <= s.inset + 16 && s; })()`, 15_000)
          .catch(async () => app.run(STATE(earlyMark)));
        // The turn running before the steer is sent (else Send makes it a message of its own, not a steer).
        // As the page has it, not the hub, which knows first.
        await app.until(`__pill.the().row('thread', ${J(id)})?.state === 'running'`, 30_000);
        const earlySteer = `Keep it short (${vp.name}, ${mode})`;
        await typeIn(earlySteer);
        const atSend = await app.run(STATE(earlyMark));
        await tap(`document.querySelector('.th .sendc .snd')`);
        const early = await app
          .until(`(() => { const s = ${STATE(earlySteer)}; return s.meTop !== null && !s.anchor && s.gap <= 2 && !s.jump && s; })()`, 15_000)
          .catch(async () => app.run(STATE(earlySteer)));
        await sleep(600);
        const earlyLater = await app.run(`(() => {
          const s = ${MSGS}, b = s.getBoundingClientRect();
          const me = [...s.querySelectorAll(':scope > article.me')].filter((a) => a.textContent.includes(${J(earlySteer)})).pop();
          const r = me && me.getBoundingClientRect();
          return { ...${STATE(earlySteer)}, inView: !!r && r.top >= b.top - 1 && r.bottom <= b.bottom + 1 };
        })()`);
        manifest.checks.push({ tag, what: "early steer while held", earlyHeld, atSend, early, earlyLater });
        if (!(earlyHeld.anchor === "anchored" && atSend.anchor === "anchored")) fails.push({ tag, what: "early steer: sent while the prompt was still held with its room drawn", earlyHeld, atSend });
        if (!(early.anchor === null && early.gap <= 2 && !early.jump && earlyLater.inView && earlyLater.anchor === null)) fails.push({ tag, what: "early steer: the held prompt let go of, the end followed, the steer in sight", early, earlyLater });
        await shot(`prompt-top-steer-early-${tag}.png`, `${vp.name} ${mode}: a steer sent before the reply fills the screen, the held prompt let go of, at the end with the steer in sight`);
        await rest(app.hub, id);
        await reopen();

        // Find revealing an earlier message while a prompt is held and its reply streams (Review 1 P2-2): the page's own
        // let-go releases the prompt, and nothing streaming in puts the screen back.
        if (vp.name === "desktop" && mode === "paper") {
          step(`${tag}: Find revealing an earlier message while a reply streams under a held prompt lets go of it`);
          const findMark = `${STREAM_ASK} 600 (${vp.name}, ${mode}, find): walk me through every part`;
          await typeIn(findMark);
          await tap(`document.querySelector('.th .sendc .snd')`);
          await app.until(`(() => { const s = ${STATE(findMark)}; return s.anchor === 'anchored' && s.meTop !== null && s.meTop <= s.inset + 16; })()`, 15_000);
          await sleep(600);
          // Words only the first stream's prompt holds (desktop, ink), far above the prompt held now.
          const target = "(desktop, ink): walk me";
          await app.run(`(() => { const mac = /Mac|iPhone|iPad/.test(navigator.userAgent); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true })); return true; })()`);
          await app.until(`!!document.querySelector('.tf-in')`, 10_000);
          await app.run(`(() => { const i = [...document.querySelectorAll('.tf-in')].find((e) => e.offsetParent !== null); i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(target)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
          // Find's current match, where it stands on the thread's screen (CSS highlight), and the thread's state.
          const match = `(() => {
            const s = ${MSGS}, b = s.getBoundingClientRect();
            const h = CSS.highlights?.get('pill-find-current'); const r = h && [...h][0];
            const q = r ? r.getBoundingClientRect() : null;
            const held = [...s.querySelectorAll(':scope > article.me')].filter((a) => a.textContent.includes(${J(findMark)})).pop();
            // The message holding the match, by its own box (the highlight's range goes empty if its words are drawn again).
            const m = [...s.querySelectorAll(':scope > article.me')].find((e) => e.textContent.includes(${J(target)}));
            const mr = m ? m.getBoundingClientRect() : null;
            return { y: q && q.height > 0 && q.bottom > b.top && q.top < b.bottom ? Math.round(q.top - b.top) : null, msgY: mr && mr.bottom > b.top && mr.top < b.bottom ? Math.round(mr.top - b.top) : null, text: r ? String(r).slice(0, 40) : null, top: Math.round(s.scrollTop), anchor: s.dataset.anchor ?? null, heldY: held ? Math.round(held.getBoundingClientRect().top - b.top) : null, n: [...document.querySelectorAll('.tf-n')].find((e) => e.offsetParent !== null)?.textContent ?? null };
          })()`;
          let found = await app.until(`(() => { const m = ${match}; return m.y !== null && m; })()`, 8_000).catch(() => null);
          if (!found) {
            await app.run(`(() => { const i = [...document.querySelectorAll('.tf-in')].find((e) => e.offsetParent !== null); i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); return true; })()`);
            found = await app.until(`(() => { const m = ${match}; return m.y !== null && m; })()`, 12_000).catch(async () => ({ missing: true, ...(await app.run(match)) }));
          }
          await sleep(1_500);
          const after = await app.run(match);
          manifest.checks.push({ tag, what: "find reveal while held", found, after });
          if (!found || found.missing) fails.push({ tag, what: "find: the earlier message revealed", found });
          // Let go of (no prompt held), and the screen where Find put it as the reply streams on: the scroll and the
          // matched message's place both unmoved.
          else if (after.anchor === "anchored" || Math.abs(after.top - found.top) > 2 || found.msgY === null || after.msgY === null || Math.abs(after.msgY - found.msgY) > 2) fails.push({ tag, what: "find: the prompt let go of, the match never snapped away as the reply streams", found, after });
          await app.run(`(() => { const i = [...document.querySelectorAll('.tf-in')].find((e) => e.offsetParent !== null); i?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); return true; })()`);
          await rest(app.hub, id);
        }
      }
      assert.deepEqual(fails, [], `prompt-to-top at ${vp.name}: ${J(fails)}`);
    } finally {
      if (SHOTS) writeFileSync(join(SHOTS, `manifest-${vp.name}.json`), J(manifest, null, 2));
      await app.close();
    }
  });
}

// A mouse is said at Chrome's launch (`hover`): an earlier turn is raised as it is hovered only where a pointer hovers.
// Both ways Jump to latest stands over a thread scrolled up, no ground behind it in either: alone in a wide pane's gutter
// (thread-reading.css), and over the thread's foot where the pane has no gutter (thread-unified.css).
test("a mouse come from an earlier reply onto Jump to latest presses it, floating in the gutter or over the thread's foot (desktop 1440x900 and 1100x900, mouse)", { timeout: 600_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Jump from a reply", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, J(made));
    const id = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${J(id)})`);
    step("a long reply, and a turn after it: the long one an earlier reply");
    cmd(app.hub, "thread.send", { thread: id, text: `${STREAM_ASK} 600` });
    await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
    await app.until(`(() => { const s = ${MSGS}; return !!s && s.scrollHeight > s.clientHeight * 3; })()`, 180_000);
    await rest(app.hub, id);
    cmd(app.hub, "thread.send", { thread: id, text: "show me the times" });
    await app.until(`(() => { const m = [...${MSGS}.querySelectorAll(':scope > article.me')].pop(); return !!m && m.textContent.includes('show me the times') && m.nextElementSibling?.matches('article.ag'); })()`, 60_000);
    await ended(app.hub, id);
    assert.equal(await app.run(`matchMedia('(any-hover: hover)').matches`), true, "a pointer that hovers");
    const move = (x, y) => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    // How far the button's fill stands from the ground, as drawn (0..765).
    const TONE = `(() => {
      const px = (c) => { const x = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d'); x.fillStyle = c; x.fillRect(0, 0, 1, 1); return [...x.getImageData(0, 0, 1, 1).data].slice(0, 3); };
      const probe = document.createElement('i'); probe.style.background = 'var(--u-ground)'; ${JUMP}.parentElement.append(probe);
      const g = px(getComputedStyle(probe).backgroundColor), f = px(getComputedStyle(${JUMP}).backgroundColor); probe.remove();
      return g.reduce((n, v, i) => n + Math.abs(v - f[i]), 0);
    })()`;

    for (const [width, wide] of [[1440, true], [1100, false]]) {
      const at = `${width}x900`;
      step(`${at}: scrolled up until the earlier reply runs on under the foot`);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 0, mobile: false });
      await move(5, 5);
      await app.until(`(() => { const s = ${MSGS}; return s.scrollHeight - s.clientHeight - s.scrollTop <= 2 && !${JUMP}; })()`, 30_000);
      await sleep(800);
      const mid = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      // An earlier reply across the thread's foot, where Jump to latest is, and where on the reply the pointer starts:
      // straight above the button over the foot, level with the gutter's button beside it. Null until all is so.
      const SPOT = `(() => {
        const s = ${MSGS}, jump = ${JUMP}, band = document.querySelector('.th > .desk > .desk-band.over');
        if (!jump || !band) return null;
        const m = s.getBoundingClientRect(), b = band.getBoundingClientRect(), j = jump.getBoundingClientRect(), ags = [...s.querySelectorAll(':scope > article.ag')];
        const ground = getComputedStyle(band).backgroundColor !== 'rgba(0, 0, 0, 0)', wide = document.querySelector('.th > .desk').hasAttribute('data-wide'), foot = wide ? m.bottom : b.top;
        const a = ags.find((e) => { const r = e.getBoundingClientRect(); return e !== ags.at(-1) && r.top < foot - 100 && r.bottom > m.bottom + 40; });
        if (!a) return null;
        const r = a.getBoundingClientRect(), x = Math.round(j.left + j.width / 2), y = Math.round(j.top + j.height / 2);
        return { x, y, ground, wide, fromX: wide ? Math.round(r.right - 40) : x, fromY: Math.round(foot - (wide ? 30 : 60)) };
      })()`;
      let spot = null;
      for (let i = 0; i < 40 && !spot; i++) {
        await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: mid.x, y: mid.y, deltaX: 0, deltaY: -200 });
        await sleep(200);
        spot = await app.run(SPOT);
      }
      assert.ok(spot, `${at}: an earlier reply across the foot, Jump to latest offered`);
      await sleep(600);
      spot = await app.run(SPOT);
      assert.ok(spot, `${at}: and still, at rest`);
      assert.deepEqual([spot.ground, spot.wide], [false, wide], `${at}: the button alone, ${wide ? "in the gutter" : "over the thread's foot"}: ${J(spot)}`);
      const rests = await app.run(TONE);

      step(`${at}: from the reply onto Jump to latest, a few pixels at a time`);
      const HOVERED = `(() => { const a = [...${MSGS}.querySelectorAll(':scope > article.ag')].find((e) => e.matches(':hover')); return a ? getComputedStyle(a).zIndex : null; })()`;
      await move(spot.fromX, spot.fromY);
      await sleep(250);
      assert.equal(await app.run(HOVERED), "2", `${at}: the reply hovered and raised, what could be drawn over the foot`);
      const steps = Math.ceil(Math.hypot(spot.x - spot.fromX, spot.y - spot.fromY) / 4);
      for (let i = 1; i <= steps; i++) await move(Math.round(spot.fromX + ((spot.x - spot.fromX) * i) / steps), Math.round(spot.fromY + ((spot.y - spot.fromY) * i) / steps));
      await sleep(300);
      const hit = await app.run(`(() => { const e = document.elementFromPoint(${spot.x}, ${spot.y}); return { jump: !!e?.closest('.desk-dn'), reply: !!e?.closest('.msgs'), what: e ? e.tagName + '.' + e.getAttribute('class') : null }; })()`);
      assert.deepEqual([hit.jump, hit.reply], [true, false], `${at}: Jump to latest under the pointer, never the reply behind it: ${J(hit)}`);
      const hovers = await app.run(TONE);
      assert.ok(hovers > rests + 6, `${at}: its hover a step further from the ground than its rest (${rests} -> ${hovers})`);
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: spot.x, y: spot.y, button: "left", clickCount: 1 });
      const back = await app
        .until(`(() => { const s = ${MSGS}; const gap = Math.round(s.scrollHeight - s.clientHeight - s.scrollTop); return gap <= 2 && !${JUMP} && { gap }; })()`, 10_000)
        .catch(async () => app.run(STATE("show me the times")));
      assert.ok(back.gap <= 2 && !back.jump, `${at}: the press takes the reader to the latest: ${J(back)}`);
    }
  } finally {
    await app.close();
  }
});

/** A thread of its own in `app`, a long reply told and at rest, open at its end; `on`: what it runs on. */
async function longThread(app, title, on = { harness: "claude-code" }) {
  const made = await app.run(`__pill.the().send("thread.create", ${J({ project: null, title, ...on })}).answer`);
  assert.equal(made.ok, true, J(made));
  const id = made.output.row.id;
  await app.until(`!!__pill.the().row('thread', ${J(id)})`);
  cmd(app.hub, "thread.send", { thread: id, text: `${STREAM_ASK} 600` });
  await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
  await app.until(`(() => { const s = ${MSGS}; return !!s && s.scrollHeight > s.clientHeight * 3; })()`, 180_000);
  await rest(app.hub, id);
  await app.until(`(() => { const s = ${MSGS}; return s.scrollHeight - s.clientHeight - s.scrollTop <= 2 && !${JUMP} && __pill.the().row('thread', ${J(id)})?.state !== 'running'; })()`, 30_000);
  await sleep(800);
  return id;
}
/** Words put in the thread's composer and sent by a real press, as fast as the page takes them. */
async function sayIn(app, text) {
  await app.until(`!!document.querySelector('.th #msg')?.__api`, 10_000);
  await app.run(`(() => { const m = document.querySelector('.th #msg'); m.focus(); m.__api.focus(); return true; })()`);
  await app.send("Input.insertText", { text });
  await app.until(`document.querySelector('.th #msg').textContent.includes(${J(text)})`, 5_000);
  await pressSend(app);
  await app.until(`!document.querySelector('.th #msg').textContent.includes(${J(text)})`, 5_000);
}
/** A real press on Send, whatever the composer holds. */
async function pressSend(app) {
  const p = await app.run(`(() => { const r = document.querySelector('.th .sendc .snd').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...p });
  for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
}
/** A comment on a file's line put in the thread's composer, to go with what is sent next. */
async function noteIn(app, id, text) {
  await app.run(`__pill.drafts.note(${J(id)}, ${J(text)}, { path: "src/plan.ts", line: 12 }).then(() => true)`);
  await app.until(`document.querySelectorAll('.th .acs .chn').length === 1`, 5_000);
}
/**
 * Every message kept from the hub until `LET_GO`: the page cannot know that a turn runs, as on a slow connection.
 * `refuse`: a steer is refused at once, as the hub does where no turn runs any more.
 */
const HOLD = (refuse = false) => `(() => {
  const p = __pill.the();
  window.__was ??= p.send.bind(p);
  window.__held = [];
  window.__refused = [];
  p.send = (n, a, o) => {
    if (!/^thread\\.(send|send_attached|steer)$/.test(n)) return window.__was(n, a, o);
    // One id, as the page is told it now and as the hub is told it later: its queued row is known by it.
    const id = o?.id ?? p.newId('cmd_');
    if (${refuse} && (n === 'thread.steer' || a.steer === true)) {
      window.__refused.push(n);
      return { id, answer: Promise.resolve({ ok: false, reason: 'no turn runs', rejected: { why: 'conflict', reason: 'no turn runs' } }) };
    }
    let go;
    const answer = new Promise((r) => (go = r));
    window.__held.push({ n, go: () => window.__was(n, a, { ...o, id }).answer.then(go) });
    return { id, answer };
  };
  return true;
})()`;
const LET_GO = `(__pill.the().send = window.__was, window.__held.forEach((h) => h.go()), window.__held.length)`;
const HELD = `window.__held.map((h) => h.n).join(',')`;
const RUNS = (id) => `(__pill.the().row('thread', ${J(id)})?.state === 'running')`;
const PENDING = `${MSGS}.querySelectorAll(':scope > article.me[data-pending]').length`;
/** The message holding `mark` drawn at the end of the thread, followed there: never held at the top. */
const AT_END = (mark) => `(() => { const s = ${STATE(mark)}; return s.meTop !== null && !s.anchor && s.gap <= 2 && !s.jump && s; })()`;
/** The message holding `mark` held at the top of the screen, or parked there by its reply. */
const AT_TOP = (mark) => `(() => { const s = ${STATE(mark)}; return s.anchor !== null && s.anchor !== 'gliding' && s.meTop !== null && s.meTop <= s.inset + 16 && s; })()`;

/**
 * What the hub tells the page, from here on given to it one message a frame, until a closed run of work is drawn in the
 * newest reply with its prompt held at the top; everything after that is kept (`window.__kept`) until `PRESS_AND_END`.
 */
const KEEP_FROM_THE_RUN = `(() => {
  const s = ${MSGS}, pill = __pill.the(), take = Object.getPrototypeOf(pill).receive, was = [...s.querySelectorAll(':scope > article.me')].pop()?.dataset.k;
  window.__kept = []; window.__run = null;
  pill.receive = (m) => void window.__kept.push(m);
  const look = () => {
    const me = [...s.querySelectorAll(':scope > article.me')].pop();
    const f = me?.dataset.k && me.dataset.k !== was && s.dataset.anchor === 'anchored' && [...s.querySelectorAll('[data-work] button.fold[aria-expanded="false"]')].find((x) => me.compareDocumentPosition(x) & Node.DOCUMENT_POSITION_FOLLOWING);
    if (f) return (window.__run = f.closest('[data-work]').dataset.work);
    if (window.__kept.length) take.call(pill, window.__kept.shift());
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
  return true;
})()`;
/**
 * That run pressed, its opened list 2400px tall, and all that was kept told to the page in the same task, the turn's end
 * with it: what one long frame of a slow machine holds, with nothing drawn in between.
 */
const PRESS_AND_END = (id) => `(() => {
  const s = ${MSGS}, pill = __pill.the(), take = Object.getPrototypeOf(pill).receive;
  const w = s.querySelector('[data-work="' + CSS.escape(window.__run) + '"]'), f = w.querySelector('button.fold');
  document.head.appendChild(document.createElement('style')).textContent = '.th .msgs [data-work="' + CSS.escape(window.__run) + '"] ul.wl{min-height:2400px}';
  const at = { key: window.__run, y: Math.round(w.getBoundingClientRect().top - s.getBoundingClientRect().top), top: Math.round(s.scrollTop), h: s.scrollHeight, anchor: s.dataset.anchor ?? null, runs: ${RUNS(id)}, kept: window.__kept.length };
  f.click();
  while (window.__kept.length) take.call(pill, window.__kept.shift());
  delete pill.receive;
  return at;
})()`;

for (const [width, height] of [
  [1440, 900],
  [390, 844],
]) {
  test(`a row in the reply pressed in the very frame its turn ends stays where it is, Jump to latest offered: never flung to the end (${width}x${height})`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width, height, hover: true, signal: t.signal });
    try {
      const id = await longThread(app, "Pressed as it ends");
      await app.run(KEEP_FROM_THE_RUN);
      await sayIn(app, "show me the times");
      await app.until(`window.__run`, 60_000);
      await ended(app.hub, id);
      await sleep(500);
      const at = await app.run(PRESS_AND_END(id));
      assert.ok(at.runs && at.anchor === "anchored" && at.kept > 0, `pressed while the turn ran for the page, its prompt held at the top: ${J(at)}`);
      await app.until(`!(${RUNS(id)})`, 15_000);
      await sleep(1_000);
      const now = await app.run(`(() => { const s = ${MSGS}, w = s.querySelector('[data-work="' + CSS.escape(${J(at.key)}) + '"]'); return { y: w && Math.round(w.getBoundingClientRect().top - s.getBoundingClientRect().top), open: w?.querySelector('button.fold')?.getAttribute('aria-expanded'), top: Math.round(s.scrollTop), h: s.scrollHeight, c: s.clientHeight, jump: !!${JUMP}, anchor: s.dataset.anchor ?? null }; })()`);
      assert.ok(now.open === "true" && now.h > at.h + 1_000, `opened past the screen: ${J({ at, now })}`);
      assert.ok(now.y !== null && Math.abs(now.y - at.y) <= 2, `the row pressed where it was: ${J({ at, now })}`);
      assert.equal(now.jump, true, `the rest of it below, Jump to latest offered: ${J(now)}`);
    } finally {
      await app.close();
    }
  });
}

/** All that was kept told to the page in one task, the turn's end with it. */
const TELL_THE_REST = `(() => { const pill = __pill.the(), take = Object.getPrototypeOf(pill).receive; while (window.__kept.length) take.call(pill, window.__kept.shift()); delete pill.receive; return true; })()`;
/**
 * The same as the phone's composer closes to its one line, the focus gone from its words (the keyboard put away): told in
 * the very task its row of controls goes, before that frame is laid out, so the turn ends as the screen grows.
 */
const TELL_AS_IT_RESTS = `(() => {
  const f = document.querySelector('.th form.comp');
  window.__rested = false;
  new MutationObserver((_, o) => {
    if (!f.classList.contains('comp-rest')) return;
    o.disconnect();
    window.__rested = true;
    ${TELL_THE_REST};
  }).observe(f, { attributes: true, attributeFilter: ['class'] });
  document.activeElement.blur();
  return !f.classList.contains('comp-rest');
})()`;

// The composer has one row of controls whatever it offers, so the turn's end alone never makes the screen taller; its
// closing to one line does, and the room sized for the shorter screen would then let the end clamp the scroll.
for (const [how, tell, grows] of [
  ["the composer as tall as it was", TELL_THE_REST, false],
  ["the composer closing to one line in that very frame", TELL_AS_IT_RESTS, true],
]) {
  test(`a finger resting on the reply as its turn ends, ${how}: nothing moves under it, and its own scroll is still its own (phone 390x844, touch)`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width: 390, height: 844, hover: true, signal: t.signal });
    const touch = (type, ...touchPoints) => app.send("Input.dispatchTouchEvent", { type, touchPoints });
    try {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      // Its model known, or a phone's composer never closes: there is one to pick in its row.
      const id = await longThread(app, "Held as it ends", { harness: "claude-code", model: "Sonnet 5.5" });
      await app.run(KEEP_FROM_THE_RUN);
      await sayIn(app, "show me the times");
      await app.until(`window.__run`, 60_000);
      await ended(app.hub, id);
      await sleep(500);
      // Closed by itself once the message went: the words written in again, its row of controls back, the prompt held still.
      if (grows) {
        await app.run(`(document.querySelector('.th #msg').__api.focus(), true)`);
        await app.until(`!document.querySelector('.th form.comp').classList.contains('comp-rest') && document.querySelector('.th #msg').contains(document.activeElement)`, 5_000);
        await sleep(700);
      }
      const LOOK = `(() => { const s = ${MSGS}, w = s.querySelector('[data-work="' + CSS.escape(window.__run) + '"]'), b = s.getBoundingClientRect(), r = w.getBoundingClientRect(); return { y: Math.round(r.top - b.top), top: Math.round(s.scrollTop), c: s.clientHeight, anchor: s.dataset.anchor ?? null, runs: ${RUNS(id)}, at: { x: Math.round(b.left + b.width / 2), y: Math.round(b.top + 60) } }; })()`;
      const before = await app.run(LOOK);
      assert.ok(before.runs && before.anchor === "anchored", `held at the top while the turn ran for the page: ${J(before)}`);
      await touch("touchStart", before.at);
      assert.equal(await app.run(tell), true, "the composer open until then");
      if (grows) await app.until(`window.__rested`, 5_000).catch(async (e) => assert.fail(`the composer never closed: ${e.message}: ${J(await app.run(`({ form: document.querySelector('.th form.comp').className, focus: document.activeElement?.outerHTML.slice(0, 120), model: __pill.the().row('thread', ${J(id)})?.model ?? null })`))}`));
      await app.until(`!(${RUNS(id)})`, 15_000);
      await sleep(700);
      const under = await app.run(LOOK);
      if (grows) {
        assert.ok(under.c > before.c + 20, `the screen grew as the turn ended, the composer's row gone: ${J({ before, under })}`);
      } else assert.equal(under.c, before.c, `the turn's end alone leaves the composer, and the screen, as tall: ${J({ before, under })}`);
      assert.ok(Math.abs(under.y - before.y) <= 2, `nothing moved under the finger: ${J({ before, under })}`);
      // The finger then drags down: the thread scrolls up with it, and is left where the reader took it.
      for (let d = 20; d <= 200; d += 20) await touch("touchMove", { x: before.at.x, y: before.at.y + d }), await sleep(30);
      await touch("touchEnd");
      await sleep(700);
      const after = await app.run(LOOK);
      assert.ok(after.top < under.top - 100, `the finger's own scroll up kept: ${J({ under, after })}`);
    } finally {
      await app.close();
    }
  });
}

test("a turn drawn while the thread is being told of a resize raises no ResizeObserver loop error, and is watched from the next frame (desktop 1440x900)", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await longThread(app, "Drawn as it is told");
    // A turn on screen grows, and in the very step the browser tells the thread of it, another is drawn after it.
    await app.run(`(() => {
      const s = ${MSGS}, last = [...s.querySelectorAll(':scope > article')].pop();
      window.__loops = []; window.__drawn = null; let on = false;
      addEventListener('error', (e) => /ResizeObserver loop/.test(e.message) && window.__loops.push(e.message));
      new ResizeObserver(() => {
        if (!on) return;
        on = false;
        const a = document.createElement('article');
        a.className = 'ag'; a.style.minHeight = '40px';
        s.insertBefore(a, last.nextSibling);
        window.__drawn = a;
      }).observe(last);
      requestAnimationFrame(() => requestAnimationFrame(() => { on = true; last.style.minHeight = last.offsetHeight + 60 + 'px'; }));
      return true;
    })()`);
    await app.until(`!!window.__drawn`, 10_000);
    await sleep(500);
    assert.deepEqual(await app.run(`window.__loops`), [], "no loop error as the turn is drawn");
    const gap = `(() => { const s = ${MSGS}; return Math.round(s.scrollHeight - s.clientHeight - s.scrollTop); })()`;
    assert.ok((await app.run(gap)) <= 2, "still at its end");
    // Watched: growing alone, it is followed to its end. Its style is no attribute change the thread looks at: a rule's is.
    await app.run(`(() => { const st = document.head.appendChild(document.createElement('style')); window.__drawn.id = 'drawn-late'; st.textContent = '#drawn-late{min-height:500px!important}'; return true; })()`);
    await sleep(500);
    assert.ok((await app.run(`window.__drawn.offsetHeight`)) >= 500 && (await app.run(gap)) <= 2, "the turn drawn late is watched: its growing keeps the thread at its end");
    assert.deepEqual(await app.run(`window.__loops`), [], "no loop error since");
  } finally {
    await app.close();
  }
});

test("Jump to latest stays where it is, to the pixel, as a parked reply ends on its own (desktop 1440x900, mouse)", { timeout: 600_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const id = await longThread(app, "A parked reply ends");
    const mark = `${STREAM_ASK} 12`;
    await sayIn(app, mark);
    await app.until(`(() => { const s = ${STATE(mark)}; return s.anchor === 'parked' && s.jump; })()`, 60_000);
    // Past its own coming in (`desk-dn`, 220ms), then every frame until a good while after the turn has ended.
    await sleep(700);
    await app.run(`(() => {
      const first = ${JUMP}; window.__jb = []; window.__jon = true;
      (function look() {
        const j = ${JUMP}, r = j?.getBoundingClientRect();
        window.__jb.push({ box: r ? [r.x, r.y, r.width, r.height].map((v) => Math.round(v * 10) / 10) : null, same: j === first, says: !!document.querySelector('.th > .desk > .desk-band > .desk-st'), runs: __pill.the().row('thread', ${J(id)})?.state === 'running' });
        if (window.__jon) requestAnimationFrame(look);
      })();
      return true;
    })()`);
    await ended(app.hub, id);
    await app.until(`__pill.the().row('thread', ${J(id)})?.state !== 'running' && !document.querySelector('.th > .desk > .desk-band > .desk-st')`, 15_000);
    await sleep(1_200);
    const seen = await app.run(`(window.__jon = false, window.__jb)`);
    const before = seen.filter((f) => f.runs && f.says).length, after = seen.filter((f) => !f.runs && !f.says).length;
    assert.ok(before > 5 && after > 5, `seen while the turn ran, its band's words up, and after both were gone (${before}, ${after})`);
    const places = [...new Set(seen.map((f) => J(f.box)))];
    assert.deepEqual([places.length, seen.every((f) => f.box && f.same)], [1, true], `one button in one place through the turn's end: ${places.join(" ")}`);
    const end = await app.run(STATE(mark));
    assert.ok(end.jump && end.gap > 100, `still parked, the rest of the reply below: ${J(end)}`);
  } finally {
    await app.close();
  }
});

test("a message sent while one never held still waits for its reply is not held at the top either: after a comment sent alone (no bubble of its own), and third in a row (desktop 1440x900)", { timeout: 600_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const id = await longThread(app, "Sent one after another");
    step("a comment sent alone, drawn by no bubble of its own, then words before the page knows of a turn");
    await noteIn(app, id, "Mind this line");
    await app.run(HOLD());
    await pressSend(app);
    await app.until(`document.querySelectorAll('.th .acs .chn').length === 0`, 5_000);
    assert.equal(await app.run(HELD), "thread.send_attached", "sent with what it carries");
    assert.equal(await app.run(PENDING), 0, "drawn by no bubble");
    // Long enough to be seen streaming, and over by itself.
    const next = `${STREAM_ASK} 12`;
    await sayIn(app, next);
    assert.deepEqual([await app.run(HELD), await app.run(RUNS(id))], ["thread.send_attached,thread.send", false], "the second sent with no turn known");
    const second = await app.until(AT_END(next), 5_000).catch(async () => app.run(STATE(next)));
    assert.ok(!second.anchor && second.gap <= 2 && !second.jump, `at the end, never held at the top: ${J(second)}`);

    step("the hub hears both: the first one's reply is followed on screen, above the second");
    await app.run(FRAMES_ON(next));
    assert.equal(await app.run(LET_GO), 2);
    await app.until(RUNS(id), 30_000);
    await sleep(4_000);
    const frames = await app.run(FRAMES_OFF);
    assert.deepEqual(frames.filter((f) => f.anchor || f.jump).slice(0, 3), [], "never held, never Jump to latest");
    const reply = await app.run(`(() => { const s = ${MSGS}, b = s.getBoundingClientRect(), a = [...s.querySelectorAll(':scope > article.ag')].pop().getBoundingClientRect(); return { top: Math.round(a.top - b.top), bottom: Math.round(a.bottom - b.top), view: s.clientHeight, gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop) }; })()`);
    assert.ok(reply.bottom > 40 && reply.top < reply.view, `the reply that streams is on screen: ${J(reply)}`);
    // Both told to their ends.
    await app.until(`!${RUNS(id)} && !${MSGS}.querySelector(':scope > article.me[data-pending]')`, 90_000);
    await sleep(600);

    step("its turn seen, the next message is held at the top as any is");
    const plain = "show me the times";
    await sayIn(app, plain);
    const held = await app.until(`(() => { const s = ${STATE(plain)}; return s.anchor === 'anchored' && s.meTop !== null && s.meTop <= s.inset + 16 && s; })()`, 15_000).catch(async () => app.run(STATE(plain)));
    assert.equal(held.anchor, "anchored", `held: ${J(held)}`);
    await ended(app.hub, id);
    await app.until(`!${RUNS(id)} && !${MSGS}.querySelector(':scope > article.me[data-pending]')`, 30_000);
    await sleep(600);

    step("three in a row with no turn known: the first held, the second and the third at the end");
    await app.run(HOLD());
    await sayIn(app, "One of three");
    const one = await app.until(`(() => { const s = ${STATE("One of three")}; return s.anchor === 'anchored' && s; })()`, 5_000).catch(async () => app.run(STATE("One of three")));
    assert.equal(one.anchor, "anchored", `the first held at the top: ${J(one)}`);
    for (const words of ["Two of three", "Three of three"]) {
      await sayIn(app, words);
      const at = await app.until(AT_END(words), 5_000).catch(async () => app.run(STATE(words)));
      assert.ok(!at.anchor && at.gap <= 2 && !at.jump, `${words}: at the end, never held: ${J(at)}`);
    }
    assert.deepEqual([await app.run(HELD), await app.run(RUNS(id))], ["thread.send,thread.send,thread.send", false], "all three sent with no turn known");
  } finally {
    await app.close();
  }
});

test("words sent with a comment are held at the top as any are, from Send through their copy and their reply, and what is sent right after is not (desktop 1440x900)", { timeout: 600_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const id = await longThread(app, "Words with a comment");
    const first = `${STREAM_ASK} 12`;

    step("heard by the hub at once: held at the top from its bubble to its copy, the reply unfolding below");
    await noteIn(app, id, "Mind this line");
    await app.run(FRAMES_ON(first));
    await sayIn(app, first);
    await app.until(`(() => { const s = ${STATE(first)}; return s.anchor === 'parked' && !s.pending && s.jump; })()`, 60_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(STATE(first)))}`));
    const frames = await app.run(FRAMES_OFF);
    // Taken there in one move first (`gliding`, thread/follow.ts): only ever up the screen.
    const way = frames.filter((f) => f.anchor === "gliding" && f.meTop !== null);
    assert.deepEqual(way.filter((f, i) => i > 0 && f.meTop > way[i - 1].meTop + 1), [], "on its way: only ever up");
    const at = frames.findIndex((f) => f.anchor && f.anchor !== "gliding" && f.meTop !== null);
    assert.ok(at >= 0, `held: ${J(frames.slice(-3))}`);
    const since = frames.slice(at);
    // Its own box is at its place from the first frame it is held in (only its words come in moving, `me-in`).
    const top = since.at(-1).meTop;
    assert.ok([...way, ...since].some((f) => f.pend === true) && since.some((f) => f.pend === false), "seen as its bubble and as its copy");
    assert.deepEqual(since.filter((f) => !f.anchor || f.meTop === null || Math.abs(f.meTop - top) > 2).slice(0, 3), [], `in one place throughout (${top})`);
    const parked = await app.run(STATE(first));
    assert.ok(parked.meTop <= parked.inset + 16, `at the top: ${J(parked)}`);
    await ended(app.hub, id);
    await app.until(`!${RUNS(id)} && !${PENDING}`, 30_000);
    await sleep(600);

    step("kept from the hub: held, its words coming in; the next one, sent before the page knows of a turn, is not");
    await noteIn(app, id, "And this one");
    await app.run(HOLD());
    const again = `${STREAM_ASK} 13`;
    await sayIn(app, again);
    const held = await app.until(AT_TOP(again), 5_000).catch(async () => app.run(STATE(again)));
    assert.deepEqual([await app.run(HELD), await app.run(PENDING), held.anchor, held.words], ["thread.send_attached", 1, "anchored", "me-in"], `held at the top: ${J(held)}`);
    const next = "And keep it short, right after";
    await sayIn(app, next);
    assert.deepEqual([await app.run(HELD), await app.run(RUNS(id))], ["thread.send_attached,thread.send", false], "the second sent with no turn known");
    const second = await app.until(AT_END(next), 5_000).catch(async () => app.run(STATE(next)));
    assert.ok(!second.anchor && second.gap <= 2 && !second.jump, `at the end, never held at the top: ${J(second)}`);
    await app.run(FRAMES_ON(next));
    assert.equal(await app.run(LET_GO), 2);
    await app.until(RUNS(id), 30_000);
    await sleep(4_000);
    assert.deepEqual((await app.run(FRAMES_OFF)).filter((f) => f.anchor || f.jump).slice(0, 3), [], "followed at the end: never held, never Jump to latest");
  } finally {
    await app.close();
  }
});

test("a steer no turn took, sent again as a message, still waits for its reply: what is sent right after it is not held at the top (desktop 1440x900)", { timeout: 600_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const id = await longThread(app, "Steers refused");
    // `early`: before the turn's reply is drawn, which then comes in after the steer was refused: no answer to it.
    for (const [what, steer, resent, words, comment, early] of [
      ["words", "thread.steer", "thread.send", "Steered words", false, true],
      ["words with a comment", "thread.send_attached", "thread.send_attached", "Steered with a comment", true, false],
      ["a comment alone", "thread.send_attached", "thread.send_attached", "", true, false],
    ]) {
      step(`${what}: given to a turn that has ended by then`);
      await sayIn(app, `${STREAM_ASK} 600`);
      await app.until(`${RUNS(id)} && !${PENDING}`, 30_000);
      const REPLY = `(() => { const a = [...${MSGS}.querySelectorAll(':scope > article.me, :scope > article.ag')].pop(); return !!a?.matches('.ag') && a.textContent.length > 80; })()`;
      if (!early) await app.until(REPLY, 30_000);
      if (comment) await noteIn(app, id, `Mind this line: ${what}`);
      await app.run(HOLD(true));
      if (words) await sayIn(app, words);
      else await pressSend(app);
      await app.until(`window.__held.length === 1`, 5_000);
      assert.deepEqual([await app.run(`window.__refused.join(',')`), await app.run(HELD)], [steer, resent], `${what}: refused as a steer, sent as a message`);
      // The page told late, its reply drawn by then, that the turn is over: a message sent now is no steer.
      await app.until(REPLY, 30_000);
      await rest(app.hub, id);
      await app.until(`!${RUNS(id)} && !document.querySelector('.th .sendc [aria-label^="Stop"]')`, 30_000);
      await sleep(600);
      const next = `Right after ${what}`;
      await sayIn(app, next);
      assert.equal(await app.run(HELD), `${resent},thread.send`, `${what}: the next sent as a message, no turn known`);
      const at = await app.until(AT_END(next), 5_000).catch(async () => app.run(STATE(next)));
      assert.ok(at.meTop !== null && !at.anchor && at.gap <= 2 && !at.jump, `${what}: the next at the end, never held: ${J(at)}`);
      assert.equal(await app.run(LET_GO), 2);
      await app.until(`${RUNS(id)}`, 30_000);
      await ended(app.hub, id);
      await app.until(`!${RUNS(id)} && !${PENDING}`, 30_000);
      await sleep(600);

      step(`${what}: its turn seen, the next message is held at the top as any is`);
      const plain = `Held after ${what}`;
      await sayIn(app, plain);
      const held = await app.until(AT_TOP(plain), 15_000).catch(async () => app.run(STATE(plain)));
      assert.ok(held.anchor && held.meTop <= held.inset + 16, `${what}: held: ${J(held)}`);
      await ended(app.hub, id);
      await app.until(`!${RUNS(id)} && !${PENDING}`, 30_000);
      await sleep(600);
    }
  } finally {
    await app.close();
  }
});

test("a held prompt lets go of a scroll up that no input made (find in the page, a screen reader), an earlier turn drawn again a while before it; never put back (desktop 1440x900)", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await longThread(app, "Held, and scrolled by the page");
    // Kept from the hub: no reply comes, so the prompt stays held for as long as this looks.
    await app.run(HOLD());
    await sayIn(app, "held while a turn is drawn again");
    await app.until(AT_TOP("held while a turn is drawn again"), 10_000);
    // Past the reader's own input (follow.ts `own`, 1.2s): what scrolls from here on is not theirs.
    await sleep(1_500);
    assert.equal(await app.run(`${MSGS}.dataset.anchor`), "anchored", "still held");
    // An earlier turn drawn again, its size the same.
    assert.ok(
      await app.run(`(() => {
        const turn = [...${MSGS}.querySelectorAll(':scope > .ag[data-k]')].pop(), box = turn?.firstElementChild;
        if (!box) return false;
        const n = document.createElement('span');
        n.hidden = true;
        box.append(n);
        n.remove();
        return true;
      })()`),
      "a turn drawn again",
    );
    await sleep(500);
    const from = await app.run(`(() => { const s = ${MSGS}, top = s.scrollTop; s.scrollTop = top - 300; return Math.round(top); })()`);
    await sleep(600);
    const now = await app.run(STATE("held while a turn is drawn again"));
    assert.ok(now.anchor !== "anchored" && Math.abs(now.top - (from - 300)) <= 2, `let go of, and left where it was scrolled to: ${J({ from, now })}`);
  } finally {
    await app.close();
  }
});

test("a reply parked a little past the screen stays where it is, to the pixel, as its turn ends: its row of actions never out of the thread for a moment, which would pull the screen up (desktop 1440x900, mouse)", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const id = await longThread(app, "Parked near the end");
    const mark = `${STREAM_ASK} 600`;
    await sayIn(app, mark);
    const parked = await app.until(`(() => { const s = ${STATE(mark)}; return s.anchor === 'parked' && s.jump && s; })()`, 60_000);
    // Stopped at once: the end is only just past the screen, so a thread shorter for a moment would clamp the scroll.
    await rest(app.hub, id);
    await app.until(`!${RUNS(id)} && !!${MSGS}.querySelector(':scope > .ag:last-of-type > .ag-tl')`, 15_000);
    await sleep(800);
    const end = await app.run(STATE(mark));
    assert.ok(end.jump && Math.abs(end.top - parked.top) <= 1, `still parked where it was: ${J({ parked, end })}`);
  } finally {
    await app.close();
  }
});

/**
 * What in the page reads how the thread is laid out while its last child is not the one marked last (`data-last`,
 * thread/paneMarks.ts), from here on, in `window.__late`: a row is laid out by the mark, so such a read is of a page
 * never drawn, and may clamp the scroll for good.
 */
const LATE_ON = `(() => {
  const late = (window.__late = []);
  const look = (el, what) => {
    const s = ${MSGS};
    if (!s || !(el === s || s.contains(el))) return;
    let n = s.lastElementChild;
    while (n?.classList.contains('sr')) n = n.previousElementSibling;
    if (n && !n.hasAttribute('data-last') && late.length < 40) late.push(what + ' ' + (new Error().stack ?? '').split('\\n').slice(3, 7).map((l) => l.trim().replace(/^at /, '').replace(/https?:.*assets/, '')).join(' < '));
  };
  for (const [proto, names] of [[Element.prototype, ['scrollTop', 'scrollHeight', 'clientHeight']], [HTMLElement.prototype, ['offsetTop', 'offsetHeight']]])
    for (const name of names) {
      const was = Object.getOwnPropertyDescriptor(proto, name);
      Object.defineProperty(proto, name, { ...was, get() { look(this, name); return was.get.call(this); } });
    }
  const box = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function () { look(this, 'getBoundingClientRect'); return box.call(this); };
  return true;
})()`;

for (const vp of [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`a message taller than the screen is put at the top as any is, none of the reply before it in sight; the thread is never read with another child marked its last (${vp.name} ${vp.width}x${vp.height}${vp.finger ? " touch" : ""})`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width: vp.width, height: vp.height, hover: !vp.finger, signal: t.signal });
    try {
      if (vp.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const id = await longThread(app, "A long message");
      assert.equal(await app.run(`matchMedia('(any-hover: hover)').matches`), !vp.finger, "the pointer this size has");
      await app.run(LATE_ON);
      const mark = `${STREAM_ASK} 600`;
      const tall = [mark, ...Array.from({ length: 60 }, (_, i) => `Point ${i + 1}: what changed in this part, why it changed, and what is still to be decided about it.`)].join("\n\n");
      await app.until(`!!document.querySelector('.th #msg')?.__api`, 10_000);
      await app.run(`(() => { const m = document.querySelector('.th #msg'); m.focus(); m.__api.focus(); return true; })()`);
      await app.send("Input.insertText", { text: tall });
      await app.until(`document.querySelector('.th #msg').textContent.includes('Point 60')`, 5_000);
      await app.run(FRAMES_ON("Point 60"));
      await pressSend(app);
      await app.until(`!document.querySelector('.th #msg').textContent.includes('Point 60')`, 5_000);
      await app.until(`window.__pf.some((f) => f.anchor === 'parked')`, 20_000).catch(() => {});
      if (SHOTS) {
        const g = await app.send("Page.captureScreenshot", { format: "png" });
        writeFileSync(join(SHOTS, `${vp.name}-tall-message.png`), Buffer.from(g.data, "base64"));
      }
      await sleep(600);
      const frames = await app.run(FRAMES_OFF);
      const size = await app.run(`(() => { const s = ${MSGS}, me = [...s.querySelectorAll(':scope > article.me')].filter((a) => a.textContent.includes('Point 60')).pop(); return { tall: me.getBoundingClientRect().height > s.clientHeight, inset: Math.round(parseFloat(getComputedStyle(s).paddingTop)) }; })()`);
      // Where it is put, by the frame it is first drawn parked in (taller than the screen, it is parked at once).
      const i = frames.findIndex((f) => f.anchor === "parked");
      const put = frames[i];
      const moved = frames.findIndex((f, n) => i >= 0 && n > i && Math.abs(f.top - put.top) > 2);
      step(`${vp.name}: ${J({ put, size, moved: moved < 0 ? null : frames.slice(Math.max(i, moved - 2), moved + 2) })}`);
      assert.ok(size.tall, `taller than the screen: ${J(size)}`);
      assert.ok(put && Math.abs(put.meTop - size.inset - 8) <= 1, `at the top, where a short one is put (8px under the thread's own inset): ${J({ put, size, last: frames.at(-1) })}`);
      await rest(app.hub, id);
      await sleep(800);
      assert.deepEqual(await app.run(`window.__late`), [], "from Send to the end of its turn");
    } finally {
      await app.close();
    }
  });
}
