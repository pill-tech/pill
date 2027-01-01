// An interactive view an agent put in a reply (`html-view`), as the page the
// sandbox is given: a policy that lets nothing in or out but its own inline
// script and style, the `pill` bridge, then the agent's body. The frame is
// `sandbox="allow-scripts"` with no same-origin, so it has no cookies, no
// storage of its own and no reach into the app. The bridge runs before any of
// the agent's script: it takes its own script out, opens a `MessageChannel`
// and hands the app one end in a single `{ pill: token, t: "hello" }` on the
// app's window. The token is no secret from the page (it is the frame's
// channel, in its own `location.hash`, which `document.open()` keeps): it only
// binds that one `hello`, the first the app hears from the frame, after which
// the app hears nothing more on its window. Everything after it, both ways,
// goes over the channel, which no other document (one the page navigated to
// included) can reach, and whose end the bridge never hands the page. Its guard (`shell/frameGuard.ts`) vouches for the frame's second load
// over the channel, and says `reset` as it sees its document wiped
// (`document.open()`). Pick is the app's: asked for, the page lets the person
// click one element and says what it is.

import { HTML_MOST, STYLE_EMPTY as PICK_EMPTY, STYLE_KEYS as PICK_STYLES } from "../review/marks";
import { LEFT, guardSource, watchLoads, watchUnload } from "../shell/frameGuard";
import type { GuardClock } from "../shell/frameGuard";
import { activePalette } from "../appearance/active";
import { withAlpha } from "../appearance/color";
import { tailOfLang } from "./cjkFonts";

export interface ViewSpec {
  id: string;
  title?: string;
  html: string;
  height: number;
}

/** The most bytes of state a view keeps. */
export const STATE_MOST = 64 * 1024;

export const POLICY = [
  "default-src 'none'",
  "script-src 'unsafe-inline'",
  "style-src 'unsafe-inline'",
  "img-src data: blob:",
  "font-src data:",
  "media-src data: blob:",
  "connect-src 'none'",
  "form-action 'none'",
  "frame-src 'none'",
  "worker-src 'none'",
  "base-uri 'none'",
].join("; ");

export function readView(raw: unknown): ViewSpec | string {
  if (!raw || typeof raw !== "object") return "not a view";
  const r = raw as Record<string, unknown>;
  if (typeof r.id !== "string" || !/^[A-Za-z0-9_.-]{1,80}$/.test(r.id)) return "a view's id is letters, digits, `_`, `-` and `.`";
  if (typeof r.html !== "string" || !r.html.trim()) return "a view needs its html";
  const h = typeof r.height === "number" ? r.height : 320;
  return { id: r.id, ...(typeof r.title === "string" && r.title ? { title: r.title } : {}), html: r.html, height: Math.round(Math.min(900, Math.max(80, h))) };
}

/** JSON that cannot end the script it sits in. */
export function inScript(value: unknown): string {
  return JSON.stringify(value ?? null)
    .replace(/</g, "\\u003c")
    .replace(/>/g, "\\u003e")
    .replace(/\u2028/g, "\\u2028")
    .replace(/\u2029/g, "\\u2029");
}

/** What every view's page starts with so it draws no focus ring and no tap flash (design/no-focus-outline.css's own). */
export const NO_RING = "html{-webkit-tap-highlight-color:transparent}:focus,:focus-visible,:focus::before,:focus::after,:focus-visible::before,:focus-visible::after{outline:none!important}";

/**
 * The page the frame is given. `token` binds its bridge's one `hello` (the app's `linkView`), never anything after it.
 * `fit`: the page says its own height as it
 * changes (a page an agent wrote as a file, which knows nothing of the bridge's `resize`). `inline`: the view is read in
 * place in a thread or an ask, not full screen: a wheel of the reader's the page cannot use (nothing in it left to scroll
 * that way) is handed to the app over the port, which scrolls the pane around the view by it
 * (shell/scrollPassThrough.ts `forwardWheel`), so a reader scrolling past it is never held at it. `lang`: the Chinese
 * its words are in (`bodyLang.ts`), for the faces they are drawn in; none leaves the page as it always was.
 */
