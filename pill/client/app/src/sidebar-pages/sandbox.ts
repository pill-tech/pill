// A Page in its frame. Each mount mints a 128-bit nonce and a 128-bit token. The nonce is the only way a script runs
// in the frame: the app's bootstrap and the Page's own inline scripts are stamped with it as the page is assembled.
// Two policies apply at once (a document obeys every policy it is given): the first runs only nonce'd scripts and
// lets nothing in or out but data: pictures and fonts; the second runs only inline scripts, so no script ever loads
// from a URL (`<script src>`, `import()`, `<svg><script href>`), with the nonce or without, and `eval` fails both.
// The token is said once, in the bootstrap's `hello`, which hands the app a `MessageChannel` port; everything after
// goes over that port. The frame is `sandbox="allow-scripts allow-forms"` with no same-origin, no top navigation and
// no popups. Its page is never its `srcdoc` (a `srcdoc` document inherits the app's own policy, which runs no inline
// script, so not even the bootstrap would run): the frame loads the app's sandbox host page (`shell/sandboxFrame.ts`,
// `/sandbox/frame.html`, under a policy of its own) on a channel of its own, a third 128-bit value said nowhere else,
// and is handed the page over it once, which the host page writes in place of itself. The wait for `pill.ready()` starts
// once the page is handed; a host page that never says it is ready (missing, refused, stalled) ends the mount with a
// `host` fault of the app's own, never a View's timeout. Those are its two loads, and the second counts only once the
// bootstrap vouches for it over the port (`LOADED_MS`): its own window's trusted `load` heard, its document never reset.
// A Page that wipes its document (`document.open()`, which also takes away the bootstrap's leave guard) and navigates
// before its own load would otherwise pass its new document off as the second load; the bootstrap says `reset` as it
// sees the wipe, and a document it does not live in cannot answer at all. If the frame ever loads a third document (a
// link, `location`, a form), its second goes unvouched, or its document is reset, the mount is ended: the frame removed,
// the port closed, a fault said; and the new document never holds the port, so it can neither hear nor speak to the
// app. The app's own going (a reload, a closed tab) also has the bootstrap say it leaves: that is no fault of the View's,
// and only the app's own window is believed about it (`watchUnload`, shell/frameGuard.ts). A Page in a process of its own
// that wipes its document, navigates and never returns (`for (;;)`) says nothing at all, and its new document may never
// finish loading: so the bootstrap is asked to vouch again and again while the app is seen, and a mount that stops
// answering is ended. What this cannot stop, being the browser's: the request that starts a navigation is sent before the
// frame can be removed (so a Page can still carry words out in the URL it navigates to), and no policy covers WebRTC
// (STUN).

import { emptyFrame, frameSrc, handDoc } from "../shell/sandboxFrame";
import { LEFT, watchUnload } from "../shell/frameGuard";
import type { UnloadWatch } from "../shell/frameGuard";
import { touchMoves } from "../shell/touchMoves";
import type { TouchMoves } from "../shell/touchMoves";
import { Bridge, mint, realClock } from "./bridge";
import type { Clock } from "./bridge";
import { frameScript, inScript } from "./frame";
import { frameWords } from "./frameWords";
import "../i18n/catalogs/en/views";
import { htmlLangFor } from "../i18n/detect";
import { activeLocale } from "../i18n/store";
import { t } from "../i18n/t";
import { blockOf, textWith } from "./customize";
import type { Block, Kept } from "./customize";
import { asciiLower, bodyEnd, commentEnd, tagEnd, tagName } from "./tags";
import { safeValue, tokensCss, tokensFor } from "./tokens";
import { KIT_LEAST, KIT_VERSION, LS_BYTES_MOST, LS_KEYS_MOST, LS_PREFIX, LS_VALUE_MOST } from "./types";
import type { Fault, HostApi, LsOp, PageError, Picked, ThemeState } from "./types";

export { inScript };

/** The first policy every Page runs under, for its mount's nonce. */
export function cspFor(nonce: string): string {
  if (!/^[0-9a-f]{32}$/.test(nonce)) throw new Error("a nonce is 128 bits as hex");
  return [
    "default-src 'none'",
    `script-src 'nonce-${nonce}'`,
    "style-src 'unsafe-inline'",
    "img-src data:",
    "font-src data:",
    "connect-src 'none'",
    "form-action 'none'",
    "base-uri 'none'",
  ].join("; ") + ";";
}

