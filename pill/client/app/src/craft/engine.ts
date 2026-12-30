// Draws capsules. One WebGL2 context for the page, however many stages: each stage is a plain 2D canvas the drawn
// picture is copied to, so a stage costs nothing until it is asked to draw, and nothing again once it rests.

import { activeLocale } from "../i18n/store";
import { cjkTail } from "../viz/cjkFonts";
import { FRAG, MAX_CAPS, VERT } from "./shader";
import { axis, conj, intoLocal, lin, mul, rot } from "./math";
import type { Q, V3 } from "./math";
import type { Finish } from "./finishes";
import { REVIEW } from "./which";

export interface Cap {
  finish: Finish;
  at: V3;
  q: Q;
  /** How far the cap stands off its seat, along the capsule. 0: shut. */
  gap?: number;
  /** The cap's own turn about the capsule, and its lean (radians), while it is off. */
  twist?: number;
  lean?: number;
  /** The cap's shift sideways while it is off, in the body's space. */
  side?: V3;
  scale?: number;
  fade?: number;
  /** Printed along the body. */
  print?: string;
  /** How much of the print is there, 0 to 1. */
  inked?: number;
  /** The print stands in the middle of the body, a name of several words on two lines: larger than on one. */
  mid?: boolean;
  /** The print is a strength, `559 sessions`: in the middle too, the number near a name's size and what it counts under it. */
  strength?: boolean;
}
export interface Scene {
  caps: readonly Cap[];
  /** The camera: how far, how much it looks down (radians), its lens (degrees, up and down), the height it looks at. */
  cam?: { far?: number; down?: number; lens?: number; y?: number; x?: number };
  floor?: number;
  shade?: number;
  sweep?: number;
  /**
   * They stand apart, with no shadow under them: each is drawn by itself, in a box about it alone, the first over the
   * rest. For many of them on a large stage: otherwise each is looked for in every pixel there is.
   */
  apart?: boolean;
}

interface Begun {
  cv: OffscreenCanvas | HTMLCanvasElement;
  gl: WebGL2RenderingContext;
  pr: WebGLProgram;
  parts: readonly WebGLShader[];
}
interface GL extends Begun {
  u: (n: string) => WebGLUniformLocation | null;
  tex: WebGLTexture;
  /** The name on each row of the print, and when it was last drawn. */
  words: string[];
  used: number[];
}
let begun: Begun | null = null;
const after: (() => void)[] = [];
let held: GL | null | undefined;
/** Capsules drawn so far: what a row was last used in, and whether a stage's draw is still the last. */
let turn = 0;
/** This device took too long at its least: what begins from now on is a picture (`stage.ts`). */
let slow = false;
/** How often the system has taken the drawing away (a phone does, from a page long in the back). */
let lost = 0;

/** Names there can be at once: one, and the one it is changing from. A name on several capsules is set once. */
const ROWS = 4;
const PW = 1024;
const PH = 320;

