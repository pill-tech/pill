// Live Pill Pal stages: real-time 3D bots that breathe, blink, look at the cursor, play the eight
// reaction clips (anim.js), react to a click (one of five click reactions, picked at random) and spin
// on a drag. Every stage on the page is drawn by the one shared
// renderer (engine.js acquireCore): each frame, each stage that is on screen and has something to show
// gets its turn at the shared drawing buffer (viewport and scissor in its lower left) and copies its
// portrait picture into its own 2D canvas, so a page holds one WebGL context however many stages it shows, and
// every stage keeps its place in the page's own stacking and clipping.
//
// Frames run only while there is something to show: a clip playing (or a loop held), a drag or the spin
// it leaves, the Crown Halo popping in, the eyes catching up with the cursor, or a short while after the
// pointer moves, a stage mounts or its props change. Then the stage draws its settled pose once and the
// loop stops until the next event: a page of idle bots asks for no frame at all (no requestAnimationFrame,
// no timer), however long it stands. Only a stage running a turn (`live`) breathes and blinks on its own,
// in short naps a few seconds apart. Each frame's drawing stops once its budget is spent; the stages left
// over go first next frame.
//
// A new bot's shader programs are asked for before its first frame (engine.js warm), and the stage shows
// its capsule until then. Where the browser compiles in parallel (KHR_parallel_shader_compile) the first
// frame waits for them, so neither a mount nor a turn's start waits on a compile; where it does not, the
// compile still happens on the first frame, a task after the mount rather than inside it.
//
// Stages off screen, and every stage while the tab is hidden, are not drawn. With reduced motion the
// stage holds a still pose, drawn once and again only on a change (theme, harness, clip, a drag the
// member makes). On a software renderer (SwiftShader, llvmpipe: a machine with no GPU, where every
// frame costs the page's own work, and a renderer that names a made-up GPU but costs like one of
// those: engine.js slowGL, provisional until a later context confirms it) no stage is made: the avatar
// keeps its still picture. Tests that
// draw on software WebGL set `__pillPalForceLive` to see it live.
import * as THREE from './vendor/three.module.js';
import { Pal, iconTexture, paintStage } from './pal.js';
import { Animator, pickClickClip } from './anim.js';
import { acquireCore, releaseCore, framePortrait, dress, WINDOWS, costStats, costHeld } from './engine.js';
import { cutFor, yawOf, SMALL } from './cut';
import { normalizeHarness } from './icons';
import { lessMotion, onMotion } from '../../appearance/motion';

// A bounded pool: past this many stages the next one keeps its still picture.
const MAX_STAGES = 24;
// Stages drawn per frame at most; more than this share the frames in turn.
const PER_FRAME = 10;
// A frame's drawing stops once this much of it is spent (the first stage always draws).
const BUDGET_MS = 8;
const LOOPS = new Set(['thinking', 'tool', 'approval']);
// A calm stage (a thread's header, the Assistant) rests between a loop's plays, in seconds, so a long
// turn reads as a pal at work now and then, not one that never stops moving.
const CALM_GAP = { thinking: 2.4, tool: 0.9, approval: 1.8 };
const ONCE = new Set(['spawn', 'post', 'merged', 'error']);
// Clips that raise the top of the bot (a hop, a stretch, a lean or a tilt), and the sky each needs: while one plays (and
// blends out) the picture grows upward by that share of its height, so the head, hat and halo never leave the canvas.
// Every click reaction that moves (all but reduced motion's), the merged spin-hop, and the spawn's drop. Measured in a
// browser, the highest ink over the stage's own top, as a share of its height: a click hop 0.24 at most, the merged
// hop 0.21, the spawn (falling in from 0.75 over the floor) 0.39, Hive's crown in Window A. The one list: a clip not
// in it gets no sky.
const JUMP_HEADROOM = 0.40;
const SPAWN_HEADROOM = 0.50;
const SKY = new Map([
  ...['click_hop', 'click_hop_2', 'click_twirl', 'click_twirl_ccw', 'click_eager', 'click_busy', 'click_boop', 'click_wave', 'click_curious', 'merged'].map((c) => [c, JUMP_HEADROOM]),
  ['spawn', SPAWN_HEADROOM],
]);
/** The sky `clip` needs, as a share of the stage's height (0: none). */
const skyOf = (clip) => SKY.get(clip) ?? 0;
/** A click reaction is playing, or blending out: the pal was clicked (or poked by a click's id) into its jump. */
const clicked = (a) => a.clip.startsWith('click_') || (a.blendT < 1 && !!a.prevClip?.startsWith('click_'));
const TAU = Math.PI * 2;
// At most this often: breathing and a glance read as smooth at 30 a second, and a page's own work (a list
// windowing as it scrolls, a thread streaming) keeps the rest of each frame.
const FRAME_MS = 1000 / 30 - 2;
// While anything on the page scrolls, and this long after, the stages hold still: scrolling comes first.
const SCROLL_HOLD_MS = 150;
// After the pointer moves (or a mount, or new props), frames run this long, then the stage settles.
const SETTLE_MS = 1200;
// A live stage's nap (one running a turn): every NAP_EVERY_MS (give or take) it breathes and maybe blinks
// for NAP_MS. A stage at rest takes none: it stands still until something happens.
const NAP_EVERY_MS = 4000;
const NAP_MS = 1100;
// The rects are read again on a pointer move at most this often (a scroll, a resize or a stage moving
// on or off screen reads them again at once).
const RECT_MS = 200;
// The last stage gone: the context is kept this long for the next one (a card opened after another), then given back.
const LINGER_MS = 3000;
// A lost context: the stages wait this long for the browser to give it back, then keep their still pictures.
const RESTORE_MS = 3000;