export function viewPage(spec: ViewSpec, state: unknown, token: string, dark: boolean, fit = false, inline = false, lang?: string): string {
  // The Pick ring, in the app's words colour (the toggle's, canvas.css `.vhv .vpk .lk.on`), with a thin ground-coloured
  // halo so it still shows on a page whose own colours match it.
  const tones = activePalette()[dark ? "dark" : "light"];
  const ink = tones.text;
  const wash = withAlpha(tones.text, 0.08);
  const halo = tones.ground;
  const bridge = `(() => {
  const me = document.currentScript;
  if (me) me.remove();
  const token = ${inScript(token)};
  // Taken before the agent's script runs: what it later puts in place of
  // parent, MessageChannel, postMessage or MessageEvent's \`data\` is never what
  // the bridge speaks or hears through (a \`data\` getter of the page's own,
  // called with the app's message, would be handed that event and so the port
  // as its \`target\`). The token only binds the one hello; then only the port.
  const rapply = Reflect.apply;
  const dataSaid = typeof MessageEvent === "function" ? Reflect.getOwnPropertyDescriptor(MessageEvent.prototype, "data") : undefined;
  const dataOf = dataSaid && typeof dataSaid.get === "function" ? dataSaid.get : null;
  const later = setTimeout.bind(window);
  const line = new MessageChannel();
  const port = line.port1;
  const post = MessagePort.prototype.postMessage.bind(port);
  window.parent.postMessage({ pill: token, t: "hello" }, "*", [line.port2]);
  // Leaving for another page, by any way: the app is told as this page
  // goes, whether or not the next one ever finishes loading. Capture
  // listeners on the window, added before any of the page's, run first.
  const leave = () => { try { post({ t: "leave" }); } catch {} };
  addEventListener("pagehide", leave, true);
  addEventListener("beforeunload", leave, true);
  // Its own document, vouched for when the app asks; a wipe told at once.
  const vouch = (${guardSource()})((t) => post({ t }));
  const api = {
    state: ${inScript(state)},
    save(state) { api.state = state; post({ t: "save", state }); },
    send(event, data) { post({ t: "send", event: String(event), data: data === undefined ? null : data }); },
    resize(height) { post({ t: "resize", height: Number(height) || 0 }); },
  };
  Object.defineProperty(window, "pill", { value: Object.freeze(api), writable: false, configurable: false });
  // Whether the page runs past the frame's width (a fixed-width layout), said each time either changes: the app draws a
  // desktop's width smaller only for a page that needs it, so one that flows to its room stays sharp.
  addEventListener("DOMContentLoaded", () => {
    const root = document.documentElement;
    let had = "";
    const spill = () => {
      // The root's client width, not the window's: a vertical scrollbar takes its width from the room the page has.
      const now = root.scrollWidth + ":" + root.clientWidth;
      if (now !== had) (had = now), post({ t: "width", spills: root.scrollWidth > root.clientWidth + 1 });
    };
    const watch = new ResizeObserver(spill);
    watch.observe(root);
    if (document.body) watch.observe(document.body);
    addEventListener("load", spill);
    spill();
  });${
    inline
      ? `
  // A wheel going down (or up) that nothing in the page can scroll that way: taken from the frame and handed to the app,
  // over the port. Heard last (on the window, as it bubbles): a page's own wheel handling (a chart's zoom) takes it
  // first. Only the reader's own wheel (isTrusted): one the page makes up itself never scrolls the thread.
  const SCROLLS = /^(auto|scroll|overlay)$/;
  const room = (n, dy) => (dy < 0 ? n.scrollTop > 0 : n.scrollTop + n.clientHeight < n.scrollHeight - 1);
  addEventListener("wheel", (e) => {
    if (!e.isTrusted || e.defaultPrevented || e.ctrlKey || e.metaKey || e.shiftKey || !e.cancelable || !e.deltaY || Math.abs(e.deltaX) >= Math.abs(e.deltaY)) return;
    const dy = e.deltaY;
    const root = document.scrollingElement || document.documentElement;
    for (let n = e.target instanceof Element ? e.target : null; n && n !== root; n = n.parentElement) {
      if (n.scrollHeight > n.clientHeight + 1 && SCROLLS.test(getComputedStyle(n).overflowY) && room(n, dy)) return;
    }
    if (root && root.scrollHeight > root.clientHeight + 1 && !/^(hidden|clip)$/.test(getComputedStyle(root).overflowY) && room(root, dy)) return;
    e.preventDefault();
    post({ t: "wheel", dx: e.deltaX, dy, mode: e.deltaMode });
  }, { passive: false });`
      : ""
  }${
    fit
      ? `
  addEventListener("DOMContentLoaded", () => {
    const b = document.body;
    if (!b) return;
    let had = 0;
    const fit = () => {
      const h = Math.ceil(b.getBoundingClientRect().bottom + (parseFloat(getComputedStyle(b).marginBottom) || 0));
      if (h !== had) (had = h), post({ t: "resize", height: h });
    };
    new ResizeObserver(fit).observe(b);
    addEventListener("load", fit);
    fit();
  });`
      : ""
  }
  // Pick: asked for by the app, one element at a time, never by the page.
  const KEYS = ${inScript(PICK_STYLES)};
  const EMPTY = new Set(${inScript(PICK_EMPTY)});
  let picking = false;
  let ring = null;
  const esc = (s) => (window.CSS && CSS.escape ? CSS.escape(s) : s);
  const selector = (el) => {
    const parts = [];
    let at = el;
    while (at && at !== document.documentElement) {
      if (at.id && document.querySelectorAll("#" + esc(at.id)).length === 1) { parts.unshift("#" + esc(at.id)); break; }
      const tag = at.tagName.toLowerCase();
      const p = at.parentElement;
      const same = p ? Array.from(p.children).filter((c) => c.tagName === at.tagName) : [];
      parts.unshift(same.length > 1 ? tag + ":nth-of-type(" + (same.indexOf(at) + 1) + ")" : tag);
      at = p;
    }
    return parts.join(" > ");
  };
  const clean = (el) => {
    const c = el.cloneNode(true);
    c.querySelectorAll("script,style,iframe,object,embed,noscript,template").forEach((n) => n.remove());
    for (const n of [c, ...c.querySelectorAll("*")]) for (const a of Array.from(n.attributes)) {
      const k = a.name.toLowerCase();
      if (k.startsWith("on") || k === "srcdoc" || k === "style" || /^\\s*(javascript|data|vbscript):/i.test(a.value)) n.removeAttribute(a.name);
      else if (a.value.length > 200) n.setAttribute(a.name, a.value.slice(0, 200) + "…");
    }
    const h = c.outerHTML.replace(/\\s+/g, " ").trim();
    return h.length > ${HTML_MOST} ? h.slice(0, ${HTML_MOST}) + "…" : h;
  };
  const styles = (el) => {
    const cs = getComputedStyle(el); const out = {};
    for (const k of KEYS) { const v = cs.getPropertyValue(k).trim(); if (v && !EMPTY.has(v)) out[k] = v.slice(0, 200); }
    return out;
  };
  const show = (el) => {
    if (!ring) { ring = document.createElement("div"); ring.setAttribute("style", "position:fixed;box-sizing:border-box;pointer-events:none;z-index:2147483647;border:2px solid ${ink};border-radius:3px;background:${wash};box-shadow:0 0 0 1px ${halo}"); }
    if (!ring.isConnected) document.documentElement.append(ring);
    const r = el.getBoundingClientRect();
    ring.style.left = r.left - 2 + "px"; ring.style.top = r.top - 2 + "px"; ring.style.width = r.width + 4 + "px"; ring.style.height = r.height + 4 + "px";
  };
  const stop = () => { picking = false; ring && ring.remove(); document.documentElement.style.cursor = ""; };
  addEventListener("mouseover", (e) => { if (picking && e.target instanceof Element) show(e.target); }, true);
  addEventListener("click", (e) => {
    if (!picking || !(e.target instanceof Element)) return;
    e.preventDefault(); e.stopPropagation();
    const el = e.target; stop();
    const words = (el.textContent || "").replace(/\\s+/g, " ").trim();
    post({ t: "picked", selector: selector(el) || el.tagName.toLowerCase(), html: clean(el), styles: styles(el), quote: words.slice(0, 200) });
  }, true);
  addEventListener("keydown", (e) => { if (picking && e.key === "Escape") { stop(); post({ t: "picked", selector: "" }); } }, true);
  // What the app says, over the port only. While this handler runs, and through the microtask checkpoint after it,
  // the browser's \`window.event\` is the app's message, its \`target\` the port: nothing here may run the page's code
  // (no DOM getter, setter or method it could have replaced, nothing its MutationObserver would see). Only the
  // boot-taken \`data\` getter, own properties of the clone and the guard's vouch run here; Pick's DOM work goes to a
  // later task (\`later\`, setTimeout taken at boot), never a microtask or a promise, which still run inside the event.
  port.onmessage = (e) => {
    const d = dataOf ? rapply(dataOf, e, []) : e.data;
    if (!d || typeof d !== "object") return;
    const t = d.t;
    if (t === "vouch") return vouch();
    if (t !== "pick") return;
    const on = d.on === true;
    later(() => { if (on) { picking = true; document.documentElement.style.cursor = "crosshair"; } else stop(); }, 0);
  };
})();`;
  // No focus ring and no tap flash in a view, as in the app around it (design/no-focus-outline.css): `!important`, so a
  // view's own styles, read after these, do not bring the browser's ring back. A whole document keeps its own room:
  // only a fragment is given the 12px around it.
  const whole = isWholeDoc(spec.html);
  // Its scroll, at either end, goes on to the pane around it (never held in the frame): `overscroll-behavior-y: auto`.
  // Its scrollbar is the app's own (design/unified.css): thin, the mode's ink on a clear track, never a native grey bar
  // with arrows beside the page where bars take room (Windows, Linux). A view's own styles, read after these, may say
  // otherwise.
  const bar = `html{scrollbar-width:thin;scrollbar-color:${withAlpha(activePalette()[dark ? "dark" : "light"].text, 0.22)} transparent}`;
  const base = `:root{color-scheme:${dark ? "dark" : "light"};font:14px/1.5 ${tailOfLang(lang)?.sans ?? "system-ui,sans-serif"};color:${ink};background:transparent}html,body{overscroll-behavior-y:auto}${bar}body{margin:0${whole ? "" : ";padding:12px"}}${NO_RING}`;
  // `data-mode` on the root, as the app's own: a page that styles `html[data-mode=light]` follows Light and Dark.
  const head = `<!doctype html><html${lang ? ` lang="${lang}"` : ""} data-mode="${dark ? "dark" : "light"}"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${POLICY}"><meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1"><style>${base}</style><script>${bridge}</script>`;
  // A whole document goes on after the open head, its own doctype taken off: the parser folds its `<html>` and `<head>`
  // into these (the attributes already here kept), so the policy and the bridge are always first and nothing is
  // nested in a body.
  if (whole) return `${head}${spec.html.replace(LEAD_DOCTYPE, "")}`;
  return `${head}</head><body>${spec.html}</body></html>`;
}

