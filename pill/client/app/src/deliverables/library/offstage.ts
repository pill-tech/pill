// Where an SVG file or a web page is drawn so that nothing in it can hold up the app: a hidden frame of its own, on a
// thread of its own, taken down with whatever it is doing once a file's time is up or its tile has gone. What is made to
// take for ever takes a few seconds of a thread nobody waits on, and is not drawn again.
//
// The frame is the app's sandbox host page once more (`shell/sandboxFrame.ts`), `sandbox="allow-scripts"`, an opaque origin
// that loads nothing, at an address of its own (`sandbox/draw.html`) that has a process to itself (front.rs,
// `SANDBOX_DRAW_ISOLATION`): the app's Views and cards share one, and would be held up with it.
//
// Not every browser gives a frame a thread. Chrome and Edge on a computer do (and so the app for Windows); Safari and every
// WebKit view (the app for the Mac, for Linux, for iPhone and iPad), Firefox, and Chrome on Android run a frame of the
// app's own site on the app's thread. Which this is is never guessed from its name: each frame is made to keep its thread
// busy for a moment (`apartFrom`), and is given a file only if the app went on meanwhile. Where it did not, no file is ever
// drawn in one, and `offstage` says so: the file is drawn here, by the rules for that (`still.ts`, `Where`).

import { FRAME_PATH, docMessage, readyOn } from "../../shell/sandboxFrame";
import { frameToken, inlineScript, FRAME_STYLE } from "../../wiki/diagramFrame";
import { clip, TooLarge } from "./bounds";
import { Slow, Unread } from "./keep";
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
/** How long after its address has loaded the host page may take to say it is there: one that does not is another page. */
const READY_MOST_MS = 1_500;
/** How long a frame is kept past its last file. */
const IDLE_MS = 8_000;
/** How long a frame keeps its thread busy to show whose it is, and how often it is asked before it is taken for the app's. */
const [SPIN_MS, SPINS] = [30, 3];

/** A file open in the frame. */
export interface Stage {
  /** Opens it, in place of the last. `drawn`: there is something to paint; with a page, what it calls itself either way. */
  open(as: "drawing" | "slide" | "site", text: string, side?: number): Promise<{ drawn: boolean; title: string; blurb: string }>;
  /** Paints all of it `w` by `h` from `x`, `y`, on points of its own as large as the canvas they are for. */
  paint(across: number, down: number, x: number, y: number, w: number, h: number): Promise<ImageBitmap>;
}

type Question<A = Asked> = A extends unknown ? Omit<A, "n"> : never;
interface Frame {
  ask<K extends Told["t"]>(q: Question, want: K): Promise<Extract<Told, { t: K }>>;
  /** Taken down, whatever it is doing: what waits on it fails with `why`. */
  close(why: Error): void;
}

/** Whether a frame that was busy `from` one moment `to` another left the app free: something of the app's ran in between, clear of both ends. */
export const apartFrom = (ran: readonly number[], from: number, to: number): boolean => ran.filter((at) => at > from + 3 && at < to - 3).length >= 2;

let script: Promise<string> | undefined;
/** The frame's script as text: its page may load nothing. A module that imports and exports nothing, so it runs as any script does. */
const scriptText = (): Promise<string> =>
  (script ??= fetch(scriptUrl)
    .then((r) => (r.ok ? r.text() : Promise.reject(new Error("The drawing frame's script did not come"))))
    .then(inlineScript)
    .catch((e: unknown) => ((script = undefined), Promise.reject(e))));

async function start(): Promise<Frame> {
  const code = await scriptText().catch(() => Promise.reject(new Unread("The drawing frame's script did not come")));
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
  let failed: (e: Error) => void = () => undefined;
  const frame: Frame = {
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
    if (readyOn(e.data, channel)) {
      there = true;
      const page = `<!doctype html><html data-token="${token}"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:"></head><body><script>(() => {${code}
})();</script></body></html>`;
      el.contentWindow!.postMessage(docMessage(channel, page), "*");
    } else if ((e.data as { type?: unknown } | null)?.type === "pill-offstage" && (e.data as { token?: unknown }).token === token && !port && e.ports[0]) {
      port = e.ports[0];
      port.onmessage = ({ data }: MessageEvent<Told>) => {
        const w = waiting.get(data?.n);
        waiting.delete(data?.n);
        w?.ok(data);
      };
      started();
    }
  };
  let started: () => void = () => undefined;
  const up = new Promise<void>((ok, no) => ((started = ok), (failed = no)));
  const late = () => frame.close(new Unread("The drawing frame did not start"));
  const timer = setTimeout(late, START_MOST_MS);
  el.addEventListener("load", () => setTimeout(() => there || late(), READY_MOST_MS), { once: true });
  // Asked for by itself too: Firefox says nothing of a frame whose page is not there.
  if (!proven) void fetch(DRAW_PATH, { method: "HEAD" }).then((r) => r.ok || late(), () => undefined);
  addEventListener("message", hear);
  el.src = `${DRAW_PATH}#${channel}`;
  document.body.append(el);
  try {
    await up;
    return frame;
  } finally {
    clearTimeout(timer);
  }
}