const stages = new Set();
let core = null;
let raf = 0;
let last = 0;
let ticks = 0;
let frames = 0;
let losses = 0;
let unavailable = false;
let io = null;
let ro = null;
let wired = false;
let linger = 0;
let nap = 0;
let naps = 0;
let drawnAt = 0;
let scrolledAt = -Infinity;
let rectRev = 1;
let rectBumped = 0;
let motionOff = false;
/**
 * A software renderer was found by its name: it stays the machine's renderer once the context is let go. A
 * renderer found slow only by what it cost is not kept here: the next context measures again (engine.js slowGL).
 */
let softSeen = false;
/** How many times a stage asked the engine for its context (the tests read it). */
let opened = 0;
/** Frames asked for (requestAnimationFrame calls), for the tests: none while every stage rests. */
let asked = 0;
const pointer = { x: 0, y: 0, in: false };

const hidden = () => document.visibilityState === 'hidden';
const forced = () => globalThis.__pillPalForceLive === true;
/** A software renderer (and no test asking for live): still poses. */
const softNow = () => !!core?.soft && !forced();
const stillOf = (s) => !!s.spec.reduced || motionOff || softNow();
const dprNow = (s) => globalThis.devicePixelRatio || s.spec.dpr || 1;

function lingerIfEmpty() {
  if (stages.size || !core) return;
  clearTimeout(linger);
  linger = setTimeout(() => {
    if (stages.size || !core) return;
    const c = core;
    core = null;
    releaseCore(c, onLost);
  }, LINGER_MS);
}

/** A stage leaves the pool: its listeners and observers go with it. */
function unhook(s) {
  s.undrag?.();
  s.undrag = null;
  s.unclick?.();
  s.unclick = null;
  setHeadroom(s, 0);
  io?.unobserve(s.canvas);
  ro?.unobserve(s.canvas);
  delete s.canvas.__pps;
  stages.delete(s);
}

/** No context back: every stage keeps its still picture. */
function giveUp() {
  for (const s of [...stages]) {
    unhook(s);
    s.pal = null;
    s.lost?.();
  }
}

/** The context is back: every waiting stage builds its bot again on a fresh core and draws. */
function revive() {
  if (!stages.size) return;
  if (!getCore()) return giveUp();
  for (const s of [...stages]) {
    try {
      build(s);
      s.dirty = true;
      wake(s, performance.now(), SETTLE_MS);
    } catch {
      drop(s);
      unhook(s);
      s.lost?.();
    }
  }
  lingerIfEmpty();
  // a nap that came due while the context was away found no bot and stopped: a running turn naps again
  napSoon();
  kick();
}

function onLost() {
  losses++;
  const was = core;
  core = null;
  clearTimeout(linger);
  // the context's objects went with it; the bots are built again if it comes back
  for (const s of stages) {
    try { s.pal?.dispose(); } catch { /* a lost context */ }
    s.pal = null;
  }
  releaseCore(was, onLost);
  if (losses > 1 || !stages.size) {
    if (losses > 1) unavailable = true;
    return giveUp();
  }
  const cv = was?.canvas;
  let settled = false;
  const end = (back) => {
    if (settled) return;
    settled = true;
    clearTimeout(wait);
    cv?.removeEventListener('webglcontextrestored', onBack);
    if (back) revive();
    else giveUp();
  };
  const onBack = () => end(true);
  const wait = setTimeout(() => end(false), RESTORE_MS);
  cv?.addEventListener('webglcontextrestored', onBack);
}

function getCore() {
  clearTimeout(linger);
  if (unavailable) return null;
  if (core && !core.lost) return core;
  opened++;
  core = acquireCore(onLost);
  if (!core) unavailable = true;
  else if (core.softBy === 'name') softSeen = true;
  return core;
}

function bumpRects() {
  rectRev++;
  rectBumped = performance.now();
}