/** The second policy: scripts only inline. With the first, a script runs only if it is inline and nonce'd. */
export const CSP_INLINE_ONLY = "script-src 'unsafe-inline';";

export const SANDBOX = "allow-scripts allow-forms";

/** How long the sandbox host page has to say it is ready (as long as an html-view's start: viz/HtmlView.tsx). */
export const HOST_READY_MS = 20_000;
export const REFERRER = "no-referrer";
/**
 * How long the bootstrap has to vouch, over the port, for the frame's second load (its own document, finished and never
 * reset) before the mount is ended. As long as the host page's own start (`HOST_READY_MS`): the answer is one round trip,
 * but a busy or slow page's event loop may hold it, and a View that never vouches is ended all the same, only later.
 */
export const LOADED_MS = HOST_READY_MS;

/**
 * The Page's HTML with its inline scripts stamped with `nonce`: every `<script>` start tag without a `src` gets it
 * (any nonce it already had is dropped); one with a `src` gets none and is left to the policy to refuse. Comments,
 * script bodies and raw-text elements are passed over as the HTML parser passes over them, so text that only looks
 * like a tag inside them is never touched. Where a tag, a comment and a body end is the lint's own (`tags.ts`), so no page passes
 * it and then runs without a script. The hub's smoke check stamps alike (`sidebar_page_smoke.rs`).
 */
export function stampScripts(html: string, nonce: string): string {
  let out = "";
  let i = 0;
  const lower = asciiLower(html);
  while (i < html.length) {
    const lt = html.indexOf("<", i);
    if (lt < 0) {
      out += html.slice(i);
      break;
    }
    out += html.slice(i, lt);
    if (html.startsWith("<!--", lt)) {
      const stop = commentEnd(html, lt + 4);
      out += html.slice(lt, stop);
      i = stop;
      continue;
    }
    const written = tagName(html, lt + 1);
    if (!written) {
      out += "<";
      i = lt + 1;
      continue;
    }
    const tag = asciiLower(written);
    const close = tagEnd(html, lt + 1 + written.length);
    const open = html.slice(lt, close);
    out += tag === "script" ? stampTag(open, nonce) : open;
    i = bodyEnd(lower, tag, close);
    out += html.slice(close, i);
  }
  return out;
}