/** A film or a picture of a page is made on machines that draw in software, a frame at a time. A person's never is. */
const SOFT = REVIEW && typeof location !== "undefined" && new URLSearchParams(location.search).has("film");
/** Asks for the drawing and has its program made, waiting for nothing: whoever asks how it went is who waits. */
function begin(): Begun | null {
  const cv: OffscreenCanvas | HTMLCanvasElement = typeof OffscreenCanvas !== "undefined" ? new OffscreenCanvas(16, 16) : document.createElement("canvas");
  const gl = cv.getContext("webgl2", { alpha: true, premultipliedAlpha: true, antialias: false, depth: false, stencil: false, preserveDrawingBuffer: false, powerPreference: "high-performance", failIfMajorPerformanceCaveat: !SOFT }) as WebGL2RenderingContext | null;
  if (!gl) return null;
  const sh = (t: number, s: string) => {
    const x = gl.createShader(t)!;
    gl.shaderSource(x, s);
    gl.compileShader(x);
    return x;
  };
  const pr = gl.createProgram()!;
  const parts = [sh(gl.VERTEX_SHADER, VERT), sh(gl.FRAGMENT_SHADER, FRAG)];
  for (const x of parts) gl.attachShader(pr, x);
  gl.bindAttribLocation(pr, 0, "p");
  gl.linkProgram(pr);
  return { cv, gl, pr, parts };
}
function finish(b: Begun): GL {
  const { gl, pr } = b;
  if (!gl.getProgramParameter(pr, gl.LINK_STATUS)) throw new Error(`capsule: ${b.parts.map((x) => gl.getShaderInfoLog(x)).join("")}${gl.getProgramInfoLog(pr)}`);
  gl.useProgram(pr);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  const tex = gl.createTexture()!;
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  // a name is drawn in white: as the canvas keeps it, its red is how much of it is there
  gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, PW, PH * ROWS, 0, gl.RED, gl.UNSIGNED_BYTE, new Uint8Array(PW * PH * ROWS));
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  const at = new Map<string, WebGLUniformLocation | null>();
  const u = (n: string) => {
    if (!at.has(n)) at.set(n, gl.getUniformLocation(pr, n));
    return at.get(n)!;
  };
  return { ...b, u, tex, words: Array.from({ length: ROWS }, () => ""), used: Array.from({ length: ROWS }, () => 0) };
}
const attempt = <T,>(f: () => T | null): T | null => {
  try {
    return f();
  } catch (e) {
    console.error(e);
    return null;
  }
};
export function ready(): boolean {
  // taken away: made again, unless it keeps being
  if (held?.gl.isContextLost()) held = ++lost > 4 ? null : undefined;
  if (held === undefined) {
    const b = begun && !begun.gl.isContextLost() ? begun : attempt(begin);
    begun = null;
    held = b && attempt(() => finish(b));
  }
  return !!held;
}
/** Whether what begins now is to be drawn: with nothing to draw it with, or too slowly, it is a picture. */
export const canDraw = (): boolean => !slow && ready();
/** Known not to draw, without waiting to find out: there is nothing to draw with, or it is too slow. */
export const cannotDraw = (): boolean => slow || held === null;
export const tooSlow = (): void => void (slow = true);
/**
 * Has everything made without waiting for it, so the first capsule asked for is only drawn: the program is most of the
 * wait, on a phone. `then` once it is; never, where there is nothing to draw with.
 */
export function warm(then: () => void): void {
  if (held !== undefined) return void (held && then());
  after.push(then);
  if (begun) return;
  const b = attempt(begin);
  if (!b) return void ((held = null), (after.length = 0));
  begun = b;
  const far = b.gl.getExtension("KHR_parallel_shader_compile") as { COMPLETION_STATUS_KHR: number } | null;
  const look = () => {
    // asked for meanwhile, it was waited for there and then
    if (begun === b && far && !b.gl.isContextLost() && !b.gl.getProgramParameter(b.pr, far.COMPLETION_STATUS_KHR)) return void setTimeout(look, 100);
    const all = after.splice(0);
    if (ready()) for (const f of all) f();
  };
  // with no way to ask whether it is made, a while is given it
  setTimeout(look, far ? 100 : 1200);
}

let pen: CanvasRenderingContext2D | null = null;
/** Before a row's words: they stand in the middle (`Cap.mid`). And where that is on the panel, which ends under the cap. */
const MID = "\u0001";
const MID_X = 400;
/** The same, before a strength's: its number's size and what it counts, and the line each stands on. No letter of the
 *  word goes under its line, so the two of them have the panel's whole height. */