/** Every stage that moves runs on a while: the pointer moved, the window came back. */
function wakeAll(ms) {
  const now = performance.now();
  let any = false;
  for (const s of stages) if (!s.still && s.visible) { wake(s, now, ms); any = true; }
  if (any) kick();
}

function wake(s, now, ms) {
  if (s.still) return;
  s.wakeUntil = Math.max(s.wakeUntil, now + ms);
}

/** A stage that naps: running a turn, moving, built. */
const napper = (s) => !!s.spec.live && !s.still && !!s.pal;
const napping = () => {
  for (const s of stages) if (napper(s)) return true;
  return false;
};

/** The next nap, while a stage runs a turn; none (no timer at all) while every stage rests. */
function napSoon() {
  clearTimeout(nap);
  nap = 0;
  if (!napping()) return;
  nap = setTimeout(() => {
    nap = 0;
    if (!hidden()) {
      naps++;
      const now = performance.now();
      for (const s of stages) {
        if (!napper(s) || !s.visible) continue;
        wake(s, now, NAP_MS);
        // every other nap or so, a blink inside it
        if ((naps + s.id) % 2 === 0 && s.anim.blinkT < 0) s.anim.nextBlink = s.anim.time + 0.15 + Math.random() * 0.5;
      }
      kick();
    }
    napSoon();
  }, NAP_EVERY_MS * (0.8 + Math.random() * 0.4));
}

function motionTurned(less) {
  motionOff = less;
  for (const s of stages) if (s.pal) motion(s);
  napSoon();
  kick();
}

let dprMq = null;
const onDpr = () => {
  dprMq?.removeEventListener('change', onDpr);
  watchDpr();
  for (const s of stages) {
    const px = s.px;
    const pw = s.pxW;
    sizeOf(s);
    if (s.pal && (s.px !== px || s.pxW !== pw)) {
      try { aim(s); } catch { /* drawn next time */ }
    }
    s.dirty = true;
  }
  kick();
};
function watchDpr() {
  if (typeof matchMedia !== 'function') return;
  dprMq = matchMedia(`(resolution: ${globalThis.devicePixelRatio || 1}dppx)`);
  dprMq.addEventListener('change', onDpr);
}

function wire() {
  if (wired) return;
  wired = true;
  addEventListener('pointermove', (e) => {
    if (e.pointerType === 'touch') return;
    pointer.x = e.clientX; pointer.y = e.clientY; pointer.in = true;
    if (performance.now() - rectBumped > RECT_MS) bumpRects();
    wakeAll(SETTLE_MS);
  }, { passive: true });
  document.documentElement.addEventListener('pointerleave', () => { pointer.in = false; wakeAll(SETTLE_MS); });
  addEventListener('blur', () => { pointer.in = false; wakeAll(SETTLE_MS); });
  addEventListener('resize', () => { bumpRects(); for (const s of stages) s.dirty = true; kick(); }, { passive: true });
  document.addEventListener('visibilitychange', () => {
    last = 0;
    if (hidden()) return;
    for (const s of stages) s.dirty = true;
    kick();
  });
  addEventListener('scroll', () => { scrolledAt = performance.now(); bumpRects(); }, { capture: true, passive: true });
  motionOff = lessMotion();
  onMotion(motionTurned);
  watchDpr();
  io = typeof IntersectionObserver === 'undefined' ? null : new IntersectionObserver((es) => {
    bumpRects();
    for (const e of es) {
      const s = e.target.__pps;
      if (!s) continue;
      s.visible = e.isIntersecting;
      if (s.visible) s.dirty = true;
    }
    kick();
  }, { rootMargin: '64px' });
  ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(() => { bumpRects(); kick(); });
}

/** The camera for a stage, worked out once (and again on a resize or a new bot), kept as a pose. */
function aim(s) {
  const c = core.camera;
  s.pal.yaw = 0;
  s.anim.update(0);
  framePortrait(c, s.pal, WINDOWS[s.cut.win], 0.16, 0.1, s.pxW / s.pxH);
  s.cam = { p: c.position.clone(), q: c.quaternion.clone() };
}

function build(s) {
  paintStage(s.spec.tones || null);
  const pal = new Pal(s.spec.combo, { look: 'ink', harness: s.spec.harness || null, theme: s.spec.theme, state: s.spec.live ? 'active' : 'idle', ink: s.cut.small ? SMALL.ink : 1 });
  pal.shadowBase = s.spec.theme === 'dark' ? 0.55 : 0.32;
  pal.holder.userData.pal = true;
  pal.setBadgeScale(1.3);
  dress(pal, { halo: s.cut.halo, small: s.cut.small, edge: !!s.spec.edge });
  core.scene.add(pal.holder);
  s.still = stillOf(s);
  const anim = new Animator(pal, { reduced: s.still });
  anim.glowBase = s.spec.live ? 0.92 : 0.22;
  if (s.still) anim.freeze(true, 0);
  s.pal = pal; s.anim = anim;
  aim(s);
  // Its programs compile before its first frame: until then it is not drawn (and asks for no frame).
  s.ready = false;
  const c = core;
  c.warm(pal.holder).then(() => {
    if (s.pal !== pal || c !== core) return;
    s.ready = true;
    s.dirty = true;
    kick();
  });
}