const ATTR = /([^ \t\n\r\f"'>\/=]+)(?:[ \t\n\r\f]*=[ \t\n\r\f]*(?:"[^"]*"|'[^']*'|[^ \t\n\r\f"'=<>`]+))?/g;

function stampTag(open: string, nonce: string): string {
  const inner = open.replace(/^<script/i, "").replace(/\/?>$/, "");
  const attrs: string[] = [];
  let src = false;
  for (const m of inner.matchAll(ATTR)) {
    const name = m[1]!.toLowerCase();
    if (name === "nonce") continue;
    if (name === "src") src = true;
    attrs.push(m[0]);
  }
  return `<script${attrs.length ? ` ${attrs.join(" ")}` : ""}${src ? "" : ` nonce="${nonce}"`}>`;
}

/** Nothing kept: every setting at its default. */
const NONE: Kept = { values: {} };

/** A page with `kept` (what its View's row keeps) in its settings block, its text there; as it is with none (`kept` null, or no block). */
export function withValues(html: string, kept: Kept | null | undefined): { html: string; block: Block | null; text: string | null } {
  const block = kept ? blockOf(html) : null;
  if (!block) return { html, block: null, text: null };
  const text = textWith(block, kept!);
  return { html: html.slice(0, block.from) + text + html.slice(block.to), block, text };
}

/** UTF-8 bytes of a string, counted as the hub counts them. */
function utf8(s: string): number {
  let n = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c < 0x80) n += 1;
    else if (c < 0x800) n += 2;
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length && (s.charCodeAt(i + 1) & 0xfc00) === 0xdc00) (n += 4), i++;
    else n += 3;
  }
  return n;
}

/**
 * The member's own `window.localStorage` for a View, made safe to put in its frame: string keys of 1 to 120
 * characters with no control character and string values of at most 64 KiB as JSON, at most 500 of them and 256 KiB
 * together (keys with `__ls__:`, values as JSON, as the hub counts them), by key; the first key past the budget and
 * every key after it are left out, as the hub's own snapshot (`max_bytes`) leaves them. Pairs, so `__proto__` is a key
 * like any other.
 */
export function lsSnapshot(given: Record<string, unknown> | undefined | null): [string, string][] {
  if (!given || typeof given !== "object") return [];
  const out: [string, string][] = [];
  let total = 0;
  for (const k of Object.keys(given).sort()) {
    const v = given[k];
    if (typeof v !== "string" || k.length < 1 || k.length > 120 || /[\u0000-\u001f\u007f-\u009f]/.test(k)) continue;
    const json = utf8(JSON.stringify(v));
    if (json > LS_VALUE_MOST) continue;
    const bytes = utf8(LS_PREFIX + k) + json;
    if (total + bytes > LS_BYTES_MOST || out.length >= LS_KEYS_MOST) break;
    total += bytes;
    out.push([k, v]);
  }
  return out;
}

export interface AssembleOpts {
  html: string;
  nonce: string;
  token: string;
  kitCss: string;
  theme: ThemeState;
  /** The kit the Page needs, `<html data-kit>`: what holds an older Page to its own kit's look. `KIT_LEAST` when left out. */
  kit?: number;
  /** `@font-face` rules with data: sources (the app's own Instrument Sans and JetBrains Mono). */
  fontCss?: string;
  scrollY?: number;
  title?: string;
  /** The member's own `window.localStorage` for this View (from `sidebar_page_store_get`, `scope: "member"`, `prefix: "__ls__:"`, keys without it). */
  localStorage?: Record<string, string>;
}

/** The document a Page's frame is handed (by its sandbox host page, never as `srcdoc`): both policies first, then the kit, the tokens, the bootstrap, the Page. */
export function assemble(o: AssembleOpts): string {
  const csp = cspFor(o.nonce);
  if (!/^[0-9a-f]{32}$/.test(o.token)) throw new Error("a token is 128 bits as hex");
  for (const [what, css] of [["kit", o.kitCss], ["fonts", o.fontCss ?? ""]] as const) if (/<\/style/i.test(css)) throw new Error(`the ${what} css cannot hold </style`);
  const theme = o.theme;
  const vars = tokensFor(theme);
  // `pill.kit` is what this app has; the attribute, what the Page was made with.
  const kit = o.kit !== undefined && Number.isInteger(o.kit) && o.kit > 0 ? o.kit : KIT_LEAST;
  const boot = frameScript({ token: o.token, kit: KIT_VERSION, view: kit, mode: theme.mode, frame: theme.frame, pointer: theme.pointer, scrollY: Math.max(0, Math.round(o.scrollY ?? 0)), ls: lsSnapshot(o.localStorage), words: frameWords() });
  const page = stampScripts(o.html.replace(/^\uFEFF?\s*<!doctype[^>]*>/i, ""), o.nonce);
  const title = (o.title ?? t("views.fallbackTitle")).replace(/[<>&"]/g, "");
  return (
    `<!doctype html><html lang="${htmlLangFor(activeLocale())}" data-kit="${kit}" data-mode="${theme.mode}" data-frame="${theme.frame}" data-pointer="${theme.pointer}"><head>` +
    `<meta charset="utf-8">` +
    `<meta http-equiv="Content-Security-Policy" content="${csp}">` +
    `<meta http-equiv="Content-Security-Policy" content="${CSP_INLINE_ONLY}">` +
    `<meta http-equiv="x-dns-prefetch-control" content="off">` +
    `<meta name="referrer" content="no-referrer">` +
    `<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, viewport-fit=cover">` +
    `<title>${title}</title>` +
    (o.fontCss ? `<style id="pill-fonts">${o.fontCss}</style>` : "") +
    `<style id="pill-kit">${o.kitCss}</style>` +
    `<style id="pill-tokens">${tokensCss(vars)}</style>` +
    `<script nonce="${o.nonce}">${boot}</script>` +
    `</head>` +
    page
  );
}

/** The window and document a mount lives in, stood in for by the tests. */
export interface Env {
  doc: Document;
  /** The app's window: it hears the frame's `hello`, its sandbox host page saying it is ready, and the app itself going. */
  win: Pick<Window, "addEventListener" | "removeEventListener">;
  clock?: Clock;
  random?: (b: Uint8Array) => Uint8Array;
}