const STRONG = "\u0002";
const NUMBER = { size: 224, y: 170 };
const COUNTS = { size: 146, y: 306 };
/** The row a name is printed on: set in the page's own face, fitted to the panel, the first time it is asked for. */
function printed(g: GL, print: string, mid = false, strength = false): number {
  const words = strength ? STRONG + print : mid ? MID + print : print;
  let row = g.words.indexOf(words);
  if (row < 0) {
    row = g.used.indexOf(Math.min(...g.used));
    g.words[row] = words;
    setRow(g, row, words);
  }
  g.used[row] = turn;
  return row;
}
/** The page's own face, at this size. */
function face(pen: CanvasRenderingContext2D, size: number): void {
  const tail = cjkTail(activeLocale());
  pen.font = `600 ${size}px "Instrument Sans", ${tail?.sans ?? "system-ui, sans-serif"}`;
  try {
    (pen as unknown as { letterSpacing: string }).letterSpacing = tail ? "0px" : `${-size * 0.02}px`;
  } catch {}
}
function setRow(g: GL, row: number, words: string): void {
  if (!pen) {
    const c = document.createElement("canvas");
    c.width = PW;
    c.height = PH;
    pen = c.getContext("2d", { willReadFrequently: true })!;
  }
  pen.clearRect(0, 0, PW, PH);
  if (words.startsWith(STRONG)) {
    const [, number = "", counts = ""] = /^(.*)\s(\S+)$/.exec(words.slice(1)) ?? [];
    pen.fillStyle = "#fff";
    pen.textBaseline = "alphabetic";
    pen.textAlign = "center";
    for (const [x, at] of [[number, NUMBER], [counts, COUNTS]] as const) {
      face(pen, at.size);
      const w = pen.measureText(x).width;
      const most = 2 * (MID_X - 20);
      if (w > most) face(pen, Math.floor((at.size * most) / w));
      pen.fillText(x, MID_X, at.y);
    }
  } else if (words) {
    const mid = words.startsWith(MID);
    const lines = mid ? words.slice(1).replace(/\s+(?=\S+$)/, "\n").split("\n") : [words];
    let size = lines.length > 1 ? 150 : 236;
    pen.fillStyle = "#fff";
    pen.textBaseline = "middle";
    face(pen, size);
    const w = Math.max(...lines.map((x) => pen!.measureText(x).width));
    if (w > PW - 40) {
      size = Math.max(72, Math.floor((size * (PW - 40)) / w));
      face(pen, size);
    }
    const half = Math.min(w, PW - 40) / 2;
    pen.textAlign = mid ? "center" : "start";
    lines.forEach((x, i) => pen!.fillText(x, mid ? Math.max(20 + half, MID_X) : 20, PH / 2 + size * (0.03 + (i - (lines.length - 1) / 2) * 0.96), PW - 40));
  }
  g.gl.bindTexture(g.gl.TEXTURE_2D, g.tex);
  g.gl.texSubImage2D(g.gl.TEXTURE_2D, 0, 0, row * PH, g.gl.RED, g.gl.UNSIGNED_BYTE, pen.canvas);
}
/** The page's face came in: what was set in another is set again. */
export function reprint(): void {
  if (held) held.words.fill("\u0000");
}
/** What was drawn on is let go of, once nothing on the page draws: a few MB at a phone's size. The next draw makes its own. */
export function shrink(): void {
  // it would wait for what is under way, and the page with it: once that is done, unless more is drawn meanwhile
  if (!done()) return void (smaller = turn);
  if (held) held.cv.width = held.cv.height = 16;
}

/** A drawing the graphics chip has not done this long after it was asked for (ms) is far too late: in time, it is a few. */
const LATE_MS = 100;
/** The drawing being waited for: its fence, when it was asked for, and which it was (`turn`). One at a time. */
let under: { gl: WebGL2RenderingContext; s: WebGLSync; from: number; turn: number } | null = null;
/** Whether the last one waited for was done in time; null before there is one. */
let quick: boolean | null = null;
/** The drawing after which the canvas is to be let go of (`shrink`). */
let smaller = 0;
/** From here on what has been drawn so far is waited for, if nothing is already. */
function follow(gl: WebGL2RenderingContext): void {
  if (under) return;
  const s = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
  if (!s) return;
  gl.flush();
  const it = (under = { gl, s, from: performance.now(), turn });
  // told by a timer, not by whoever asks next: at rest nobody may, for minutes
  const look = () => {
    if (under !== it) return;
    done();
    if (under === it) return (quick = false), void setTimeout(look, LATE_MS);
    // (Another may be waited for by now: this one is done all the same.) Done by the first look, it was in time, unless
    // the page was held up until now: that may have been its doing, and says nothing.
    if (performance.now() - it.from < 2 * LATE_MS) quick = true;
  };
  setTimeout(look, LATE_MS);
}
/** Whether all that was drawn is done. Asking waits for nothing. */
function done(): boolean {
  if (!under) return true;
  const { gl, s, from, turn: was } = under;
  const lost = gl.isContextLost();
  if (!lost && gl.getSyncParameter(s, gl.SYNC_STATUS) !== gl.SIGNALED) return false;
  gl.deleteSync(s);
  under = null;
  if (performance.now() - from <= LATE_MS) quick = true;
  // more was drawn after it
  if (!lost && turn !== was) follow(gl);
  else if (smaller === turn) shrink();
  return !under;
}
/**
 * The graphics chip has not caught up with what was drawn. Whatever is asked of it now waits its turn, and the page may
 * be held up with it, for as long as that takes (a canvas made larger waits for all of it: tens of seconds, where a
 * Chrome draws in software). Until it is known to be quick, one drawing under way is enough to say so.
 */
