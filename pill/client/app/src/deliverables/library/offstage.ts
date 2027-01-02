// Where an SVG file or a web page is drawn so that nothing in it can hold up the app: a hidden frame of its own, on a
// thread of its own, taken down with whatever it is doing once a file's time is up or its tile has gone. What is made to
// take for ever takes a few seconds of a thread nobody waits on, and is not drawn again.
//
// The app for the Mac, for Linux and for a phone or tablet draws it in a web view of the shell's that is never shown, with a
// process of its own (`nativeStage.ts`): that is asked for first, wherever the shell has one. What follows is the rest: a
// shell from before it, the app for Windows, and a browser. A file longer than the shell takes (Android's alone has such a
// bound) is drawn in the app, as where there is neither, and the next has the shell's view again.
//
// The frame is the app's sandbox host page once more (`shell/sandboxFrame.ts`), `sandbox="allow-scripts"`, an opaque origin
// that loads nothing, at an address of its own (`sandbox/draw.html`) that has a process to itself (front.rs,
// `SANDBOX_DRAW_ISOLATION`): the app's Views and cards share one, and would be held up with it.
//
// Not every browser gives a frame a thread. Chrome and Edge on a computer do (and so the app for Windows); Safari and every
// WebKit view (the app for the Mac, for Linux, for iPhone and iPad), Firefox, and Chrome on Android run a frame of the
// app's own site on the app's thread. Which this is is never guessed from its name: each frame is made to keep its thread
// busy for a moment (`threadOf`), and is given a file only if the app went on meanwhile. Where it did not, no file is ever
// drawn in one, and `offstage` says so: the file is drawn here, by the rules for that (`still.ts`, `Where`).
//
// That is settled for as long as the page is open, so only by what can't be the moment's: a host with no such page, or a
// frame that held the app up each time it was busy, by no more than it was. An app busy with something else, a hub just
// starting, a frame that died: the file waits (`Unread`), and is asked for again.

import { FRAME_PATH, docMessage, readyOn } from "../../shell/sandboxFrame";
import { frameToken, inlineScript, FRAME_STYLE } from "../../wiki/diagramFrame";
import { clip, TooLarge } from "./bounds";
import { Slow, Unread } from "./keep";
import { Gone, Idle, nativeFrame, nativeTransport, OverTime, TooLong, Unavailable } from "./nativeStage";
import scriptUrl from "./offstage.frame.ts?worker&url";

/** What the frame is asked, and what it says: each answer by its question's `n`. */
export type Asked =
  | { n: number; t: "spin"; ms: number }
  | { n: number; t: "open"; as: "drawing" | "slide" | "site"; text: string; side: number }
  | { n: number; t: "paint"; across: number; down: number; x: number; y: number; w: number; h: number };
export type Told =
  | { n: number; t: "spun"; from: number; to: number }
  | { n: number; t: "opened"; drawn: boolean; title: string; blurb: string }
  | { n: number; t: "painted"; points: ImageBitmap }
  | { n: number; t: "failed" };

/** Its host page: `sandbox/frame.html`'s twin. */
export const DRAW_PATH = FRAME_PATH.replace("frame.html", "draw.html");
/** How long a file may take, read and drawn, before it is stopped; and how long a frame may take to start. */
export const FILE_MOST_MS = 5_000;
const START_MOST_MS = 8_000;
/**
 * How long the shell's own view may take to, told from here. The shell is given `START_MOST_MS` and keeps that time itself,
 * off its main thread; once that thread has been busy for as long, it says the view was not to be had (`Gone`), which is not
 * counted against it. So its word is waited for past its time: one that says nothing by then is counted as one that did not start.
 */
const SHELL_START_MOST_MS = START_MOST_MS + 4_000;
/** How long a frame may take to show whose thread it runs on: past the longest the app is ever busy as it opens. */
const SHOWN_MOST_MS = 5_000;
/** How long after its address has loaded the host page may take to say it is there: one that does not is another page. */
const READY_MOST_MS = 1_500;
/**
 * How long a frame is kept past its last file. The shell ends a view of its own by itself 10 s after its last question
 * (`REST` in `pill/desktop/src/offstage.rs`), so that none is left where this page is asleep, and its timers with it. The
 * page is not told: the next file is asked of a view that has gone, which the shell says (`Gone`, an `Unread`), and the view
 * is let go of here. That file is read again 4 s later (`AGAIN_MS` in `sittings.ts`), in a view started for it.
 */
const IDLE_MS = 8_000;
/**
 * How long a frame keeps its thread busy to show whose it is, each time it is asked. Where frames are known to run apart
 * it holds nobody up, so there it is busy for longer than the app is likely to be.
 */