/** Motion on or off (reduced motion, a software renderer): a still pose, or the clips and the cursor again. */
function motion(s) {
  const still = stillOf(s);
  if (still === s.still) return;
  s.still = still;
  s.anim.reduced = still;
  if (still) {
    s.anim.freeze(true, 0);
    s.spin = 0; s.look.x = s.look.y = 0; s.pop = 1; s.wakeUntil = 0;
  } else {
    s.anim.freeze(false);
    if (s.steady !== 'idle') s.anim.play(s.steady);
    wake(s, performance.now(), SETTLE_MS);
  }
  s.dirty = true;
}

function drop(s) {
  if (!s.pal) return;
  try { core?.scene.remove(s.pal.holder); s.pal.dispose(); } catch { /* a lost context */ }
  s.pal = null;
}

/** The stage's cut (cut.ts) and its portrait picture in device pixels: `size` is the pal's height. */
function sizeOf(s) {
  const h = s.spec.size;
  const dpr = Math.min(2, Math.max(1, dprNow(s)));
  s.cut = cutFor(h, !!s.spec.harness);
  s.pxH = Math.max(8, Math.round(h * dpr));
  s.pxW = Math.max(6, Math.round(h * s.cut.aspect * dpr));
  s.px = s.pxH;
  s.baseYaw = yawOf(s.spec.facing, s.spec.yaw);
  if (s.canvas.width !== s.pxW) s.canvas.width = s.pxW;
  // a jump's headroom goes with the old size; the next frame asks for it again
  setHeadroom(s, 0);
  if (s.canvas.height !== s.pxH) s.canvas.height = s.pxH;
}

/** The sky a jump needs above the stage's picture, in device pixels (0: none). */
function headroomOf(s) {
  const a = s.anim;
  if (s.still || !a) return 0;
  const k = Math.max(skyOf(a.clip), a.blendT < 1 ? skyOf(a.prevClip) : 0);
  return k ? Math.round(s.pxH * k) : 0;
}

/**
 * The picture grows (or goes back) by `extra` device pixels at the top: the canvas is that much taller and
 * stands out of the top of its stage (.pps-jump, --pps-hr in pillpal.css), the stage's own box and the
 * feet staying where they are. `pass`: a jump the pal was not clicked into (a spawn's drop, the merged
 * spin-hop) plays on its own, so pointers go through the taller canvas to what is around it (.pps-pass);
 * the stage's own box still takes them (the listeners are on the stage).
 */
function setHeadroom(s, extra, pass = false) {
  const el = s.canvas.parentElement;
  const through = extra > 0 && pass;
  if (el && el.classList.contains('pps-pass') !== through) el.classList.toggle('pps-pass', through);
  if (extra === s.headroomPx) {
    // the stage's class list can be written again from outside (new props): keep the jump's class on it
    if (extra > 0 && el && !el.classList.contains('pps-jump')) el.classList.add('pps-jump');
    return;
  }
  s.headroomPx = extra;
  const h = s.pxH + extra;
  if (s.canvas.height !== h) s.canvas.height = h;
  s.rect = null;
  if (!el) return;
  if (extra > 0) {
    el.classList.add('pps-jump');
    el.style.setProperty('--pps-hr', String(h / s.pxH));
  } else {
    el.classList.remove('pps-jump');
    el.style.removeProperty('--pps-hr');
  }
}
const cutKey = (s) => (s.cut ? `${s.cut.win}${s.cut.small ? 's' : ''}` : '');

function kick() {
  if (raf || !stages.size || hidden()) return;
  asked++;
  raf = requestAnimationFrame(tick);
}

/** It has something to show this frame (beyond a change it already marked). */
function moving(s, now) {
  if (s.dragging) return true;
  // still: only a click's acknowledgement (a smile and a glow, nothing moving) runs frames
  if (s.still) return s.anim?.clip === 'click_reduced';
  return Math.abs(s.spin) > 1e-3 || s.pop < 1 || s.eyes || LOOPS.has(s.steady) || s.anim.busy || now < s.wakeUntil;
}

