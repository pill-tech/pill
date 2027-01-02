// A file drawn by the app's shell, for the web views that give a frame no thread of its own (`offstage.ts`): WebKit's, in the
// app for the Mac, for Linux, and for iPhone and iPad, and Android's. The shell keeps a second web view that is never shown, with a process to itself that is not
// the app's, puts the same script in it the frame has (`offstage.frame.ts`), and hands the points back as a PNG. A file's
// time up, or its tile gone, the shell ends that process, whatever it is doing.
//
// The page names a file's text and a size, and nothing else: the view has no address, no storage, no way out, and nothing of
// the shell's (`pill/desktop/src/offstage.rs`; `PillOffstage.swift` and `OffstageService.kt` in `pill/mobile`). This is the page's half: what the shell is asked, and what is made of its
// answers, in the same words the frame's are (`Frame`).

import { phoneOffstage } from "../../platform/native";
import type { CapacitorGlobal, NativeOffstageTransport, PillDesktopApi } from "../../platform/native";
import { CANVAS_MOST, TooLarge, wellFormed } from "./bounds";
import { Unread } from "./keep";
import type { Frame, Told } from "./offstage";

/** The shell stopped the file, or the file brought the view's process down: it had its time. */
export class OverTime extends Error {}
/** The shell has no such view for this page, or will not have one: files are drawn as if there were none. */
export class Unavailable extends Unread {}
/** The view is not there any more, or was not to be had just then: that says nothing of the file, nor of whether there is one. */
export class Gone extends Unread {}
/** The shell takes no file so long (`textMost`): it is not asked, and the file is drawn as if there were no such view. */
export class TooLong extends TooLarge {}
/** Nothing was asked for a while: the view goes, with nothing to stop in it. */
export class Idle extends Error {}

/** How long between two tries while another of Pill's windows has the view. */
const TURN_MS = 250;
/**
 * A drawing with words of a page in it, as every page and slide is drawn: a view that opens it and does not paint it would
 * do so with every file, and each would be taken for a slow one. So it is painted before the view is given a file.
 */
const PROBE_SIDE = 8;
const PROBE = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${PROBE_SIDE} ${PROBE_SIDE}"><foreignObject width="${PROBE_SIDE}" height="${PROBE_SIDE}"><div xmlns="http://www.w3.org/1999/xhtml">-</div></foreignObject></svg>`;
/** The largest PNG of `CANVAS_MOST` points: each of them as it is, and the little a PNG adds. */
const PNG_MOST = CANVAS_MOST * 4 + 1024 * 1024;
const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

/** The shell's drawing view, where this page is in a shell that has one (`window.__PILL_DESKTOP__.offstage`, or a phone's `PillNative`), else null. */
export function nativeTransport(g: unknown = globalThis): NativeOffstageTransport | null {
  try {
    const api = (g as { __PILL_DESKTOP__?: PillDesktopApi }).__PILL_DESKTOP__?.offstage;
    return api && typeof api.open === "function" && typeof api.paint === "function" && typeof api.close === "function" ? api : phoneOffstage((g as { Capacitor?: CapacitorGlobal }).Capacitor);
  } catch {
    return null;
  }
}

/** What the shell's refusal means here. Its words are a fixed few (`Fault` in `offstage.rs`, `OffstageFault` on a phone); any other is a shell that lets this page ask for nothing. */
function faultOf(e: unknown): Error {
  switch (typeof e === "string" ? e : e instanceof Error ? e.message : "") {
    case "timeout":
    case "died":
      return new OverTime("Too slow to be drawn");
    case "refused":
      return new TooLarge();
    case "failed":
      return new Error("Not drawn");
    case "busy":
      return new Unread("The drawing view stopped");
    case "gone":
      return new Gone("The drawing view stopped");
    default:
      return new Unavailable("No drawing view");
  }
}

const isBusy = (e: unknown): boolean => e === "busy" || (e instanceof Error && e.message === "busy");

/** The answer's bytes, however the shell's bridge carries them; null for anything else, and past `PNG_MOST`. */
function bytesOf(got: unknown): Uint8Array<ArrayBuffer> | null {
  if (got instanceof ArrayBuffer) return got.byteLength <= PNG_MOST ? new Uint8Array(got) : null;
  if (got instanceof Uint8Array || Array.isArray(got)) return got.length <= PNG_MOST ? Uint8Array.from(got as ArrayLike<number>) : null;
  const text = (got as { pngBase64?: unknown } | null)?.pngBase64;
  if (typeof text !== "string" || text.length > Math.ceil(PNG_MOST / 3) * 4) return null;
  try {
    return Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
  } catch {
    return null;
  }
}