// What may come before a whole document's first tag: blanks and comments. Linear: a comment's body is read one way only
// (anything but a `-`, or a `-` that does not end it), so a page of many comments, or one never closed, cannot make the
// match try every way of splitting them (a lazy `[\s\S]*?` inside a repeated group did).
const LEAD = String.raw`^(?:\s|<!--(?:[^-]|-(?!->))*-->)*`;
// The tag's name ends there: `<html-card>` or `<body-row>` (a custom element) starts a fragment, not a document.
const WHOLE = new RegExp(LEAD + String.raw`<(?:!doctype|html|head|body)(?=[\s/>])`, "i");
const LEAD_DOCTYPE = new RegExp(LEAD + String.raw`<!doctype\b[^>]*>`, "i");

/** A whole HTML document rather than a fragment: it starts (after any comments) with a doctype, `<html>`, `<head>` or `<body>`. */
export function isWholeDoc(html: string): boolean {
  return WHOLE.test(html);
}

/** Where a thread's view keeps its state on this device. */
export const stateKey = (thread: string, view: string) => `pill:view:${thread}:${view}`;

export function loadState(thread: string, view: string): unknown {
  try {
    const raw = localStorage.getItem(stateKey(thread, view));
    return raw ? JSON.parse(raw) : null;
  } catch {
    return null;
  }
}