function tick(now) {
  raf = 0;
  if (!core || core.lost || hidden()) return;
  // Not yet: too soon after the last frame, or the page is scrolling. Asked again next frame.
  if (now - drawnAt < FRAME_MS || now - scrolledAt < SCROLL_HOLD_MS) {
    asked++;
    raf = requestAnimationFrame(tick);
    return;
  }
  drawnAt = now;
  ticks++;
  const dt = last ? Math.min(0.05, Math.max(0, (now - last) / 1000)) : 1 / 60;
  last = now;
  const due = [];
  let more = false;
  for (const s of stages) {
    if (!s.visible || !s.pal || !s.ready) continue;
    if (moving(s, now)) { due.push(s); s.ran = true; more = true; }
    else if (s.ran) { s.ran = false; s.dirty = true; due.push(s); } // its settled pose, once
    else if (s.dirty) due.push(s);
  }
  // the stage drawn longest ago goes first: a long page of stages shares the frames, none starves
  due.sort((a, b) => a.seen - b.seen);
  const t0 = performance.now();
  let drew = 0;
  for (const s of due) {
    if (drew >= PER_FRAME || (drew > 0 && performance.now() - t0 > BUDGET_MS)) { more = true; break; }
    // each advances by its own clock, so one that waited a frame catches up
    const step = (now - (s.at || now - dt * 1000)) / 1000;
    s.at = now;
    s.seen = ticks;
    drew++;
    try {
      advance(s, Math.min(0.05, Math.max(0, step)));
      draw(s);
    } catch {
      s.dirty = false;
    }
  }
  if (more) kick();
  else last = 0;
}

/** The stage's box on screen, read again only when something may have moved it. */
function rectOf(s) {
  if (s.rectRev !== rectRev || !s.rect) {
    const r = s.canvas.getBoundingClientRect();
    // mid-jump the canvas stands taller than its stage: the stage's own box is its lower part
    const k = s.headroomPx ? s.pxH / (s.pxH + s.headroomPx) : 1;
    s.rect = k === 1 ? r : { left: r.left, width: r.width, top: r.bottom - r.height * k, height: r.height * k };
    s.rectRev = rectRev;
  }
  return s.rect;
}

function advance(s, dt) {
  const { anim, pal } = s;
  // the steady clip loops; a one-shot clip has played and gone back to idle
  if (!s.still && LOOPS.has(s.steady) && anim.clip === 'idle' && !anim.queue.length) {
    s.gap -= dt;
    if (s.gap <= 0) { anim.play(s.steady); s.gap = s.spec.calm ? CALM_GAP[s.steady] : s.steady === 'tool' ? 0.45 : 0.05; }
  }
  // where the cursor is, from the stage's centre: the head turns a little, the eyes follow further
  let tx = 0, ty = 0;
  if (pointer.in && !s.still) {
    const r = rectOf(s);
    const reach = Math.max(220, r.width * 2.2);
    tx = Math.max(-1, Math.min(1, (pointer.x - (r.left + r.width / 2)) / reach));
    ty = Math.max(-1, Math.min(1, -(pointer.y - (r.top + r.height * 0.42)) / reach));
  }
  const k = 1 - Math.exp(-dt * 7);
  s.look.x += (tx - s.look.x) * k;
  s.look.y += (ty - s.look.y) * k;
  // still catching up with the cursor: frames go on until the eyes are there
  s.eyes = Math.abs(tx - s.look.x) > 2e-3 || Math.abs(ty - s.look.y) > 2e-3;
  if (!s.dragging) {
    s.orbit += s.spin * dt;
    s.spin *= Math.exp(-dt * 3.2);
    if (Math.abs(s.spin) < 1e-3) s.spin = 0;
  }
  const tracking = !s.still && (Math.abs(s.look.x) > 1e-3 || Math.abs(s.look.y) > 1e-3);
  anim.pointer.active = tracking;
  anim.pointer.x = s.look.x;
  anim.pointer.y = s.look.y;
  pal.yaw = s.baseYaw + s.orbit + (s.still ? 0 : s.look.x * 0.42);
  anim.update(s.still && anim.clip !== 'click_reduced' ? 0 : dt);
  if (!s.still) pal.pivot.rotation.x += -s.look.y * 0.14;
  // the Crown Halo pops in after a harness swap
  if (s.pop < 1) {
    s.pop = Math.min(1, s.pop + dt / 0.42);
    const u = s.pop;
    const back = 1 + 2.4 * Math.pow(u - 1, 3) + 1.4 * Math.pow(u - 1, 2);
    if (pal.glyphG) pal.glyphG.scale.multiplyScalar(s.still ? 1 : Math.max(0.2, back));
  }
}