/** Whether `bytes` are a PNG that says it is `across` by `down`: read before it is unpacked, as that is what it takes. */
function isPngOf(bytes: Uint8Array<ArrayBuffer>, across: number, down: number): boolean {
  if (bytes.length < 33 || !PNG.every((b, i) => bytes[i] === b)) return false;
  const head = new DataView(bytes.buffer, bytes.byteOffset);
  return head.getUint32(12) === 0x49484452 && head.getUint32(16) === across && head.getUint32(20) === down;
}

const isSide = (n: number): boolean => Number.isInteger(n) && n >= 1 && n < 16_384;

/** What is being taken down in the shell: no view is asked for before that is done, or it would be taken down with it. */
let shutting: Promise<unknown> = Promise.resolve();

/**
 * The shell's view as a frame that runs `code`. `up` starts it and has it paint once, for `startMs` at the most; while another window has it, it
 * waits its turn (`waits`). `commandMs`: how long the shell lets one question take, should this page be gone by then.
 */
export function nativeFrame(shell: NativeOffstageTransport, code: string, startMs: number, commandMs: number): Frame & { up(): Promise<void>; waits(): boolean } {
  let sessionId: string | undefined;
  let shut: Error | undefined;
  let waits = false;
  const waiting = new Set<(why: Error) => void>();
  /** What `ask` gives, or why this was closed first. */
  const held = <T>(ask: () => Promise<T>): Promise<T> =>
    new Promise<T>((ok, no) => {
      if (shut) return no(shut);
      waiting.add(no);
      void Promise.resolve()
        .then(ask)
        .then(ok, no)
        .finally(() => waiting.delete(no));
    });
  const end = (id: string | undefined, kill: boolean) => {
    const done = Promise.resolve()
      .then(() => shell.close(id === undefined ? { kill } : { sessionId: id, kill }))
      .catch(() => undefined);
    // Nothing of those before is kept: one is added with every view that goes.
    shutting = Promise.all([shutting, done]).then(() => undefined);
  };
  const open = async (as: "drawing" | "slide" | "site", text: string, side: number, timeoutMs: number): Promise<Extract<Told, { t: "opened" }>> => {
    if (shell.textMost !== undefined && text.length > shell.textMost) throw new TooLong();
    // Once it has started, a file is for this view alone: one started anew would take its time from the file's.
    const got = await shell.open({ ...(sessionId === undefined ? {} : { sessionId }), code, as, text: wellFormed(text), side, timeoutMs });
    if (typeof got?.sessionId !== "string") throw new Unavailable("No drawing view");
    // Closed while it opened: what `close` could not name then is ended now.
    if (shut) end(got.sessionId, true);
    sessionId = got.sessionId;
    return { n: 0, t: "opened", drawn: got.drawn === true, title: String(got.title ?? ""), blurb: String(got.blurb ?? "") };
  };
  const paint = async (across: number, down: number, x: number, y: number, w: number, h: number, timeoutMs: number): Promise<Extract<Told, { t: "painted" }>> => {
    if (!isSide(across) || !isSide(down) || across * down > CANVAS_MOST || ![x, y, w, h].every(Number.isFinite)) throw new TooLarge();
    if (sessionId === undefined) throw new Unread("The drawing view stopped");
    const bytes = bytesOf(await shell.paint({ sessionId, across, down, x, y, w, h, timeoutMs }));
    if (!bytes || !isPngOf(bytes, across, down)) throw new TooLarge();
    const points = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    if (shut || points.width !== across || points.height !== down) {
      points.close();
      throw shut ?? new TooLarge();
    }
    return { n: 0, t: "painted", points };
  };
  const ours = (e: unknown): Error => shut ?? (e instanceof Error && e.constructor !== Error ? e : faultOf(e));
  return {
    async ask(q, want) {
      try {
        const told = await held<Told>(() => {
          if (q.t === "open") return open(q.as, q.text, q.side, commandMs);
          if (q.t === "paint") return paint(q.across, q.down, q.x, q.y, q.w, q.h, commandMs);
          // It has a process of its own: whose thread it is on is never asked.
          return Promise.reject("failed");
        });
        return told as Extract<Told, { t: typeof want }>;
      } catch (e) {
        throw ours(e);
      }
    },
    close(why) {
      if (shut) return;
      shut = why;
      for (const no of waiting) no(why);
      waiting.clear();
      end(sessionId, !(why instanceof Idle));
    },
    async up() {
      await held(() => shutting);
      for (;;) {
        try {
          sessionId = undefined;
          await held(() => open("drawing", PROBE, PROBE_SIDE, startMs));
          const { points } = await held(() => paint(PROBE_SIDE, PROBE_SIDE, 0, 0, PROBE_SIDE, PROBE_SIDE, startMs));
          points.close();
          waits = false;
          return;
        } catch (e) {
          if (shut || !isBusy(e)) throw ours(e);
          waits = true;
          await held(() => new Promise((ok) => setTimeout(ok, TURN_MS)));
        }
      }
    },
    waits: () => waits,
  };
}