/** Keeps a view's state; too big, or not JSON, is not kept. */
export function saveState(thread: string, view: string, state: unknown): boolean {
  try {
    const raw = JSON.stringify(state ?? null);
    if (raw.length > STATE_MOST) return false;
    localStorage.setItem(stateKey(thread, view), raw);
    return true;
  } catch {
    return false;
  }
}

/** An element the person picked in a view. */
export interface Picked {
  t: "picked";
  selector: string;
  html: string;
  styles: Record<string, string>;
  quote: string;
}

/** A view's message, once read: what the app does with each. */
export type ViewMessage = { t: "save"; state: unknown } | { t: "send"; event: string; data: unknown } | { t: "resize"; height: number } | { t: "width"; spills: boolean } | { t: "leave" } | { t: "wheel"; dy: number; mode: 0 | 1 | 2 } | Picked;

/** The most a frame's wheel is taken to say, either way, in its own unit: anything past it is the most. */
export const WHEEL_MOST = 4000;

/** What a view's guard says over its port (`shell/frameGuard.ts`). */
export type GuardMessage = { t: "loaded" } | { t: "reset" };

/** Whether `data` is a view's one `hello`, with its token (on the app's window, its port with it). */
export function readHello(data: unknown, token: string): boolean {
  return !!data && typeof data === "object" && (data as Record<string, unknown>).t === "hello" && (data as Record<string, unknown>).pill === token;
}