function draw(s) {
  const c = core;
  // set right before the picture is painted: a canvas resized and left unpainted would flash blank
  const extra = headroomOf(s);
  setHeadroom(s, extra, extra > 0 && !clicked(s.anim));
  c.camera.position.copy(s.cam.p);
  c.camera.quaternion.copy(s.cam.q);
  if (extra > 0) {
    // the same frame, with sky above it: the camera's view offset reaches up past the frame's top
    const h = s.pxH + extra;
    c.camera.setViewOffset(s.pxW, s.pxH, 0, -extra, s.pxW, h);
    try {
      c.draw(s.pal.holder, s.spec.theme, s.pxW, h, s.ctx, s.pxW / s.pxH);
    } finally {
      c.camera.clearViewOffset();
    }
  } else c.draw(s.pal.holder, s.spec.theme, s.pxW, s.pxH, s.ctx);
  s.dirty = false;
  s.frames++;
  frames++;
  if (s.frames === 1) s.drawn?.();
}

function swapHarness(s, harness) {
  const pal = s.pal;
  if (!harness || !pal.glyphG) {
    const clip = s.anim.clip;
    drop(s); build(s); s.pop = s.still ? 1 : 0;
    s.anim.update(0);
    if (clip !== 'idle' && !s.still) s.anim.play(clip);
    return;
  }
  pal.harness = normalizeHarness(harness);
  pal.opts.harness = harness;
  pal.iconMat.map = iconTexture(pal.harness, pal.theme);
  pal.iconMat.needsUpdate = true;
  pal.glow.color.set(pal.harnessHex());
  s.pop = s.still ? 1 : 0;
}

/**
 * Where a stage hears its pointer: the stage's own element (the canvas's parent), first (capture), so the same
 * listeners hear a press on the canvas and, while the canvas lets pointers through (.pps-pass), one on the stage's box.
 */
const hitOf = (s) => s.canvas.parentElement ?? s.canvas;
const CAPTURE = { capture: true };

function attachDrag(s) {
  const el = hitOf(s);
  let x0 = 0, t0 = 0, id = -1, sx = 0, sy = 0;
  const down = (e) => {
    if (e.button !== 0 && e.pointerType === 'mouse') return;
    id = e.pointerId; x0 = e.clientX; t0 = performance.now();
    sx = e.clientX; sy = e.clientY; s.dragMoved = 0;
    s.dragging = true; s.spin = 0;
    // the element pressed (the canvas, or the stage's box while the canvas lets pointers through) keeps the drag
    try { (e.target instanceof Element ? e.target : el).setPointerCapture(id); } catch { /* gone */ }
    kick();
  };
  const move = (e) => {
    if (!s.dragging || e.pointerId !== id) return;
    s.dragMoved = Math.max(s.dragMoved, Math.hypot(e.clientX - sx, e.clientY - sy));
    const dx = e.clientX - x0;
    const t = performance.now();
    const turnBy = (dx / Math.max(120, s.spec.size)) * Math.PI;
    s.orbit = (s.orbit + turnBy) % TAU;
    s.spin = turnBy / Math.max(0.008, (t - t0) / 1000);
    x0 = e.clientX; t0 = t;
    s.dirty = true;
    kick();
  };
  const up = (e) => {
    if (e.pointerId !== id) return;
    s.dragMoved = Math.max(s.dragMoved, Math.hypot(e.clientX - sx, e.clientY - sy));
    s.dragging = false; id = -1;
    if (performance.now() - t0 > 90) s.spin = 0;
    s.spin = Math.max(-12, Math.min(12, s.spin));
    if (s.still) s.spin = 0;
    s.dirty = true;
    kick();
  };
  el.addEventListener('pointerdown', down, CAPTURE);
  el.addEventListener('pointermove', move, CAPTURE);
  el.addEventListener('pointerup', up, CAPTURE);
  el.addEventListener('pointercancel', up, CAPTURE);
  return () => {
    el.removeEventListener('pointerdown', down, CAPTURE);
    el.removeEventListener('pointermove', move, CAPTURE);
    el.removeEventListener('pointerup', up, CAPTURE);
    el.removeEventListener('pointercancel', up, CAPTURE);
  };
}

// A pointer that travels further than this between press and release is a drag (a spin, a scroll), not a click.
const CLICK_SLOP = 8;