export interface MountOpts {
  /** Where the frame goes. */
  parent: Element;
  html: string;
  kitCss: string;
  fontCss?: string;
  host: HostApi;
  theme: ThemeState;
  /** The kit the version in `html` needs (`<html data-kit>`): `KIT_LEAST` when left out. */
  kit?: number;
  title?: string;
  /** Where to scroll once the Page is ready (a clean reload keeps its place). */
  scrollY?: number;
  /**
   * The member's own `window.localStorage` for this View, keys without `__ls__:` (from `sidebar_page_store_get` with
   * `scope: "member"` and `prefix: "__ls__:"`). What the View writes goes to `host.store` under `__ls__:` keys with
   * `{ scope: "member" }`; another device's writes come through `host.store.subscribe` or `syncLocalStorage`.
   */
  localStorage?: Record<string, string>;
  /**
   * Whether the hub keeps a member-scoped store (`Pill.hasFeature("sidebar_page_member_store")`). True when left out.
   * False: the View's `localStorage` stays in its frame, and `pill.store` calls with `{ scope: "member" }` are refused.
   */
  memberStore?: boolean;
  /**
   * Whether the hub keeps the member's sign-ins for Views (`Pill.hasFeature("sidebar_page_auth")`). True when left
   * out. False: every `pill.auth` call is refused (`unsupported`).
   */
  pageAuth?: boolean;
  /** The View's id: a store change naming another View's is never this one's. */
  pageId?: string;
  /**
   * What the View's row keeps for its settings (`SidebarPage.custom`), put in the page's own block before it runs.
   * None (or left out): the page runs byte for byte as it was published.
   */
  settings?: Kept | null;
  /** How long the Page has to call `pill.ready()` once its document is handed (the bridge's 5 s when left out). */
  readyMs?: number;
  /**
   * How long the sandbox host page has to load and say it is ready before the mount ends with a `host` fault (the
   * app's, never the View's). `HOST_READY_MS` when left out.
   */
  hostReadyMs?: number;
  /**
   * How long the bootstrap has to vouch for the frame's second load before the mount ends (the View's fault).
   * `LOADED_MS` when left out.
   */
  loadedMs?: number;
  onReady?: () => void;
  onFault?: (f: Fault) => void;
  onError?: (e: PageError) => void;
  onDirty?: (dirty: boolean) => void;
  onPicked?: (p: Picked | null) => void;
}

export interface PageMount {
  readonly frame: HTMLIFrameElement | null;
  readonly alive: boolean;
  readonly ready: boolean;
  readonly dirty: boolean;
  readonly scrollY: number;
  /** Pushes how the app is drawn now, into the frame as it is: no reload. */
  theme(t: ThemeState): void;
  /**
   * The View's settings as they are kept now. A page that says it hears a change (`live`) is told of it where it stands;
   * false: it does not, so it takes them once reloaded.
   */
  customize(kept: Kept | null): boolean;
  /** Edit with agent: the person picks one element; `onPicked` hears it. */
  pick(on: boolean): void;
  /**
   * A fresh copy of the Page (new nonce, token and frame) at the same place. While something typed in it is unsaved
   * it does nothing and answers false, unless `force`. `html` replaces the Page (a new version), `kit` the kit it needs.
   */
  reload(opts?: { force?: boolean; html?: string; kit?: number }): boolean;
  diagnostics(): { errors: PageError[]; console: PageError[] };
  /** Another device's changes to the View's `localStorage`: the View fires `storage` for each. */
  syncLocalStorage(ops: LsOp[]): void;
  destroy(): void;
}

/**
 * Whether a Page may refuse a finger's moves: the kit's kanban does once a card is held (`ui.ts` `kanban`), or a script of
 * its own. Neither can without the word.
 */
export const refusesMoves = (html: string): boolean => /kanban|touchmove/i.test(html);