/** Whether `frame` runs apart from the app: asked of the frame itself, as it is the one that will be given the file. */
async function runsApart(frame: Frame): Promise<boolean> {
  for (let i = 0; i < SPINS; i++) {
    const ran: number[] = [];
    let on = true;
    // Messages, not timers: a page put away has its timers held back, never these.
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = () => {
      ran.push(Date.now());
      if (on) port2.postMessage(0);
    };
    port2.postMessage(0);
    try {
      const { from, to } = await frame.ask({ t: "spin", ms: SPIN_MS * (i + 1) }, "spun");
      if (apartFrom(ran, from, to)) return true;
    } finally {
      on = false;
      port1.close();
    }
  }
  return false;
}

let frame: Frame | null = null;
/** What this browser is known to be, for as long as the page is open: one whose frames run apart, or one that draws files here. */
let proven = false;
let here = false;
let line: Promise<unknown> = Promise.resolve();
let idle: ReturnType<typeof setTimeout> | undefined;

const letGo = (why: Error): void => {
  frame?.close(why);
  frame = null;
};

/** A frame that runs apart; null where this browser has none. */
async function apart(): Promise<Frame | null> {
  if (here) return null;
  if (frame) return frame;
  let made: Frame;
  let once = false;
  try {
    made = await start();
    once = true;
    if (await runsApart(made)) return (proven = true), (frame = made);
    made.close(new Error("Not apart"));
  } catch (e) {
    // One has run here before, or this one had begun to: it is the moment's (the line down, a process still ending), and
    // the file waits. Else the page is not there to be had (a host from before it): files are drawn here.
    if (proven || once || (e instanceof Unread && /script/.test(e.message))) throw e instanceof Unread ? e : new Unread("The drawing frame stopped");
  }
  here = true;
  return null;
}

/**
 * Has `use` draw one file in the frame, one at a time in the order asked: null where this browser has no thread to spare
 * for it, and nothing was drawn. Past its time the frame is taken down and `Slow` thrown; as `signal` is aborted it is
 * taken down too, and the next has a new one.
 */
export function offstage<T>(signal: AbortSignal, use: (stage: Stage) => Promise<T>): Promise<T | null> {
  const run = line.then(async (): Promise<T | null> => {
    const gone = () => new DOMException("Aborted", "AbortError");
    if (signal.aborted) throw gone();
    clearTimeout(idle);
    const f = await apart();
    if (!f) return null;
    const stop = () => letGo(gone());
    const from = Date.now();
    // Asleep, or put away, the app was not timing it: nothing is known of the file.
    const timer = setTimeout(() => letGo(document.hidden || Date.now() - from > FILE_MOST_MS * 2 ? new Unread("Not drawn in time") : new Slow("Too slow to be drawn")), FILE_MOST_MS);
    signal.addEventListener("abort", stop, { once: true });
    if (signal.aborted) stop();
    try {
      return await use({
        async open(as, text, side = 0) {
          const { drawn, title, blurb } = await f.ask({ t: "open", as, text, side }, "opened");
          return { drawn: drawn === true, title: clip(String(title), 220), blurb: clip(String(blurb), 220) };
        },
        async paint(across, down, x, y, w, h) {
          const { points } = await f.ask({ t: "paint", across, down, x, y, w, h }, "painted");
          if (!(points instanceof ImageBitmap) || points.width !== across || points.height !== down) throw new TooLarge();
          return points;
        },
      });
    } finally {
      clearTimeout(timer);
      signal.removeEventListener("abort", stop);
      idle = setTimeout(() => letGo(new Error("Idle")), IDLE_MS);
    }
  });
  line = run.catch(() => undefined);
  return run;
}