/** A click (a press and a release in place) plays a click reaction; a drag does not. */
function attachClick(s) {
  const el = hitOf(s);
  let x0 = 0, y0 = 0, id = -1, moved = 0, lastType = '';
  // A decoration beside a text box (the composer's pal): pressing it leaves the focus where it was.
  // Not on a turntable (its drag), and never for touch (the page's own scroll and tap).
  const keepFocus = (e) => !s.spec.interactive && e.pointerType !== 'touch';
  const down = (e) => {
    if (e.button !== 0 && e.pointerType === 'mouse') return;
    id = e.pointerId; x0 = e.clientX; y0 = e.clientY; moved = 0; lastType = e.pointerType;
    if (keepFocus(e)) e.preventDefault();
  };
  // some browsers still move the focus on the mouse's own press once its pointerdown is cancelled; never the
  // mousedown that follows a tap (touch keeps the page's own behaviour)
  const mdown = (e) => { if (e.button === 0 && !s.spec.interactive && lastType !== 'touch') e.preventDefault(); };
  const move = (e) => {
    if (e.pointerId !== id) return;
    moved = Math.max(moved, Math.hypot(e.clientX - x0, e.clientY - y0));
  };
  const cancel = () => { id = -1; };
  const click = () => {
    const far = moved > CLICK_SLOP || (s.dragMoved || 0) > CLICK_SLOP;
    moved = 0; s.dragMoved = 0; id = -1;
    if (far) return;
    poke(s);
  };
  el.addEventListener('pointerdown', down, CAPTURE);
  el.addEventListener('mousedown', mdown, CAPTURE);
  el.addEventListener('pointermove', move, CAPTURE);
  el.addEventListener('pointercancel', cancel, CAPTURE);
  el.addEventListener('click', click, CAPTURE);
  return () => {
    el.removeEventListener('pointerdown', down, CAPTURE);
    el.removeEventListener('mousedown', mdown, CAPTURE);
    el.removeEventListener('pointermove', move, CAPTURE);
    el.removeEventListener('pointercancel', cancel, CAPTURE);
    el.removeEventListener('click', click, CAPTURE);
  };
}

/**
 * A click reaction: `id`, or one picked at random (never the same group twice running). With reduced
 * motion, a smile and a glow with nothing moving. The steady loop (thinking, tool, approval) is kept and
 * comes back a beat after. Returns the clip played, or null (no bot drawn).
 */
function poke(s, id) {
  if (!s.pal) return null;
  // a click never cuts into a one-shot (a spawn's drop, a merged spin, a post, an error): its scale and waking
  // eyes are not blended, so it would pop. Asked for by id (the tests), it plays.
  if (!id && ONCE.has(s.anim.clip)) return null;
  let clip;
  if (s.still) clip = 'click_reduced';
  else if (id) clip = id;
  else {
    const picked = pickClickClip(s.steady, s.lastClickGroup);
    s.lastClickGroup = picked.group;
    clip = picked.clip;
  }
  s.anim.play(clip);
  // the loop comes back a beat after; a calm stage keeps its own longer rest
  if (!s.still && LOOPS.has(s.steady)) s.gap = s.spec.calm ? Math.max(s.gap, 0.65) : 0.65;
  s.dirty = true;
  wake(s, performance.now(), SETTLE_MS);
  kick();
  return clip;
}

let ids = 0;

/**
 * A live stage in `canvas`, or null (no WebGL2, a lost context twice, or the pool is full): keep the
 * still picture. `spec`: { combo, harness, theme, size (the pal's height), dpr, reduced, interactive, clickable
 * (a click plays a click reaction; on unless false), live, calm, facing, yaw, edge }. Under 28px there is no figure (the capsule): no stage.
 * `on`: { drawn() after the first frame, lost() when the context went and did not come back }.
 */