/** Mounts a Page into `parent`; the mount lasts until `destroy`, a navigation, or the app's own reload. */
export function mountPage(o: MountOpts, env: Env): PageMount {
  const clock = env.clock ?? realClock;
  let theme = o.theme;
  let html = o.html;
  let kit = o.kit;
  let settings = o.settings ?? null;
  // The settings block of the page mounted, and its text as the page has it now: null for a page with none.
  let block: Block | null = null;
  let said: string | null = null;
  let frame: HTMLIFrameElement | null = null;
  let bridge: Bridge | null = null;
  let dead = false;
  let dirty = false;
  let scrollY = Math.max(0, o.scrollY ?? 0);
  // What the View's `localStorage` holds, carried across a reload.
  let ls: Record<string, string> = Object.fromEntries(lsSnapshot(o.localStorage));
  let loads = 0;
  let listening = false;
  // Stops listening for the frame's host page to say it is ready (it may never have).
  let unhand: (() => void) | undefined;
  // Which of the frame's `leave`s are the app's own going, not the View's.
  let unload: UnloadWatch | undefined;
  // Holds a finger's moves in the frame refusable, while it is there (`start`).
  let moves: TouchMoves | undefined;
  // Whether the bootstrap has vouched for the frame's second load: only then may it be asked again.
  let vouched = false;
  // The wait for the host page to say it is ready, from the frame going in until its page is handed.
  let hostTimer: unknown = null;
  const clearHostTimer = () => {
    if (hostTimer !== null) clock.clear(hostTimer);
    hostTimer = null;
  };
  // The wait for the bootstrap to vouch for the frame's second load.
  let loadedTimer: unknown = null;
  const clearLoadedTimer = () => {
    if (loadedTimer !== null) clock.clear(loadedTimer);
    loadedTimer = null;
  };

  // The app's window hears one message per mount: the frame's `hello`. Then it stops listening.
  const onMessage = (e: MessageEvent) => {
    if (bridge && bridge.handle({ source: e.source, data: e.data, ports: e.ports })) unlisten();
  };
  const unlisten = () => {
    if (listening) env.win.removeEventListener("message", onMessage as EventListener);
    listening = false;
  };

  const kill = (detail: string) => {
    if (dead) return;
    dead = true;
    teardown();
    o.onFault?.({ kind: "navigation", detail });
  };

  const teardown = () => {
    if (bridge) ls = bridge.lsSnapshot();
    if (bridge) bridge.revoke();
    bridge = null;
    const f = frame;
    frame = null;
    clearHostTimer();
    clearLoadedTimer();
    unhand?.();
    unhand = undefined;
    unload?.stop();
    unload = undefined;
    moves?.stop();
    moves = undefined;
    if (f) {
      f.removeEventListener("load", onLoad);
      // Emptied first: whatever it shows goes now, before the screen catches up.
      emptyFrame(f);
      f.remove();
    }
    unlisten();
  };

  // The first load is the sandbox host page, the second the page the app made written in its place; any other is a
  // document the app did not put there. The second is the app's only once the bootstrap vouches for it: a document the
  // page navigated to after wiping its own (`document.open()`, before its load) would otherwise count as the second.
  function onLoad() {
    loads += 1;
    if (loads > 2) return kill("the page loaded another document");
    if (!bridge) return;
    // From the first: a Page that hangs in its first task is never heard to say hello, nor anything else. One that missed
    // its `pill.ready()` is told of sooner, but keeps its frame (it may yet be ready): this is what takes it away.
    unload?.watch();
    if (loads !== 2) return;
    const b = bridge;
    clearLoadedTimer();
    loadedTimer = clock.set(() => {
      loadedTimer = null;
      if (!dead && bridge === b) kill("the frame loaded a document its page did not vouch for");
    }, o.loadedMs ?? LOADED_MS);
    b.vouch();
  }

  const start = () => {
    const nonce = mint(env.random);
    const token = mint(env.random);
    // The frame's channel is in its address, which the Page can read: never the nonce or the token.
    let channel = mint(env.random);
    for (let i = 0; channel === nonce || channel === token; i++) {
      if (i >= 3) throw new Error("no fresh channel for the frame");
      channel = mint(env.random);
    }
    const f = env.doc.createElement("iframe");
    f.setAttribute("sandbox", SANDBOX);
    f.setAttribute("referrerpolicy", REFERRER);
    f.setAttribute("title", o.title ?? t("views.fallbackTitle"));
    f.setAttribute("allow", "");
    f.className = "u-page-frame";
    const b = new Bridge({
      token,
      source: () => (frame === f ? f.contentWindow : null),
      host: o.host,
      clock,
      readyMs: o.readyMs,
      onReady: () => o.onReady?.(),
      onFault: (fault) => {
        if (!dead) o.onFault?.(fault);
      },
      onError: (e) => o.onError?.(e),
      onDirty: (d) => {
        dirty = d;
        o.onDirty?.(d);
      },
      onScroll: (y) => (scrollY = y),
      onPicked: (p) => {
        if (!o.onPicked) return;
        if (!p) return o.onPicked(null);
        const errors = b.diagnostics().errors.slice(-10);
        Promise.resolve()
          .then(() => (o.host.route?.get ? o.host.route.get() : {}))
          .catch(() => ({}))
          .then((route) => {
            if (bridge === b) o.onPicked?.({ ...p, route: (route ?? {}) as Record<string, string>, errors });
          });
      },
      onLeave: () => {
        if (!unload?.excuses()) return kill(LEFT);
        // The app may be going: what the View wrote and the rate still holds goes now, as it would were the mount ended.
        // Never on the View's own word: the app's window excused this, once.
        if (bridge === b) b.flushLs();
      },
      onLoaded: () => {
        if (bridge !== b) return;
        vouched = true;
        clearLoadedTimer();
        unload?.heard();
      },
      onReset: () => kill("the page reset its document"),
      localStorage: ls,
      ...(o.memberStore === undefined ? {} : { memberStore: o.memberStore }),
      ...(o.pageAuth === undefined ? {} : { pageAuth: o.pageAuth }),
      ...(o.pageId === undefined ? {} : { pageId: o.pageId }),
    });
    loads = 0;
    vouched = false;
    dirty = false;
    frame = f;
    bridge = b;
    f.addEventListener("load", onLoad);
    const page = withValues(html, settings);
    block = page.block;
    said = page.text;
    const doc = assemble({ html: page.html, nonce, token, kitCss: o.kitCss, fontCss: o.fontCss, theme, kit, scrollY, title: o.title, localStorage: ls });
    // Heard before the frame loads, so its host page's ready is never missed. The wait for `pill.ready()` starts once
    // the page is handed: the host page's own load (a network fetch) is never counted against the View.
    unhand = handDoc(f, channel, doc, env.win, () => {
      clearHostTimer();
      if (!dead && bridge === b) b.arm();
    });
    f.src = frameSrc(channel);
    if (!listening) env.win.addEventListener("message", onMessage as EventListener);
    listening = true;
    unload = watchUnload({
      ear: env.win,
      ask: () => {
        if (!vouched || bridge !== b) return false;
        b.vouch();
        return true;
      },
      end: kill,
      clock,
    });
    // A listener of the app's own, that refuses nothing: once a toast has shown, its host lies open over the window
    // (`kit/Toast.tsx`), and where the frame runs in the app's process (Android's web view) Chromium lets a finger's moves
    // go past every listener in it, one on its own document too: a held card is dropped as the board scrolls under it.
    // One on the app's document has them wait for the frame's again. Only for a Page that may refuse them, and gone with it.
    if (refusesMoves(html)) moves = touchMoves(env.doc, () => {}, { late: false });
    o.parent.append(f);
    // A host page that never says it is ready (missing, refused, stalled) ends the mount, never a skeleton forever;
    // the fault is the app's (`host`), not the View's.
    hostTimer = clock.set(() => {
      hostTimer = null;
      if (dead || bridge !== b) return;
      dead = true;
      teardown();
      o.onFault?.({ kind: "host", detail: "the sandbox host page did not start" });
    }, o.hostReadyMs ?? HOST_READY_MS);
  };

  start();

  return {
    get frame() {
      return frame;
    },
    get alive() {
      return !dead;
    },
    get ready() {
      return !!bridge && bridge.ready;
    },
    get dirty() {
      return dirty;
    },
    get scrollY() {
      return scrollY;
    },
    theme(t) {
      theme = t;
      const vars = Object.fromEntries(Object.entries(tokensFor(t)).filter(([, v]) => safeValue(v)));
      bridge?.tokens({ mode: t.mode, frame: t.frame, pointer: t.pointer, vars });
    },
    customize(kept) {
      settings = kept;
      if (dead) return true;
      // The page mounted before its settings were known (a hub's welcome came late) has them read now.
      const now = block ? { block, text: textWith(block, kept ?? NONE) } : withValues(html, kept);
      if (now.text === null || now.text === (said ?? textWith(now.block!, NONE))) return true;
      if (!now.block!.live) return false;
      block = now.block;
      said = now.text;
      bridge?.customize(now.text);
      return true;
    },
    pick(on) {
      bridge?.pick(on);
    },
    reload(opts = {}) {
      if (dead) return false;
      if (dirty && !opts.force) return false;
      if (typeof opts.html === "string") html = opts.html;
      if (opts.kit !== undefined) kit = opts.kit;
      teardown();
      start();
      return true;
    },
    diagnostics() {
      return bridge ? bridge.diagnostics() : { errors: [], console: [] };
    },
    syncLocalStorage(ops) {
      bridge?.syncLocalStorage(ops);
    },
    destroy() {
      if (dead) return;
      dead = true;
      teardown();
    },
  };
}