/** A message over a view's port, if it is one: of a known kind, in shape. Only its own page holds the port. */
export function readMessage(data: unknown): ViewMessage | GuardMessage | null {
  if (!data || typeof data !== "object") return null;
  const m = data as Record<string, unknown>;
  if (m.t === "leave") return { t: "leave" };
  if (m.t === "loaded" || m.t === "reset") return { t: m.t };
  if (m.t === "save") return { t: "save", state: m.state };
  if (m.t === "send" && typeof m.event === "string" && /^[A-Za-z0-9_.-]{1,60}$/.test(m.event)) return { t: "send", event: m.event, data: m.data ?? null };
  if (m.t === "width" && typeof m.spills === "boolean") return { t: "width", spills: m.spills };
  // A wheel the page could not use: a finite, non-zero step down or up, in pixels, lines or pages.
  if (m.t === "wheel" && typeof m.dy === "number" && Number.isFinite(m.dy) && m.dy !== 0 && (m.mode === 0 || m.mode === 1 || m.mode === 2))
    return { t: "wheel", dy: Math.max(-WHEEL_MOST, Math.min(WHEEL_MOST, m.dy)), mode: m.mode };
  if (m.t === "resize" && typeof m.height === "number" && Number.isFinite(m.height)) return { t: "resize", height: Math.round(Math.min(900, Math.max(80, m.height))) };
  if (m.t === "picked" && typeof m.selector === "string") {
    const cut = (v: unknown, most: number) => (typeof v === "string" ? v.slice(0, most) : "");
    const styles: Record<string, string> = {};
    if (m.styles && typeof m.styles === "object")
      for (const [k, v] of Object.entries(m.styles as Record<string, unknown>).slice(0, 40)) if (typeof v === "string" && /^[a-z-]{1,40}$/.test(k)) styles[k] = v.slice(0, 200);
    return { t: "picked", selector: cut(m.selector, 1000), html: cut(m.html, HTML_MOST + 1), styles, quote: cut(m.quote, 201) };
  }
  return null;
}

/**
 * Under a test harness only: what a view's frame says over its port, as the app hears it (`__pillViewHeard(frame,
 * message)`, set by the test). Nothing a view says is on the app's window any more, so a test cannot listen there.
 */
const heardByTest = (): ((frame: HTMLIFrameElement, m: unknown) => void) | undefined => {
  const g = globalThis as { __PILL_TEST__?: boolean; __pillViewHeard?: (frame: HTMLIFrameElement, m: unknown) => void };
  return g.__PILL_TEST__ && typeof g.__pillViewHeard === "function" ? g.__pillViewHeard : undefined;
};

// `onEnd`'s reason when a view leaves, for those who read it here; the others are `LOAD_ENDS`.
export { LEFT };

export interface ViewLink {
  /** Pick: on or off, over the port (asked before it opens, as it opens). */
  pick(on: boolean): void;
  /** Hears no more and closes the port. */
  stop(): void;
}