export function mountStage(canvas, spec, on = {}) {
  if (stages.size >= MAX_STAGES) return null;
  if (cutFor(spec.size).capsule) return null;
  // A software renderer already found by its name, or confirmed slow by its cost: no context (and no three, no
  // studio lighting) is made to find it again, one per mount. A single slow reading still opens one, to measure again.
  if ((softSeen || costHeld()) && !forced()) return null;
  if (!getCore()) return null;
  // A software renderer (a machine with no GPU, a headless browser): no stage at all. The avatar keeps
  // its still picture, drawn once, so a page never pays for a bot's scene on its own CPU.
  if (softNow()) { lingerIfEmpty(); return null; }
  wire();
  const s = {
    id: ids++, canvas, ctx: canvas.getContext('2d'), spec: { ...spec }, pal: null, anim: null, cam: null,
    px: 0, pxW: 0, pxH: 0, cut: null, baseYaw: 0, visible: true, dirty: true, frames: 0, at: 0, seen: 0, ran: false,
    look: { x: 0, y: 0 }, eyes: false, orbit: 0, spin: 0, dragging: false, pop: 1, steady: 'idle', gap: 0,
    still: false, wakeUntil: 0, rect: null, rectRev: 0, ready: false, dragMoved: 0, lastClickGroup: null, headroomPx: 0,
    drawn: on.drawn, lost: on.lost, undrag: null, unclick: null,
  };
  if (!s.ctx) { lingerIfEmpty(); return null; }
  try {
    sizeOf(s);
    build(s);
  } catch {
    drop(s);
    lingerIfEmpty();
    return null;
  }
  canvas.__pps = s;
  stages.add(s);
  io?.observe(canvas);
  ro?.observe(canvas);
  if (spec.interactive) s.undrag = attachDrag(s);
  if (spec.clickable !== false) s.unclick = attachClick(s);
  wake(s, performance.now(), SETTLE_MS);
  if (!nap) napSoon();
  kick();
  return {
    /** New props: a new bot, harness, theme, size or motion setting redraws; the rest is kept. */
    update(next) {
      const prev = s.spec;
      s.spec = { ...prev, ...next };
      if (!s.pal) { sizeOf(s); return; } // the context is away: built from these when it comes back
      const combo = JSON.stringify(prev.combo) !== JSON.stringify(s.spec.combo);
      const was = cutKey(s);
      const edged = !!prev.edge !== !!s.spec.edge;
      if (prev.size !== s.spec.size || prev.dpr !== s.spec.dpr || !!prev.harness !== !!s.spec.harness || prev.facing !== s.spec.facing || prev.yaw !== s.spec.yaw || edged) {
        const px = s.pxH, pw = s.pxW;
        sizeOf(s);
        // a new cut (window, small cut, halo) or shadow is a new bot; a new size alone is a new camera
        if (!combo && (cutKey(s) !== was || edged)) { drop(s); build(s); }
        else if (!combo && (px !== s.pxH || pw !== s.pxW)) aim(s);
      }
      if (combo) { drop(s); build(s); }
      else if ((prev.harness || null) !== (s.spec.harness || null)) swapHarness(s, s.spec.harness);
      if (!combo && prev.live !== s.spec.live) s.anim.glowBase = s.spec.live ? 0.92 : 0.22;
      if (!combo && prev.reduced !== s.spec.reduced) motion(s);
      // a turn started or ended: naps begin, or stop with the last live stage
      if (!!prev.live !== !!s.spec.live || prev.reduced !== s.spec.reduced) napSoon();
      if (prev.tone !== s.spec.tone) paintStage(s.spec.tones || null);
      if ((prev.theme !== s.spec.theme || prev.tone !== s.spec.tone) && s.pal) { s.pal.setTheme(s.spec.theme); s.pal.shadowBase = s.spec.theme === 'dark' ? 0.55 : 0.32; }
      if (!!prev.interactive !== !!s.spec.interactive) {
        s.undrag?.(); s.undrag = s.spec.interactive ? attachDrag(s) : null;
      }
      if ((prev.clickable !== false) !== (s.spec.clickable !== false)) {
        s.unclick?.(); s.unclick = s.spec.clickable !== false ? attachClick(s) : null;
      }
      s.dirty = true;
      wake(s, performance.now(), SETTLE_MS);
      kick();
    },
    /** The clip for the agent's state: a loop (thinking, tool, approval) holds; the others play once, then idle. */
    clip(id) {
      const c = id || 'idle';
      if (!s.pal || s.still) { s.steady = ONCE.has(c) ? 'idle' : c; s.dirty = true; kick(); return; }
      if (ONCE.has(c)) { s.anim.play(c); s.steady = 'idle'; }
      else if (LOOPS.has(c)) { if (s.steady !== c) { s.steady = c; s.anim.play(c); s.gap = 0; } }
      else { if (LOOPS.has(s.anim.clip)) s.anim.play('idle'); s.steady = 'idle'; }
      kick();
    },
    /** A click reaction (one picked at random when `id` is left out): the clip played, or null. */
    poke(id) {
      return poke(s, id);
    },
    /** Where the bot stands now (for the tests). */
    pose() {
      const p = s.pal;
      if (!p) return null;
      return {
        yaw: p.pivot.rotation.y, pitch: p.pivot.rotation.x, lookX: p.eyeLook.x, lookY: p.eyeLook.y, orbit: s.orbit,
        harness: p.glyphG ? p.harness : null, icon: p.iconMat?.map?.uuid ?? null, clip: s.anim.clip, steady: s.steady,
        frames: s.frames, reduced: !!s.still, visible: s.visible, px: s.px, w: s.pxW, h: s.pxH,
        win: s.cut.win, halo: s.cut.halo, small: s.cut.small, baseYaw: s.baseYaw,
        ring: p.ringMat ? '#' + p.ringMat.color.getHexString().toUpperCase() : null,
      };
    },
    dispose() {
      unhook(s);
      drop(s);
      if (!napping()) { clearTimeout(nap); nap = 0; }
      lingerIfEmpty();
    },
  };
}

/** How the stages stand (the tests read it). */
export function liveStats() {
  let visible = 0;
  for (const s of stages) if (s.visible) visible++;
  const checks = core && !core.lost && core.renderer ? core.renderer.debug.checkShaderErrors : null;
  return { stages: stages.size, visible, frames, losses, unavailable, running: !!raf, soft: !!core?.soft || softSeen || costHeld(), core: core && !core.lost ? core.refs : 0, opened, asked, napping: !!nap, checks, cost: costStats() };
}
