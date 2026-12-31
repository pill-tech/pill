// A sandboxed frame's page, handed to it by message rather than put in `srcdoc`. A `srcdoc` document inherits the
// app's own Content-Security-Policy on top of its own, and the app's runs no inline script, so the frame instead loads
// the app's static host page (`public/sandbox/frame.html`), served with a policy of its own (`sandbox allow-scripts
// allow-forms`, inline script and style only, nothing loaded from anywhere: `_headers`, front.rs's `SANDBOX_FRAME_CSP`).
// A frame's flags are the ones both its own `sandbox` attribute and that policy say: an html-view and the diagram frame
// (`sandbox="allow-scripts"`) never gain forms; a Sidebar View (`allow-scripts allow-forms`) hears its forms' `submit`
// and `reset`, and `form-action 'none'` still sends none anywhere. Once loaded
// it says it is ready on the channel its address names after `#`; the app sends it the page once, over that channel,
// and the host writes it in place of itself. The written page keeps its own `<meta>` policy too: both hold.
//
// A channel is random and the frame's own: a page in another frame, or one this frame's page was replaced by, never
// receives what was meant for it. Handed once: after that nothing on the channel is answered.

/** The host page every sandboxed frame loads (copied by Vite into `dist/sandbox/frame.html`). */
export const FRAME_PATH = "/sandbox/frame.html";

/** A channel: 96 to 256 random bits, as hex (the host page refuses any other). */
const CHANNEL = /^[0-9a-f]{24,64}$/;

/** The address a frame on `channel` loads. */
export function frameSrc(channel: string): string {
  if (!CHANNEL.test(channel)) throw new Error("A frame's channel is 96 to 256 random bits, as hex");
  return `${FRAME_PATH}#${channel}`;
}

/** Whether `data` is the host page saying it is ready on `channel`. */
export function readyOn(data: unknown, channel: string): boolean {
  return !!data && typeof data === "object" && (data as { type?: unknown }).type === "pill-frame-ready" && (data as { channel?: unknown }).channel === channel;
}

/** The message that hands the host page its document. */
export function docMessage(channel: string, html: string): { type: "pill-frame-doc"; channel: string; html: string } {
  return { type: "pill-frame-doc", channel, html };
}

/** Where a frame's ready is heard: the page's window, or a stand-in for one. */
interface Ear {
  addEventListener(type: "message", fn: (e: MessageEvent) => void): void;
  removeEventListener(type: "message", fn: (e: MessageEvent) => void): void;
}

/** Under a test harness only: the pages handed to frames (`__pillFrameDoc(el)`), what was a frame's `srcdoc`. */
const TESTING = !!(globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__;
const docs = new WeakMap<object, string>();

/**
 * Sends `html` to the frame `el` once its host page, loaded on `channel` (`frameSrc`), says it is ready from that
 * frame's own window; only once, whatever else is said, then calls `onHanded`. Returns a stop that hears no more (for a
 * frame taken down before it was ready). Set this up before the frame loads. A page still being made ready is a promise
 * of it (one that never fails): sent once both are, unless stopped by then. A page that depends on when it is drawn (its
 * theme) is a function: asked once, as the frame says it is ready, which a `loading="lazy"` one does only near the view.
 */
export function handDoc(el: HTMLIFrameElement, channel: string, html: string | Promise<string> | (() => string | Promise<string>), ear: Ear = window, onHanded?: () => void): () => void {
  let heard = false;
  let off = false;
  const stop = () => {
    off = true;
    ear.removeEventListener("message", on);
  };
  const on = (e: MessageEvent) => {
    const win = el.contentWindow;
    if (heard || off || !win || e.source !== win || !readyOn(e.data, channel)) return;
    heard = true;
    ear.removeEventListener("message", on);
    const give = (page: string) => {
      if (off || el.contentWindow !== win) return;
      if (TESTING) docs.set(el, page);
      // The host page has an opaque origin: no target origin names it.
      win.postMessage(docMessage(channel, page), "*");
      onHanded?.();
    };
    const page = typeof html === "function" ? html() : html;
    if (typeof page === "string") give(page);
    else void page.then(give);
  };
  ear.addEventListener("message", on);
  if (TESTING) {
    if (typeof html === "string") docs.set(el, html);
    else if (typeof html !== "function") void html.then((page) => docs.set(el, page));
  }
  return stop;
}

/**
 * Empties a frame now, before the screen catches up: whatever page it is on goes at once. It goes to `about:blank`
 * (no `srcdoc`, which would take the app's policy and a page of the app's).
 */
export function emptyFrame(el: HTMLIFrameElement): void {
  el.removeAttribute("srcdoc");
  el.src = "about:blank";
}

/** How long a page loaded again may say it is shorter than it was before that is believed (`heldHeight`). */
const SETTLE_MS = 1200;

/**
 * A frame's height over its page being let go of and loaded again (its thread kept out of sight, and come back to: the
 * frame is taken off the page then, never emptied in place, which would be a step of the browser's own history for Back
 * to go through). A page built by its own script says it is short first and grows: taken at its word, everything under it would jump up and
 * down again. From `hold` it keeps the height it had while it says it is shorter; as tall or taller is taken at once, and
 * whatever it last said is, once it has had time to be drawn.
 */
export function heldHeight(now: () => number | null, set: (h: number) => void): { hold(): void; say(h: number): void; stop(): void } {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let short: number | null = null;
  const stop = () => {
    clearTimeout(timer);
    timer = undefined;
    short = null;
  };
  return {
    hold() {
      stop();
      timer = setTimeout(() => {
        const last = short;
        stop();
        if (last !== null) set(last);
      }, SETTLE_MS);
    },
    say(h) {
      const had = now();
      if (timer !== undefined && had !== null && h < had) return void (short = h);
      short = null;
      set(h);
    },
    stop,
  };
}

if (TESTING) {
  (globalThis as { __pillFrameDoc?: unknown }).__pillFrameDoc = (el: object | null) => (el ? (docs.get(el) ?? "") : "");
}