const SPINS = [30, 60, 90, 30, 60, 90];
const SPINS_APART = [30, 60, 90, 300, 600];
/** So many times the app stood still with it, it is the app's own thread. */
const TOGETHER = 3;
/** So many frames in a row that said nothing though the host has their page, it is this browser that will not have them. */
const SILENT_MOST = 2;
/** How much longer than the frame was busy the app may have stood still, for that to be why. */
const SLACK_MS = 25;

/** A file open in the frame. */
export interface Stage {
  /** Opens it, in place of the last. `drawn`: there is something to paint; with a page, what it calls itself either way. */
  open(as: "drawing" | "slide" | "site", text: string, side?: number): Promise<{ drawn: boolean; title: string; blurb: string }>;
  /** Paints all of it `w` by `h` from `x`, `y`, on points of its own as large as the canvas they are for. */
  paint(across: number, down: number, x: number, y: number, w: number, h: number): Promise<ImageBitmap>;
}

type Question<A = Asked> = A extends unknown ? Omit<A, "n"> : never;
/** What draws the files: a frame here, or the shell's own view. */
export interface Frame {
  ask<K extends Told["t"]>(q: Question, want: K): Promise<Extract<Told, { t: K }>>;
  /** Taken down, whatever it is doing: what waits on it fails with `why`. */
  close(why: Error): void;
}

/**
 * Whose thread a frame is on that was busy `from` one moment `to` another, by when something of the app's `ran`: `apart`
 * where the app went on in between, clear of both ends; `together` where it stood still for as long and hardly longer.
 * Null where that says nothing: the app was busy itself, before or after.
 */
export function threadOf(ran: readonly number[], from: number, to: number): "apart" | "together" | null {
  let [before, between, after] = [-Infinity, 0, Infinity];
  for (const at of ran) {
    if (at <= from + 3) before = Math.max(before, at);
    else if (at >= to - 3) after = Math.min(after, at);
    else between++;
  }
  if (between >= 2) return "apart";
  return !between && after - before <= to - from + SLACK_MS ? "together" : null;
}

/** The host has no page for the frame, and will have none for as long as this one is open: it is from before it. */
class Missing extends Error {}
/** The host has the page, and the frame said nothing: its own request for it failed just then, or it is never let have it. */
class Silent extends Error {}
/** What a host answers that is only starting, or has too much to do. */
const passing = (status: number): boolean => status >= 500 || status === 408 || status === 429;
/** What the frame's page says, and no other: that it is there. */
const READY = "pill-frame-ready";
const gone = () => new DOMException("Aborted", "AbortError");

/** `wait`, for `ms` at the most and only while its tile is there; past either, `drop` lets go of what it waits on, and is told why. */
async function bounded<T>(signal: AbortSignal, ms: number, late: string, wait: Promise<T>, drop: (why: Error) => void = () => undefined): Promise<T> {
  let end: (why: Error) => void = () => undefined;
  const cut = new Promise<never>((_, no) => (end = (why) => (no(why), drop(why))));
  const stop = () => end(gone());
  const timer = setTimeout(() => end(new Unread(late)), ms);
  signal.addEventListener("abort", stop, { once: true });
  if (signal.aborted) stop();
  try {
    return await Promise.race([cut, wait]);
  } finally {
    clearTimeout(timer);
    signal.removeEventListener("abort", stop);
  }
}

let script: Promise<string> | undefined;
/** The frame's script as text: its page may load nothing. A module that imports and exports nothing, so it runs as any script does. */
const scriptText = (): Promise<string> =>
  (script ??= fetch(scriptUrl, { signal: AbortSignal.timeout(START_MOST_MS) })
    .then((r) => (r.ok ? r.text() : Promise.reject(new Error("Not there"))))
    .then(inlineScript)
    .catch(() => ((script = undefined), Promise.reject(new Unread("The drawing frame's script did not come")))));

/** The frame's page: its script alone runs in it, by the nonce, and is told the token it answers with, which is nowhere in the page once it runs. */
const pageOf = (code: string, token: string, nonce: string): string =>
  `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-${nonce}'; style-src 'unsafe-inline'; img-src data:; font-src data:"></head><body><script nonce="${nonce}">((offstageToken) => {document.currentScript.remove();${code}
})("${token}");</script></body></html>`;