/**
 * The app's side of one view's frame, from before it loads. On `ear` (the app's window) it hears one thing only: the
 * frame's `hello`, from that frame's window, with `token` and a port; everything after goes over that port, which no
 * other document holds. Its loads are watched (`watchLoads`): the second counts only once the bridge's guard vouches for
 * it, and a third, a `reset`, an unvouched second or the page saying it leaves ends the frame (`onEnd`, once), but not a
 * `leave` of the app's own going (`watchUnload`, on `ear` too). From its first load on the guard is asked to vouch again
 * and again, and a page that says nothing, its hello included, ends the frame too. `onMessage` hears the rest. A frame that never loads is the caller's to time out (its host page never started).
 */
export function linkView(o: {
  frame: HTMLIFrameElement;
  token: string;
  ear: Pick<Window, "addEventListener" | "removeEventListener">;
  onMessage: (m: Exclude<ViewMessage, { t: "leave" }>) => void;
  onEnd: (detail: string) => void;
  loadedMs?: number;
  clock?: GuardClock;
}): ViewLink {
  let port: MessagePort | null = null;
  let done = false;
  let early: boolean | null = null;
  const loads = watchLoads({
    ask: () => (port ? (port.postMessage({ t: "vouch" }), true) : false),
    end: (detail) => end(detail),
    ms: o.loadedMs,
    clock: o.clock,
  });
  const unload = watchUnload({
    ear: o.ear,
    ask: () => (port && loads.vouched ? (port.postMessage({ t: "vouch" }), true) : false),
    end: (detail) => end(detail),
    clock: o.clock,
  });
  const stop = () => {
    if (done) return;
    done = true;
    loads.stop();
    unload.stop();
    o.ear.removeEventListener("message", onHello as EventListener);
    o.frame.removeEventListener("load", onLoad);
    if (port) {
      port.onmessage = null;
      port.close();
    }
  };
  const end = (detail: string) => {
    if (done) return;
    stop();
    o.onEnd(detail);
  };
  const onPort = (e: MessageEvent) => {
    if (done) return;
    const m = readMessage(e.data);
    if (!m) return;
    heardByTest()?.(o.frame, m);
    if (m.t === "leave") return unload.excuses() ? undefined : end(LEFT);
    if (m.t === "loaded") unload.heard();
    if (m.t === "loaded" || m.t === "reset") return loads.heard(m.t);
    o.onMessage(m);
  };
  function onHello(e: MessageEvent) {
    const win = o.frame.contentWindow;
    if (done || port || !win || e.source !== win || !readHello(e.data, o.token)) return;
    const p = e.ports && e.ports.length === 1 ? e.ports[0] : undefined;
    if (!p) return;
    port = p;
    o.ear.removeEventListener("message", onHello as EventListener);
    p.onmessage = onPort;
    if (early !== null) p.postMessage({ t: "pick", on: early });
    early = null;
    loads.opened();
  }
  function onLoad() {
    if (done) return;
    loads.load();
    // From the first, whatever was heard: a page that hangs in its first task is never heard to say hello.
    unload.watch();
  }
  o.ear.addEventListener("message", onHello as EventListener);
  o.frame.addEventListener("load", onLoad);
  return {
    pick(on) {
      if (done) return;
      if (port) port.postMessage({ t: "pick", on });
      else early = on;
    },
    stop,
  };
}


/**
 * What a picked element's HTML may hold once it leaves its frame, cleaned
 * here as well as in the frame: the frame's own cleaning is the page's to
 * undo. No script, style, frame or object; no handler, inline style,
 * `srcdoc`, or `javascript:`/`data:`/`vbscript:` address; at most
 * `HTML_MOST` characters. It is words for an agent, never drawn.
 */
export function cleanPicked(html: string): string {
  let h = String(html ?? "");
  for (let i = 0; i < 3; i++) {
    h = h
      .replace(/<(script|style|iframe|object|embed|noscript|template)\b[^>]*>[\s\S]*?<\/\1\s*>/gi, "")
      .replace(/<\/?(script|style|iframe|object|embed|noscript|template)\b[^>]*>/gi, "");
  }
  h = h
    .replace(/\s(on[a-z]+|style|srcdoc)\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, "")
    .replace(/\s([a-z-:]+)\s*=\s*("\s*(?:javascript|data|vbscript):[^"]*"|'\s*(?:javascript|data|vbscript):[^']*'|(?:javascript|data|vbscript):[^\s>]*)/gi, "")
    .replace(/\s+/g, " ")
    .trim();
  return h.length > HTML_MOST ? `${h.slice(0, HTML_MOST)}…` : h;
}