export const behind = (): boolean => !done() && (!quick || performance.now() - under!.from > LATE_MS);
/** Drawing may hold the page up here: it is behind, or the last drawing it was asked for came far too late. */
export const lags = (): boolean => behind() || quick === false;

const f = {
  pos: new Float32Array(MAX_CAPS * 3),
  rot: new Float32Array(MAX_CAPS * 9),
  off: new Float32Array(MAX_CAPS * 3),
  crot: new Float32Array(MAX_CAPS * 9),
  scale: new Float32Array(MAX_CAPS),
  fade: new Float32Array(MAX_CAPS),
  ccol: new Float32Array(MAX_CAPS * 4),
  cmat: new Float32Array(MAX_CAPS * 4),
  bcol: new Float32Array(MAX_CAPS * 4),
  bmat: new Float32Array(MAX_CAPS * 4),
  ink: new Float32Array(MAX_CAPS * 3),
};

export interface Look {
  /** The surface under it, as the page draws it. */
  ground: string;
  dark: boolean;
  /** On a dark surface, its metal mirrors the lit room and not the surface: what a small picture of it needs (art/). */
  lit?: boolean;
}

/** Once all that was asked of the graphics chip is done: how long that took (ms). The page goes on meanwhile. */
export async function drained(): Promise<number> {
  const gl = held?.gl;
  const s = gl?.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
  if (!gl || !s) return 0;
  gl.flush();
  const from = performance.now();
  const turns = new MessageChannel();
  while (gl.getSyncParameter(s, gl.SYNC_STATUS) !== gl.SIGNALED && performance.now() - from < 400) {
    await new Promise<unknown>((r) => ((turns.port1.onmessage = r), turns.port2.postMessage(0)));
  }
  turns.port1.close();
  gl.deleteSync(s);
  return performance.now() - from;
}

type Box = readonly [x: number, y: number, w: number, h: number];
/** The part of a stage there is anything on: all of it where a shadow falls, else a round about each capsule. */
function filled(s: Scene, w: number, h: number): Box {
  if (s.shade !== 0) return [0, 0, w, h];
  let [l, t, r, b] = [w, h, 0, 0];
  for (const c of s.caps) {
    const p = onStage(s.cam, c.at, w, h);
    const k = p.k * (c.scale ?? 1) * (1.34 + (c.gap ?? 0) + Math.hypot(...(c.side ?? [0, 0, 0]))) + 2;
    [l, t, r, b] = [Math.min(l, p.x - k), Math.min(t, p.y - k), Math.max(r, p.x + k), Math.max(b, p.y + k)];
  }
  [l, t, r, b] = [Math.max(0, Math.floor(l)), Math.max(0, Math.floor(t)), Math.min(w, Math.ceil(r)), Math.min(h, Math.ceil(b))];
  return [l, t, Math.max(0, r - l), Math.max(0, b - t)];
}
/** The part of a stage one capsule is on: a close box, by its two ends. */
function around(s: Scene, c: Cap, w: number, h: number): Box {
  const k = c.scale ?? 1;
  const long = rot(c.q, [0, 1, 0]);
  const end = (by: number) => onStage(s.cam, [c.at[0] + long[0] * by * k, c.at[1] + long[1] * by * k, c.at[2] + long[2] * by * k], w, h);
  const [a, b] = [end(-0.75), end(0.75 + (c.gap ?? 0))];
  const r = Math.max(a.k, b.k) * k * (0.54 + (c.gap ? 0.2 : 0) + Math.hypot(...(c.side ?? [0, 0, 0]))) + 2;
  const [l, t] = [Math.max(0, Math.floor(Math.min(a.x, b.x) - r)), Math.max(0, Math.floor(Math.min(a.y, b.y) - r))];
  return [l, t, Math.max(0, Math.min(w, Math.ceil(Math.max(a.x, b.x) + r)) - l), Math.max(0, Math.min(h, Math.ceil(Math.max(a.y, b.y) + r)) - t)];
}
const apart = (s: Scene): boolean => !!s.apart && s.shade === 0;
/** How much of a stage is drawn, 0 to 1. */
export function share(s: Scene, w: number, h: number): number {
  if (apart(s)) return w && h ? Math.min(1, s.caps.reduce((all, c) => (([, , x, y]) => all + x * y)(around(s, c, w, h)), 0) / (w * h)) : 0;
  const [, , x, y] = filled(s, w, h);
  return w && h ? (x * y) / (w * h) : 0;
}