/** A frame being started on `code`, and `up` once it has answered: the caller says for how long it may take. */
function raise(code: string): { made: Frame; up: Promise<void> } {
  const [channel, token] = [frameToken(), frameToken()];
  const el = document.createElement("iframe");
  el.setAttribute("sandbox", "allow-scripts");
  el.setAttribute("aria-hidden", "true");
  el.setAttribute("tabindex", "-1");
  el.setAttribute("style", FRAME_STYLE);
  el.className = "dlv-offstage";
  const waiting = new Map<number, { ok: (t: Told) => void; no: (e: Error) => void }>();
  let port: MessagePort | undefined;
  let asked = 0;
  let there = false;
  let shut: Error | undefined;
  let started: () => void = () => undefined;
  let failed: (e: Error) => void = () => undefined;
  const up = new Promise<void>((ok, no) => ((started = ok), (failed = no)));
  const made: Frame = {
    ask: (q, want) =>
      new Promise((ok, no) => {
        if (shut) return no(shut);
        const n = ++asked;
        waiting.set(n, { no, ok: (t) => (t.t === want ? ok(t as Extract<Told, { t: typeof want }>) : no(new Error("Not drawn"))) });
        port!.postMessage({ ...q, n });
      }),
    close(why) {
      if (shut) return;
      shut = why;
      removeEventListener("message", hear);
      port?.close();
      el.remove();
      failed(why);
      for (const w of waiting.values()) w.no(why);
      waiting.clear();
    },
  };
  const hear = (e: MessageEvent) => {
    if (e.source === null || e.source !== el.contentWindow) return;
    if (!there && readyOn(e.data, channel)) {
      there = true;
      el.contentWindow!.postMessage(docMessage(channel, pageOf(code, token, frameToken())), "*");
    } else if (there && (e.data as { type?: unknown } | null)?.type === "pill-offstage" && (e.data as { token?: unknown }).token === token && e.ports[0]) {
      // All else it says, it says over its own port.
      removeEventListener("message", hear);
      port = e.ports[0];
      port.onmessage = ({ data }: MessageEvent<Told>) => {
        const w = waiting.get(data?.n);
        waiting.delete(data?.n);
        w?.ok(data);
      };
      started();
    }
  };
  // Asked of the host by itself: a frame does not tell a page that is not there from a hub just starting.
  if (!proven) void fetch(DRAW_PATH, { method: "HEAD" }).then(({ status }) => (status === 404 || status === 410) && made.close(new Missing()), () => undefined);
  // Loaded, and not a word of it: it is another page, or none, or it was not to be had just then. What the host said
  // of it before may be of another moment, so the page itself is asked for, and read.
  const silent = async () => {
    if (there || shut) return;
    const page = await fetch(DRAW_PATH, { cache: "no-store" }).then(async (r) => (passing(r.status) ? null : r.ok ? await r.text() : ""), () => null);
    if (there || shut) return;
    made.close(page === null ? new Unread("The drawing frame did not start") : page.includes(READY) ? new Silent() : new Missing());
  };
  el.addEventListener("load", () => setTimeout(() => void silent(), READY_MOST_MS), { once: true });
  addEventListener("message", hear);
  el.src = `${DRAW_PATH}#${channel}`;
  document.body.append(el);
  return { made, up };
}

/** Whether `frame` runs apart from the app: asked of the frame itself, as it is the one that will be given the file. Null where that can't be told now. */
async function runsApart(frame: Frame): Promise<boolean | null> {
  let together = 0;
  for (const ms of proven ? SPINS_APART : SPINS) {
    const ran: number[] = [];
    let on = true;
    // Messages, not timers: a page put away has its timers held back, never these.
    const { port1, port2 } = new MessageChannel();
    let next: () => void = () => undefined;
    const again = () => new Promise<void>((ok) => (next = ok));
    port1.onmessage = () => {
      ran.push(Date.now());
      next();
      if (on) port2.postMessage(0);
    };
    port2.postMessage(0);
    try {
      // The app is seen to run before it is asked, and once more after.
      await again();
      const { from, to } = await frame.ask({ t: "spin", ms }, "spun");
      await again();
      const whose = threadOf(ran, from, to);
      if (whose === "apart") return true;
      if (whose === "together" && ++together >= TOGETHER) return false;
    } finally {
      on = false;
      port1.close();
      port2.close();
    }
  }
  return null;
}

let frame: Frame | null = null;
/** What this browser is known to be, for as long as the page is open: one whose frames run apart, or one that draws files here. */
let proven = false;
let here = false;
/** Whether the shell's view has started, and painted, while the page was open; how many times in a row it has not; and whether it is asked for no more. */
let shown = false;
let unstarted = 0;
let shellless = false;
let line: Promise<unknown> = Promise.resolve();
let idle: ReturnType<typeof setTimeout> | undefined;

const letGo = (why: Error): void => {
  frame?.close(why);
  frame = null;
};

/**
 * The shell's own view, started on `code`; null where there is none, or none that starts. Throws where that is not known yet,
 * or its tile has gone. What stops it once may be the moment's: it is asked for again with the next file, twice in all,
 * not counting what only says that it was not to be had (`Gone`).
 */
async function byShell(signal: AbortSignal, code: string): Promise<Frame | null> {
  const shell = shellless ? null : nativeTransport();
  if (!shell) return null;
  let away = document.hidden;
  const made = nativeFrame(shell, code, START_MOST_MS, FILE_MOST_MS);
  try {
    await bounded(signal, SHELL_START_MOST_MS, "The drawing view did not start", made.up(), made.close);
    unstarted = 0;
    shown = true;
    return made;
  } catch (e) {
    made.close(e as Error);
    if (signal.aborted) throw e;
    away ||= document.hidden;
    shellless = e instanceof Unavailable || (!shown && !away && !made.waits() && !(e instanceof Gone) && ++unstarted >= SILENT_MOST);
    if (shellless) return null;
    throw e instanceof Unread ? e : new Unread("The drawing view did not start");
  }
}

/** A frame that runs apart; null where this browser has none. Throws where that is not known yet, or its tile has gone. `tried`: how many before it were silent. */
async function apart(signal: AbortSignal, tried = 0): Promise<Frame | null> {
  // The development server hands the script over in parts, which a frame that may ask for nothing can't put together.
  if (here || import.meta.env.DEV) return null;
  if (frame) return frame;
  const code = await bounded(signal, START_MOST_MS, "The drawing frame's script did not come", scriptText());
  const shells = await byShell(signal, code);
  if (shells) return (frame = shells);
  // Put away, the app is given time as the browser sees fit: that it stood still says nothing.
  let away = document.hidden;
  const { made, up } = raise(code);
  try {
    await bounded(signal, START_MOST_MS, "The drawing frame did not start", up, made.close);
    const is = await bounded(signal, SHOWN_MOST_MS, "The drawing frame did not answer", runsApart(made), made.close);
    if (is) return (proven = true), (frame = made);
    away ||= document.hidden;
    if (is === null || away || proven) throw new Unread("Where the drawing frame runs can't be told");
  } catch (e) {
    made.close(e as Error);
    // Asked for again at once: what was only the moment's is over, and the file never waited for more than that.
    if (e instanceof Silent && !proven && tried + 1 < SILENT_MOST) return apart(signal, tried + 1);
    if (!(e instanceof Missing || e instanceof Silent) || proven) throw e instanceof Unread || signal.aborted ? e : new Unread("The drawing frame stopped");
  }
  made.close(new Error("Not apart"));
  here = true;
  return null;
}

/**
 * Has `use` draw one file in the frame, one at a time in the order asked: null where this browser has no thread to spare
 * for it, or the shell takes no file so long, and nothing was drawn. Past its time the frame is taken down and `Slow`
 * thrown; as `signal` is aborted it is taken down too, and the next has a new one.
 */
export function offstage<T>(signal: AbortSignal, use: (stage: Stage) => Promise<T>): Promise<T | null> {
  const run = line.then(async (): Promise<T | null> => {
    if (signal.aborted) throw gone();
    clearTimeout(idle);
    const f = await apart(signal);
    if (!f) return null;
    if (signal.aborted) {
      letGo(gone());
      throw gone();
    }
    const stop = () => letGo(gone());
    const from = Date.now();
    // Asleep, or put away, the app was not timing it: nothing is known of the file.
    const late = () => (document.hidden || Date.now() - from > FILE_MOST_MS * 2 ? new Unread("Not drawn in time") : new Slow("Too slow to be drawn"));
    const timer = setTimeout(() => letGo(late()), FILE_MOST_MS);
    // The shell stops a file too, and its view may have gone: either way there is another for the next.
    const ask: Frame["ask"] = (q, want) =>
      f.ask(q, want).catch((e: unknown) => {
        const why = e instanceof OverTime ? late() : e;
        if (frame === f && (why instanceof Slow || why instanceof Unread)) letGo(why);
        throw why;
      });
    signal.addEventListener("abort", stop, { once: true });
    try {
      return await use({
        async open(as, text, side = 0) {
          const { drawn, title, blurb } = await ask({ t: "open", as, text, side }, "opened");
          return { drawn: drawn === true, title: clip(String(title), 220), blurb: clip(String(blurb), 220) };
        },
        async paint(across, down, x, y, w, h) {
          const { points } = await ask({ t: "paint", across, down, x, y, w, h }, "painted");
          if (!(points instanceof ImageBitmap)) throw new TooLarge();
          if (points.width !== across || points.height !== down) {
            points.close();
            throw new TooLarge();
          }
          return points;
        },
      });
    } catch (e) {
      // It says nothing of the file, nor of the view, which was not asked.
      if (e instanceof TooLong) return null;
      throw e;
    } finally {
      clearTimeout(timer);
      signal.removeEventListener("abort", stop);
      idle = setTimeout(() => letGo(new Idle("Idle")), IDLE_MS);
    }
  });
  line = run.catch(() => undefined);
  return run;
}