/** Draws `s` on `to`, at its own size in device pixels; or only the rows of it in `band` (from the top, and how many). */
export function draw(to: HTMLCanvasElement, s: Scene, look: Look, spp: number, band?: readonly [number, number]): boolean {
  if (!ready()) return false;
  const g = held!;
  const { gl, u, cv } = g;
  const w = to.width;
  const h = to.height;
  if (!w || !h) return false;
  if (cv.width < w || cv.height < h) {
    cv.width = Math.max(cv.width, w);
    cv.height = Math.max(cv.height, h);
  }
  gl.viewport(0, 0, w, h);
  const c2 = to.getContext("2d");
  if (!c2) return false;
  const [from, rows] = band ?? [0, h];
  const each = apart(s);
  const [x, fy, bw, fh] = filled(s, w, h);
  const y0 = Math.max(from, fy);
  const bh = Math.min(from + rows, fy + fh) - y0;
  if (bw <= 0 || bh <= 0) return c2.clearRect(0, from, w, rows), true;
  gl.enable(gl.SCISSOR_TEST);
  gl.scissor(x, h - y0 - bh, bw, bh);
  turn++;
  const cam = s.cam ?? {};
  const far = cam.far ?? 9;
  const down = cam.down ?? 0.12;
  const y = cam.y ?? 0;
  const eye: V3 = [cam.x ?? 0, y + Math.sin(down) * far, Math.cos(down) * far];
  const off = (c: Cap) => Math.hypot(c.at[0] - eye[0], c.at[1] - eye[1], c.at[2] - eye[2]);
  // One that has gone out costs nothing, though each is looked for in every pixel; and the nearest come first, so what is
  // behind them is not drawn to be covered.
  const seen = s.caps.filter((c) => (c.fade ?? 1) >= 0.004);
  const set = (c: Cap, i: number) => {
    const F = c.finish;
    f.pos.set(c.at, i * 3);
    intoLocal(c.q, f.rot, i * 9);
    const cq = mul(axis(0, 0, 1, c.lean ?? 0), axis(0, 1, 0, c.twist ?? 0));
    intoLocal(cq, f.crot, i * 9);
    // it leans about its open edge, so a cap set at an angle still sits over the body
    const seat: V3 = [0, -0.02, 0];
    const r = rot(cq, seat);
    f.off.set([seat[0] - r[0] + (c.side?.[0] ?? 0), seat[1] - r[1] + (c.gap ?? 0) + (c.side?.[1] ?? 0), seat[2] - r[2] + (c.side?.[2] ?? 0)], i * 3);
    f.scale[i] = c.scale ?? 1;
    f.fade[i] = c.fade ?? 1;
    f.ccol.set([...F.cap.rgb, F.cap.metal ? 1 : 0], i * 4);
    f.cmat.set([F.cap.rough, F.cap.flutes, F.cap.depth, F.cap.lathe], i * 4);
    f.bcol.set([...F.body.rgb, F.body.glass ? 1 : 0], i * 4);
    f.bmat.set([F.body.rough, F.body.metal ? 1 : 0, c.print ? (c.inked ?? 1) : 0, c.print ? printed(g, c.print, c.mid, c.strength) : 0], i * 4);
    f.ink.set(F.ink, i * 3);
  };
  const lens = ((cam.lens ?? 22) * Math.PI) / 180;
  gl.uniform2f(u("uRes"), w, h);
  gl.uniform2f(u("uOrg"), 0, 0);
  gl.uniform1i(u("uSpp"), spp);
  gl.uniform3f(u("uEye"), ...eye);
  const cs = Math.cos(down);
  const sn = Math.sin(down);
  gl.uniformMatrix3fv(u("uCam"), false, [1, 0, 0, 0, cs, -sn, 0, sn, cs]);
  gl.uniform1f(u("uFocal"), 1 / Math.tan(lens / 2));
  gl.uniform1i(u("uPrint"), 0);
  gl.uniform1f(u("uPrintRows"), ROWS);
  gl.uniform3fv(u("uGround"), lin(look.ground));
  gl.uniform1f(u("uDark"), look.dark ? (look.lit ? 2 : 1) : 0);
  gl.uniform1f(u("uFloor"), s.floor ?? -1.75);
  gl.uniform1f(u("uShade"), s.shade ?? (look.dark ? 0.85 : 0.3));
  gl.uniform1f(u("uSweep"), s.sweep ?? 9);
  const paint = (n: number) => {
    gl.uniform1i(u("uN"), n);
    gl.uniform3fv(u("uPos"), f.pos);
    gl.uniformMatrix3fv(u("uRot"), false, f.rot);
    gl.uniform3fv(u("uCapOff"), f.off);
    gl.uniformMatrix3fv(u("uCapRot"), false, f.crot);
    gl.uniform1fv(u("uScale"), f.scale);
    gl.uniform1fv(u("uFade"), f.fade);
    gl.uniform4fv(u("uCapCol"), f.ccol);
    gl.uniform4fv(u("uCapMat"), f.cmat);
    gl.uniform4fv(u("uBodyCol"), f.bcol);
    gl.uniform4fv(u("uBodyMat"), f.bmat);
    gl.uniform3fv(u("uInk"), f.ink);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };
  if (each) {
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    for (const c of [...seen].reverse()) {
      const [l, t, cw, ch] = around(s, c, w, h);
      const top = Math.max(t, y0);
      const tall = Math.min(t + ch, y0 + bh) - top;
      if (cw <= 0 || tall <= 0) continue;
      gl.scissor(l, h - top - tall, cw, tall);
      set(c, 0);
      paint(1);
    }
    gl.disable(gl.BLEND);
  } else {
    const caps = seen.sort((a, b) => off(a) - off(b)).slice(0, MAX_CAPS);
    caps.forEach(set);
    paint(caps.length);
  }
  c2.clearRect(0, from, w, rows);
  c2.drawImage(cv as CanvasImageSource, x, cv.height - h + y0, bw, bh, x, y0, bw, bh);
  follow(gl);
  return true;
}
/** Where a point of the world is drawn on a stage `w` by `h`, and how many of its pixels one unit is there. */
export function onStage(cam: Scene["cam"], p: V3, w: number, h: number): { x: number; y: number; k: number } {
  const far = cam?.far ?? 9;
  const down = cam?.down ?? 0.12;
  const f = 1 / Math.tan((((cam?.lens ?? 22) / 2) * Math.PI) / 180);
  const cs = Math.cos(down);
  const sn = Math.sin(down);
  const x = p[0] - (cam?.x ?? 0);
  const y = p[1] - ((cam?.y ?? 0) + sn * far);
  const z = p[2] - cs * far;
  const vy = y * cs - z * sn;
  const vz = y * sn + z * cs;
  const k = (f / -vz) * (h / 2);
  return { x: w / 2 + x * k, y: h / 2 - vy * k, k };
}
/** A turn as the world sees it, undone (a drag's axis into the capsule's own space). */
export const unturn = (q: Q, v: V3): V3 => rot(conj(q), v);
