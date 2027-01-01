// The script the app puts first in every Page's frame (with the mount's nonce): it builds the frozen `window.pill`
// before the Page's own scripts run, and is the only way the Page speaks to the app.
//
// `bootFrame` runs inside the frame, serialized with `Function.prototype.toString` together with `makeCharts`,
// `makeUi`, `makeUi3`, `defineIcons` and `tendSwitches`; so none of them names anything outside itself. Before any of the Page runs it removes
// its own script element (the token is in its text), takes the built-ins it relies on, opens a `MessageChannel` and
// hands the app one end in a single `{ pill: token, t: "hello" }`. That message is the only one that ever carries the
// token; everything after it, both ways, goes over the channel, which no other document (a Page that navigated
// away included) can reach. Messages are written as object literals, so nothing a Page puts on `Object.prototype`
// sees or stops them.

import { makeCharts } from "./charts";
import { defineIcons, ICON_BOXES, ICONS } from "./icons";
import { tendSwitches } from "./switches";
import { makeUi, makeUi3 } from "./ui";
import type { FrameWords } from "./frameWords";
import type { Frame, Mode, Pointer } from "./types";

export interface BootConfig {
  token: string;
  kit: number;
  /** The kit the View was made for: under 3, kit 3's helpers are not sent to it. The newest when left out. */
  view?: number;
  mode: Mode;
  frame: Frame;
  pointer: Pointer;
  /** Where the last clean copy of this Page was scrolled to, put back once the Page is ready. */
  scrollY: number;
  /** The member's own `window.localStorage` for this View, as `[key, value]` pairs (sandbox.ts `lsSnapshot`). */
  ls?: [string, string][];
  /** What the kit says in the frame, in the app's language (`frameWords.ts`); left out in English, which it has itself. */
  words?: FrameWords;
}

/** JSON that cannot end the script it sits in. */
export function inScript(value: unknown): string {
  return JSON.stringify(value ?? null)
    .replace(/</g, "\\u003c")
    .replace(/>/g, "\\u003e")
    .replace(/\u2028/g, "\\u2028")
    .replace(/\u2029/g, "\\u2029");
}

export function bootFrame(
  cfg: BootConfig,
  charts: (internals: false, words?: FrameWords["charts"]) => unknown,
  ui: (words?: FrameWords["ui"]) => unknown,
  icons: (set: Record<string, string>, win?: typeof globalThis, boxes?: Record<string, string>) => void,
  iconSet: Record<string, string>,
  iconBoxes: Record<string, string>,
  switches: () => void,
  ui3: ((base: unknown, words?: FrameWords["ui"]) => object) | null,
): void {
  "use strict";
  const me = document.currentScript;
  if (me) me.remove();
  const win = window;
  // The built-ins the bridge leans on, taken before the Page can replace them.
  const Chan = MessageChannel;
  const portPost = MessagePort.prototype.postMessage;
  const freeze = Object.freeze;
  const define = Object.defineProperty;
  const keys = Object.keys;
  const entries = Object.entries;
  const stringify = JSON.stringify;
  const Err = Error;
  const TypeErr = TypeError;
  const Prom = Promise;
  const Table = Map;
  const isArr = Array.isArray;
  const Ev = Event;
  const hear = win.dispatchEvent.bind(win) as (e: Event) => boolean;
  const now = Date.now;
  const listen = (on: EventTarget, type: string, fn: (e: Event) => void, opts?: AddEventListenerOptions | boolean) => on.addEventListener(type, fn as EventListener, opts);

  // The channel: one end kept here, the other handed to the app with the token, once.
  const ch = new Chan();
  const port = ch.port1;
  const send = portPost.bind(port) as (m: unknown) => void;
  win.parent.postMessage({ pill: cfg.token, t: "hello", kit: cfg.kit }, "*", [ch.port2]);

  // An error from another realm (the app's, a callback's) is not `instanceof` this one's Error: read it by shape.
  const isErr = (e: unknown): e is { name?: unknown; message: string; stack?: unknown } => !!e && typeof e === "object" && typeof (e as { message?: unknown }).message === "string";
  const cut = (s: unknown, n = 2000) => {
    const t = typeof s === "string" ? s : isErr(s) ? `${typeof s.name === "string" ? s.name : "Error"}: ${s.message}` : (() => {
      try {
        return stringify(s) ?? String(s);
      } catch {
        return String(s);
      }
    })();
    return t.length > n ? `${t.slice(0, n)}…` : t;
  };

  // What went wrong, told as it happens (at most 200 in any ten seconds: a loop that throws is not a flood).
  let told = 0;
  let since = now();
  const tell = (m: unknown) => {
    const t = now();
    if (t - since > 10000) (since = t), (told = 0);
    if (++told > 200) return;
    try {
      send(m);
    } catch {
      /* the app is gone */
    }
  };
  listen(win, "error", (ev) => {
    const e = ev as ErrorEvent;
    tell({ t: "error", kind: "error", message: cut(e.message || "Script error"), stack: cut(e.error && e.error.stack ? e.error.stack : "") });
  });
  listen(win, "unhandledrejection", (ev) => {
    const r = (ev as PromiseRejectionEvent).reason;
    tell({ t: "error", kind: "rejection", message: cut(isErr(r) ? r.message : r), stack: cut(isErr(r) && typeof r.stack === "string" ? r.stack : "") });
  });
  const con = win.console as unknown as Record<string, (...a: unknown[]) => void>;
  for (const level of ["error", "warn", "log"]) {
    const was = con[level];
    if (typeof was !== "function") continue;
    const orig = was.bind(win.console);
    con[level] = (...a: unknown[]) => {
      orig(...a);
      tell({ t: "console", level, message: cut(a.map((x) => cut(x, 500)).join(" ")) });
    };
  }

  // `window.localStorage` and `window.sessionStorage`, the Page's own. The frame's origin is opaque, so the
  // browser's would throw `SecurityError` on any touch; these are defined on the window first (shadowing the
  // browser's, which never run) and never reach the app's own storage. `localStorage` starts from the member's own
  // copy for this View (`cfg.ls`), sends what changes to the app (`{ t: "ls" }`, held `LS_FLUSH_MS` (250 ms) and sent per key,
  // and at once as the Page leaves), and takes what another device changed (`{ t: "ls_sync" }`) with a real `storage`
  // event. `sessionStorage` lasts while this frame does and is never sent. Each is a `Proxy` over a `Map` with the
  // built-ins it uses taken now, so a key of `__proto__` or `constructor` is a key like any other and nothing a Page
  // puts on a prototype reads or stops it.
  const rapply = Reflect.apply;
  const rget = Reflect.get;
  const rset = Reflect.set;
  const rhas = Reflect.has;
  const rown = Reflect.ownKeys;
  const rdesc = Reflect.getOwnPropertyDescriptor;
  const rdel = Reflect.deleteProperty;
  const create = Object.create;
  const ObjProto = Object.prototype;
  const hasOwn = ObjProto.hasOwnProperty;
  const Str = String;
  const charAt = Str.prototype.charCodeAt;
  const code = (s: string, i: number) => rapply(charAt, s, [i]) as number;
  const Prox = Proxy;
  const MP = Table.prototype;
  const mGet = MP.get;
  const mSet = MP.set;
  const mHas = MP.has;
  const mDel = MP.delete;
  const mClear = MP.clear;
  const mKeys = MP.keys;
  const mSize = (rdesc(MP, "size") as PropertyDescriptor).get as () => number;
  const itNext = (Object.getPrototypeOf(rapply(mKeys, new Table(), [])) as { next: () => IteratorResult<string> }).next;
  const DomErr = typeof win.DOMException === "function" ? win.DOMException : null;
  const StorageEv = typeof win.StorageEvent === "function" ? win.StorageEvent : null;
  const fire = typeof win.dispatchEvent === "function" ? win.dispatchEvent.bind(win) : null;
  const later = typeof win.setTimeout === "function" ? win.setTimeout.bind(win) : null;
  type Op = { op: "set"; k: string; v: string } | { op: "remove"; k: string } | { op: "clear" };
  // Appended by definition, never by assignment: a setter a Page puts on `Object.prototype["0"]` is never run.
  const add = <T>(list: T[], value: T) => {
    define(list, list.length, { __proto__: null, value, writable: true, enumerable: true, configurable: true } as PropertyDescriptor);
  };
  const mapKeys = (m: Map<string, unknown>): string[] => {
    const out: string[] = [];
    const it = rapply(mKeys, m, []);
    for (;;) {
      const r = rapply(itNext, it, []) as IteratorResult<string>;
      if (r.done) return out;
      add(out, r.value);
    }
  };
  // UTF-8 bytes, counted as the hub counts them.
  const utf8 = (s: string) => {
    let n = 0;
    for (let i = 0; i < s.length; i++) {
      const c = code(s, i);
      if (c < 0x80) n += 1;
      else if (c < 0x800) n += 2;
      else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length && (code(s, i + 1) & 0xfc00) === 0xdc00) (n += 4), i++;
      else n += 3;
    }
    return n;
  };
  // What a key and its value take of the 256 KiB: the key as the member's store keeps it (`__ls__:` first) and the
  // value as JSON, as the hub counts them.
  const cost = (k: string, v: string) => utf8("__ls__:" + k) + utf8(stringify(v));
  // 1 to 120 characters, none a control character (with `__ls__:`, a store key of the hub's).
  const okKey = (k: string) => {
    if (k.length < 1 || k.length > 120) return false;
    for (let i = 0; i < k.length; i++) {
      const c = code(k, i);
      if (c < 0x20 || (c >= 0x7f && c <= 0x9f)) return false;
    }
    return true;
  };
  const quota = (why: string) => {
    if (DomErr) return new DomErr(why, "QuotaExceededError");
    const e = new Err(why);
    define(e, "name", { __proto__: null, value: "QuotaExceededError" } as PropertyDescriptor);
    return e;
  };
  const makeStorage = (data: Map<string, string>, onOp: ((op: Op) => void) | null) => {
    let used = 0;
    const first = mapKeys(data);
    for (let i = 0; i < first.length; i++) used += cost(first[i] as string, rapply(mGet, data, [first[i]]) as string);
    const api = create(ObjProto) as Record<string | symbol, unknown>;
    const method = (name: string | symbol, value: unknown) => define(api, name, { __proto__: null, value, writable: true, configurable: true } as PropertyDescriptor);
    const setItem = (key: unknown, value: unknown) => {
      const k = Str(key);
      const v = Str(value);
      if (!okKey(k)) throw new TypeErr("pill: a localStorage key is 1 to 120 characters, none a control character");
      const had = rapply(mHas, data, [k]) ? (rapply(mGet, data, [k]) as string) : null;
      if (had === v) return;
      const c = cost(k, v);
      if (utf8(stringify(v)) > 65536) throw quota("pill: one localStorage value holds at most 64 KiB");
      if (had === null && rapply(mSize, data, []) >= 500) throw quota("pill: localStorage holds at most 500 keys");
      if (used - (had === null ? 0 : cost(k, had)) + c > 262144) throw quota("pill: localStorage holds at most 256 KiB, keys and values together");
      used += c - (had === null ? 0 : cost(k, had));
      rapply(mSet, data, [k, v]);
      if (onOp) onOp({ op: "set", k, v });
    };
    const removeItem = (key: unknown) => {
      const k = Str(key);
      if (!rapply(mHas, data, [k])) return;
      used -= cost(k, rapply(mGet, data, [k]) as string);
      rapply(mDel, data, [k]);
      if (onOp) onOp({ op: "remove", k });
    };
    method("getItem", (key: unknown) => {
      const k = Str(key);
      return rapply(mHas, data, [k]) ? rapply(mGet, data, [k]) : null;
    });
    method("setItem", setItem);
    method("removeItem", removeItem);
    method("clear", () => {
      if (!rapply(mSize, data, [])) return;
      rapply(mClear, data, []);
      used = 0;
      if (onOp) onOp({ op: "clear" });
    });
    method("key", (n: unknown) => {
      const i = +(n as number) >>> 0;
      const all = mapKeys(data);
      return i < all.length ? all[i] : null;
    });
    define(api, "length", { __proto__: null, get: () => rapply(mSize, data, []), configurable: true } as PropertyDescriptor);
    define(api, Symbol.toStringTag, { __proto__: null, value: "Storage", configurable: true } as PropertyDescriptor);
    const target = create(api) as object;
    // A stored key reads as a property unless the prototype chain names it (`getItem`, `length`, `hasOwnProperty`),
    // as the browser's own Storage does.
    const seen = (p: string | symbol): p is string => typeof p === "string" && !rhas(target, p) && (rapply(mHas, data, [p]) as boolean);
    const isData = (d: PropertyDescriptor) => rapply(hasOwn, d, ["value"]) && !rapply(hasOwn, d, ["get"]) && !rapply(hasOwn, d, ["set"]);
    const handler = {
      __proto__: null,
      get: (t: object, p: string | symbol, r: unknown) => (seen(p) ? rapply(mGet, data, [p]) : rget(t, p, r)),
      set: (t: object, p: string | symbol, v: unknown, r: unknown) => {
        if (typeof p !== "string") return rset(t, p, v, r);
        setItem(p, v);
        return true;
      },
      has: (t: object, p: string | symbol) => rhas(t, p) || (typeof p === "string" && (rapply(mHas, data, [p]) as boolean)),
      deleteProperty: (t: object, p: string | symbol) => {
        if (!seen(p)) return rdel(t, p);
        removeItem(p);
        return true;
      },
      ownKeys: (t: object) => {
        const out: (string | symbol)[] = mapKeys(data);
        const more = rown(t);
        for (let i = 0; i < more.length; i++) add(out, more[i] as string | symbol);
        return out;
      },
      getOwnPropertyDescriptor: (t: object, p: string | symbol) =>
        seen(p) ? ({ __proto__: null, value: rapply(mGet, data, [p]), writable: true, enumerable: true, configurable: true } as PropertyDescriptor) : rdesc(t, p),
      defineProperty: (_t: object, p: string | symbol, d: PropertyDescriptor) => {
        if (typeof p !== "string" || !isData(d) || d.configurable === false) return false;
        setItem(p, d.value);
        return true;
      },
      setPrototypeOf: () => false,
      preventExtensions: () => false,
    } as unknown as ProxyHandler<object>;
    return { area: new Prox(target, handler) as Storage, data, used: () => used, set: (k: string, v: string | null, by: number) => (used += by, v === null ? rapply(mDel, data, [k]) : rapply(mSet, data, [k, v])) };
  };

  // The member's own copy, as the app gave it: pairs, so no key (`__proto__` included) is lost on the way in.
  const lsData = new Table<string, string>();
  const given = cfg.ls;
  if (given && typeof given === "object" && typeof given.length === "number")
    for (let i = 0; i < given.length; i++) {
      const pair = given[i];
      if (pair && typeof pair[0] === "string" && typeof pair[1] === "string" && okKey(pair[0])) rapply(mSet, lsData, [pair[0], pair[1]]);
    }
  // What changed here, held per key (a `clear` drops what was held before it) and sent together.
  const pending = new Table<string, Op>();
  let pendingClear = false;
  // When the held writes were last to be sent (0: none held). Past due by a second (a Page that cleared every timer),
  // the next write sends them again rather than wait for the Page to leave.
  let heldAt = 0;
  const flushLs = () => {
    heldAt = 0;
    if (!pendingClear && !rapply(mSize, pending, [])) return;
    const ops: Op[] = [];
    if (pendingClear) add<Op>(ops, { op: "clear" });
    const keys = mapKeys(pending);
    for (let i = 0; i < keys.length; i++) add(ops, rapply(mGet, pending, [keys[i]]) as Op);
    rapply(mClear, pending, []);
    pendingClear = false;
    try {
      send({ t: "ls", ops });
    } catch {
      /* the app is gone */
    }
  };
  const lsOp = (op: Op) => {
    if (op.op === "clear") {
      rapply(mClear, pending, []);
      pendingClear = true;
    } else rapply(mSet, pending, [op.k, op]);
    const t = now();
    if (heldAt && t - heldAt < 250 + 1000) return;
    heldAt = t;
    if (later) later(flushLs, 250);
    else Prom.resolve().then(flushLs);
  };
  const local = makeStorage(lsData, lsOp);
  const session = makeStorage(new Table<string, string>(), null);
  // Another device's change: kept, and told as the browser tells one (`storage`, its `storageArea` this
  // `localStorage`). Not for a key changed here and not yet sent (that write is newer), nor for a value it holds
  // already (its own write coming back).
  const announce = (key: string | null, oldValue: string | null, newValue: string | null) => {
    if (!StorageEv || !fire) return;
    try {
      // `storageArea` is left out of the init: Chromium checks it is a real `Storage` and throws. It is set after.
      const ev = new StorageEv("storage", { __proto__: null, key, oldValue, newValue, url: "pill://view" } as StorageEventInit);
      define(ev, "storageArea", { __proto__: null, value: local.area, enumerable: true, configurable: true } as PropertyDescriptor);
      fire(ev);
    } catch (err) {
      tell({ t: "error", kind: "error", message: cut(isErr(err) ? err.message : err), stack: cut(isErr(err) && typeof err.stack === "string" ? err.stack : "") });
    }
  };
  const synced = (ops: unknown) => {
    if (!ops || typeof ops !== "object" || typeof (ops as unknown[]).length !== "number") return;
    // A clear here not yet sent is newer than all of them: once sent, it takes away what they would set.
    if (pendingClear) return;
    const list = ops as unknown[];
    for (let i = 0; i < list.length; i++) {
      const op = list[i] as Op | null;
      if (!op || typeof op !== "object") continue;
      if (op.op === "clear") {
        let changed = false;
        const all = mapKeys(lsData);
        for (let j = 0; j < all.length; j++) {
          const k = all[j] as string;
          if (rapply(mHas, pending, [k])) continue;
          local.set(k, null, -cost(k, rapply(mGet, lsData, [k]) as string));
          changed = true;
        }
        if (changed) announce(null, null, null);
        continue;
      }
      if (typeof op.k !== "string" || !okKey(op.k) || rapply(mHas, pending, [op.k])) continue;
      const had = rapply(mHas, lsData, [op.k]) ? (rapply(mGet, lsData, [op.k]) as string) : null;
      if (op.op === "set" && typeof op.v === "string") {
        if (had === op.v) continue;
        local.set(op.k, op.v, cost(op.k, op.v) - (had === null ? 0 : cost(op.k, had)));
        announce(op.k, had, op.v);
      } else if (op.op === "remove" && had !== null) {
        local.set(op.k, null, -cost(op.k, had));
        announce(op.k, had, null);
      }
    }
  };
  for (const [name, area] of [["localStorage", local.area], ["sessionStorage", session.area]] as const) {
    try {
      define(win, name, { __proto__: null, value: area, writable: false, configurable: false, enumerable: true } as PropertyDescriptor);
    } catch {
      /* a window that will not take it keeps the browser's, which throws as it always did */
    }
  }

  // Calls and feeds.
  let seq = 0;
  const waiting = new Table<number, { ok: (v: unknown) => void; no: (e: Error) => void }>();
  const feeds = new Table<number, (v: unknown) => void>();
  const call = (m: string, a: unknown[]) =>
    new Prom((ok, no) => {
      const id = ++seq;
      waiting.set(id, { ok, no });
      try {
        send({ t: "call", id, m, a });
      } catch (err) {
        waiting.delete(id);
        no(new Err(`pill: ${m} takes plain data (${cut(err, 200)})`));
      }
    });
  const follow = (m: string, a: unknown[], cb: unknown) => {
    if (typeof cb !== "function") throw new TypeErr(`pill: ${m}.subscribe needs a callback`);
    const id = ++seq;
    feeds.set(id, cb as (v: unknown) => void);
    send({ t: "sub", id, m, a });
    let on = true;
    return () => {
      if (!on) return;
      on = false;
      feeds.delete(id);
      send({ t: "unsub", id });
    };
  };

  // The app's tokens, applied as they come: Dark / Light, frame, pointer, safe area, keyboard.
  const root = document.documentElement;
  const apply = (mode: unknown, frame: unknown, pointer: unknown, vars: unknown) => {
    if (mode === "dark" || mode === "light") root.setAttribute("data-mode", mode);
    if (frame === "desk" || frame === "phone") root.setAttribute("data-frame", frame);
    if (pointer === "fine" || pointer === "coarse") root.setAttribute("data-pointer", pointer);
    if (vars && typeof vars === "object")
      for (const [k, v] of entries(vars as Record<string, unknown>)) if (/^--u-[a-z0-9-]+$/.test(k) && typeof v === "string" && !/[<>{};\\]/.test(v)) root.style.setProperty(k, v);
  };

  // The View's settings changed (`pill-customize`, customize.ts): its block's text swapped where it stands, then the page
  // told (`pill:customize`). The block is looked up as it is needed, the page's own markup being read after this runs. With
  // none there (the page took it out) nothing is told. Its text is data in a script no browser runs, and stays so.
  const byId = typeof document.getElementById === "function" ? document.getElementById.bind(document) : null;
  const tellPage = typeof document.dispatchEvent === "function" ? document.dispatchEvent.bind(document) : null;
  const customized = (text: unknown) => {
    const el = byId && typeof text === "string" ? byId("pill-customize") : null;
    if (!el || !tellPage || el.tagName !== "SCRIPT" || el.getAttribute("type") !== "application/json") return;
    el.textContent = text as string;
    tellPage(new Ev("pill:customize"));
  };

  // Unsaved input: the app reloads a Page only while nothing typed in it is unsaved. Search boxes and anything
  // marked `data-pill-transient` are not kept work; a Page can also say so itself (`pill.dirty`, `pill.saved`).
  let dirty = false;
  const setDirty = (d: boolean) => {
    if (d === dirty) return;
    dirty = d;
    send({ t: "dirty", dirty: d });
  };
  const typed = (e: Event) => {
    const el = e.target as Element | null;
    if (!el || !el.closest) return;
    const field = el.closest("input, textarea, select, [contenteditable]:not([contenteditable='false'])");
    if (!field || field.closest("[data-pill-transient]")) return;
    if (field.tagName === "INPUT" && (field.getAttribute("type") || "").toLowerCase() === "search") return;
    setDirty(true);
  };
  listen(document, "input", typed, true);
  listen(document, "change", typed, true);
  // After the Page's own handlers: a submit the Page cancels (to save it itself) is not a save.
  listen(document, "submit", (e) => {
    if (!e.defaultPrevented) setDirty(false);
  });
  listen(document, "reset", (e) => {
    if (!e.defaultPrevented) setDirty(false);
  });

  // Where it is scrolled, said as it settles; put back once the Page says it is ready.
  let scrolled = 0;
  listen(
    win,
    "scroll",
    () => {
      if (scrolled) return;
      scrolled = win.requestAnimationFrame(() => {
        scrolled = 0;
        send({ t: "scroll", y: Math.round(win.scrollY) });
      });
    },
    { passive: true },
  );
  const restore = () => {
    if (!(cfg.scrollY > 0)) return;
    // Told first: a long table still on its way to a row (`scrollTo`, ui.ts) lets it go.
    hear(new Ev("pill-restore"));
    win.scrollTo(0, cfg.scrollY);
  };

  // Leaving for another document, by any way: the app is told as this one goes. Capture listeners on the window,
  // added before any of the Page's, run first: a Page cannot stop them.
  const leave = () => {
    // What `localStorage` holds unsent goes first: the app keeps it even as this document goes.
    flushLs();
    try {
      send({ t: "leave" });
    } catch {
      /* the app is gone */
    }
  };
  listen(win, "pagehide", leave, true);
  listen(win, "beforeunload", leave, true);

  // Its own document, vouched for: the app counts the frame's second load as this document's only once this says, over
  // the port, that the document finished loading (its window's own trusted `load`, heard by a capture listener added
  // before any of the Page's) and was never reset. `document.open()` wipes the document and every listener on it and
  // its window (this one and the leave guard above), so a Page could wipe it and navigate before its own load and have
  // its new document taken for the second load; a document it navigated to holds no port and cannot answer at all.
  // The wipe takes the document's children away (`<html>` with them): a `MutationObserver` on the document itself, its
  // getters taken now, sees that and says `reset` at once. A normal View never removes the document's own direct children
  // (its doctype, `<html>`, or any other node at the top level), in parsing or after; only the wipe does.
  let loaded = false;
  let reset = false;
  listen(
    win,
    "load",
    (e) => {
      if (e.isTrusted) loaded = true;
    },
    true,
  );
  const wiped = () => {
    if (reset) return;
    reset = true;
    try {
      send({ t: "reset" });
    } catch {
      /* the app is gone */
    }
  };
  const wobj = win as unknown as Record<string, unknown>;
  const Watch = typeof win.MutationObserver === "function" ? win.MutationObserver : null;
  const getter = (C: unknown, name: string) => {
    const d = typeof C === "function" ? rdesc((C as { prototype: object }).prototype, name) : undefined;
    return d && typeof d.get === "function" ? d.get : null;
  };
  const removedOf = getter(wobj.MutationRecord, "removedNodes");
  const countOf = getter(wobj.NodeList, "length");
  // What the app says is read through `MessageEvent.prototype.data`, an accessor a Page can redefine: one that did
  // would run with `this` the event, whose `target` is this end of the channel (to close, silencing `reset`, or to hand
  // to a frame of its own that answers `vouch` in its place). Taken now, before the Page runs, like the two above.
  const dataOf = getter(wobj.MessageEvent, "data");
  if (Watch && removedOf && countOf) {
    try {
      const watch = new Watch((records: MutationRecord[]) => {
        for (let i = 0; i < records.length; i++) if ((rapply(countOf, rapply(removedOf, records[i], []), []) as number) > 0) return wiped();
      });
      rapply(Watch.prototype.observe, watch, [document, { childList: true }]);
    } catch {
      /* no watch: the vouch alone still catches it */
    }
  }

  // The member's own press, said as it is heard: what the app opens a web page for (`pill.open` of kind `url`), one each.
  // The browser's own word that a press is under way (`navigator.userActivation`) counts one on Pill's bars and sheets
  // too, so the app also asks for this. Capture listeners on the window, added before any of the Page's, one for each
  // type (an event's `type` is a getter a Page can redefine; `isTrusted` is the event's own, which no script sets), what
  // they read of it through getters taken now: a Page can neither make a press, nor be ahead of one, nor have one count
  // twice. With no such getter, nothing it would tell apart counts.
  //
  // A pointer going down is a press, and so is a key: never one held down, nor one that presses nothing (Escape, a
  // modifier or a lock on its own). A click is one only with neither behind it (a screen reader's). One made by a pointer
  // says so (`detail`, how many clicks). One the browser makes of a key, or of another click (a label's, for its field),
  // is heard in the same task as that key or click: `counted`, until a task after it. Never by the clock, which a Page
  // that keeps the browser busy between a release and its click would run out.
  //
  // An `accesskey` is a key whose click is heard elsewhere. Chromium's comes in a task of its own after the `keydown`, held
  // down one for each repeat: with a key `down` a click is that key's, until it is let go. Its `keyup` may be heard by the
  // app instead (what it opened took the focus), so the click it made lets go of it too: a repeat puts it down again before
  // its own. WebKit's comes just before the `keydown`, in one task: `clicked`, and the key is no press more. A modifier or a
  // lock is never `down`: a screen reader's own chord holds them as it clicks. Firefox's comes with no key heard here at all
  // where Pill itself has the focus, which a Page can hand back at each click: it says a key made it (`mozInputSource`), and
  // that is a press on Pill, not in here.
  let counted = false;
  let clicked = false;
  let down = false;
  const repeatOf = getter(wobj.KeyboardEvent, "repeat");
  const keyOf = getter(wobj.KeyboardEvent, "key");
  const detailOf = getter(wobj.UIEvent, "detail");
  const sourceOf = getter(wobj.MouseEvent, "mozInputSource");
  const KEYBOARD = 6;
  const holdKeys = { __proto__: null, Meta: 1, Control: 1, Alt: 1, Shift: 1, AltGraph: 1, CapsLock: 1, NumLock: 1, ScrollLock: 1, Fn: 1, FnLock: 1 } as unknown as Record<string, unknown>;
  const uncount = () => void (counted = clicked = false);
  const count = () => {
    counted = true;
    if (later) later(uncount, 0);
  };
  const press = () => {
    if (picking) return;
    try {
      send({ t: "press" });
    } catch {
      /* the app is gone */
    }
  };
  /** What a getter taken at boot says of an event; undefined where there is none, or the event is not of its kind. */
  const said = (get: (() => unknown) | null, e: Event): unknown => {
    try {
      return get ? rapply(get, e, []) : undefined;
    } catch {
      return undefined;
    }
  };
  const onPress = (type: string, fn: (e: Event) => void) => listen(win, type, (e) => void (e.isTrusted && fn(e)), { capture: true, passive: true });
  onPress("pointerdown", () => (count(), press()));
  onPress("keydown", (e) => {
    count();
    const key = said(keyOf, e);
    if (typeof key === "string" && holdKeys[key]) return;
    down = true;
    if (!clicked && said(repeatOf, e) === false && typeof key === "string" && key !== "Escape") press();
  });
  // The click of an Enter comes with its `keypress`, a task after its `keydown`; a Space's, with its `keyup`.
  onPress("keypress", count);
  onPress("keyup", () => (count(), void (down = false)));
  onPress("click", (e) => {
    const made = said(detailOf, e) === 0;
    const bare = made && !counted && !down && said(sourceOf, e) !== KEYBOARD;
    count();
    if (made) down = false;
    if (!bare) return;
    clicked = true;
    press();
  });

  // Pick: asked for by the app (Edit with agent), one element, never by the Page. While it is on, every press and
  // click is the app's: the Page's own listeners never see them.
  let picking = false;
  let ring: HTMLElement | null = null;
  const esc = (s: string) => (win.CSS && win.CSS.escape ? win.CSS.escape(s) : s);
  const selector = (el: Element) => {
    const parts: string[] = [];
    let at: Element | null = el;
    while (at && at !== root) {
      if (at.id && document.querySelectorAll(`#${esc(at.id)}`).length === 1) {
        parts.unshift(`#${esc(at.id)}`);
        break;
      }
      const tag = at.tagName.toLowerCase();
      const p: Element | null = at.parentElement;
      const same = p ? Array.from(p.children).filter((c) => c.tagName === at!.tagName) : [];
      parts.unshift(same.length > 1 ? `${tag}:nth-of-type(${same.indexOf(at) + 1})` : tag);
      at = p;
    }
    return parts.join(" > ");
  };
  const clean = (el: Element) => {
    const c = el.cloneNode(true) as Element;
    c.querySelectorAll("script,style,iframe,object,embed,noscript,template").forEach((n) => n.remove());
    for (const n of [c, ...Array.from(c.querySelectorAll("*"))])
      for (const a of Array.from(n.attributes)) {
        const k = a.name.toLowerCase();
        if (k.startsWith("on") || k === "srcdoc" || k === "style" || /^\s*(javascript|data|vbscript):/i.test(a.value)) n.removeAttribute(a.name);
        else if (a.value.length > 200) n.setAttribute(a.name, `${a.value.slice(0, 200)}…`);
      }
    const h = c.outerHTML.replace(/\s+/g, " ").trim();
    return h.length > 4000 ? `${h.slice(0, 4000)}…` : h;
  };
  const show = (el: Element) => {
    if (!ring) {
      ring = document.createElement("div");
      ring.setAttribute("style", "position:fixed;box-sizing:border-box;pointer-events:none;z-index:2147483647;border:2px solid var(--u-focus);border-radius:3px;background:var(--u-select)");
    }
    if (!ring.isConnected) root.append(ring);
    const r = el.getBoundingClientRect();
    ring.style.left = `${r.left - 2}px`;
    ring.style.top = `${r.top - 2}px`;
    ring.style.width = `${r.width + 4}px`;
    ring.style.height = `${r.height + 4}px`;
  };
  const stopPick = () => {
    picking = false;
    if (ring) ring.remove();
    root.style.cursor = "";
  };
  const swallow = (e: Event) => {
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  listen(win, "mouseover", (e) => picking && e.target instanceof Element && show(e.target), true);
  for (const type of ["pointerdown", "pointerup", "mousedown", "mouseup", "touchstart", "touchend", "auxclick", "dblclick", "contextmenu"])
    listen(
      win,
      type,
      (e) => {
        if (picking) swallow(e);
      },
      { capture: true, passive: false },
    );
  listen(
    win,
    "click",
    (e) => {
      if (!picking || !(e.target instanceof Element)) return;
      swallow(e);
      const el = e.target;
      stopPick();
      const r = el.getBoundingClientRect();
      send({
        t: "picked",
        selector: selector(el) || el.tagName.toLowerCase(),
        quote: (el.textContent || "").replace(/\s+/g, " ").trim().slice(0, 200),
        html: clean(el),
        box: { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) },
        viewport: { w: win.innerWidth, h: win.innerHeight, scrollY: Math.round(win.scrollY) },
      });
    },
    true,
  );
  listen(
    win,
    "keydown",
    (e) => {
      if (picking && (e as KeyboardEvent).key === "Escape") {
        swallow(e);
        stopPick();
        send({ t: "picked", selector: "" });
      }
    },
    true,
  );

  // What the app says, over the channel only. While the port's `message` is dispatched, and through the microtask
  // checkpoint after it, `window.event` is that message and its `target` this port: anything of the Page run then (a
  // reply's `.then`, a feed's callback, a `MutationObserver` the tokens or a pick wake, a setter or a `Map.prototype`
  // method of its own) could take the port, to close it (no `reset` heard) or hand it to a frame of its own that
  // answers `vouch` in its place. So the handler runs nothing of the Page: it reads the message through the getter
  // taken at boot and holds it, and what it says is heard in a task of its own (the boot's `setTimeout`, in order),
  // where there is no `window.event`. A Page that clears that timer only stops hearing the app (unvouched, it is
  // ended); past due by a second, the next message sets it again.
  type Held = { d: Record<string, any>; next: Held | null };
  let head: Held | null = null;
  let tail: Held | null = null;
  let dueAt = 0;
  // What the Page's own code threw while a message was heard, told. Reading it runs the Page's getters (`message`,
  // `stack`), which may throw again: that is swallowed here, so it never leaves `drain` with the rest still held.
  const blame = (err: unknown) => {
    try {
      tell({ t: "error", kind: "error", message: cut(isErr(err) ? err.message : err), stack: cut(isErr(err) && typeof err.stack === "string" ? err.stack : "") });
    } catch {
      /* a throw from the Page's own value */
    }
  };
  const drain = () => {
    dueAt = 0;
    while (head) {
      const h: Held = head;
      head = h.next;
      if (!head) tail = null;
      try {
        heard(h.d);
      } catch (err) {
        blame(err);
      }
    }
  };
  port.onmessage = (e: MessageEvent) => {
    const d = dataOf ? rapply(dataOf, e, []) : e.data;
    if (!d || typeof d !== "object") return;
    if (!later) return heard(d);
    // A literal, its `next` its own: nothing on `Object.prototype` runs for it.
    const h: Held = { d, next: null };
    if (tail) tail.next = h;
    else head = h;
    tail = h;
    const t = now();
    if (dueAt && t - dueAt < 1000) return;
    dueAt = t;
    later(drain, 0);
  };
  function heard(d: Record<string, any>) {
    if (d.t === "reply") {
      const w = waiting.get(d.id);
      if (!w) return;
      waiting.delete(d.id);
      if (d.ok) w.ok(d.value);
      else {
        const err = new Err(String((d.error && d.error.message) || "refused"));
        // A descriptor with no prototype: accessors a Page puts on Object.prototype (`get`, `set`, `value`) cannot
        // reach it.
        define(err, "code", { __proto__: null, value: String((d.error && d.error.code) || "refused"), enumerable: true } as PropertyDescriptor);
        w.no(err);
      }
    } else if (d.t === "event") {
      const cb = feeds.get(d.id);
      if (!cb) return;
      try {
        cb(d.value);
      } catch (err) {
        blame(err);
      }
    } else if (d.t === "ls_sync") synced(d.ops);
    else if (d.t === "tokens") apply(d.mode, d.frame, d.pointer, d.vars);
    else if (d.t === "customize") customized(d.text);
    else if (d.t === "vouch") {
      if (loaded && !reset) send({ t: "loaded" });
      else wiped();
    }
    else if (d.t === "pick") {
      if (d.on) {
        picking = true;
        root.style.cursor = "crosshair";
      } else stopPick();
    }
  }

  // `pill.menu({ items, anchor })` with an element for its anchor: an element cannot cross to the app, so its box in this
  // frame goes in its place (the app draws the menu under it). One with no box (gone, or not drawn) is no anchor.
  const Elem = typeof win.Element === "function" ? win.Element : null;
  const boxOf = Elem && Elem.prototype.getBoundingClientRect;
  const boxed = (el: Element) => {
    const r = rapply(boxOf!, el, []) as DOMRect;
    return r.width > 0 && r.height > 0 ? { x: r.left, y: r.top, w: r.width, h: r.height } : null;
  };
  // One that names no anchor (a View of kit 2 cannot) opens under what was pressed for it: the control, or where none
  // stands (a day of a calendar, a right click, something let go of) the point itself. It is the last press there was,
  // however long the View then took to ask: a menu is always about a press. After a key on no control there is none, and
  // the menu is the app's sheet, as it is for a View that says `anchor: null`, and always on a phone.
  const CONTROL = 'button,a[href],summary,select,input,[role="button"],[role="combobox"],[role="tab"],[role="menuitem"],[aria-haspopup],.u-btn';
  const closest = Elem && Elem.prototype.closest;
  let pressed: { on: Element | null; at: { x: number; y: number; w: 0; h: 0 } | null } | null = null;
  const pressing = (e: Event) => {
    if (picking || !Elem || !closest) return;
    const { target, clientX: x, clientY: y } = e as MouseEvent;
    const on = target instanceof Elem ? (rapply(closest, target, [CONTROL]) as Element | null) : null;
    // A key's click has no point of its own (0, 0), a key's press none at all.
    const at = typeof x === "number" && (x || y) ? ({ x, y, w: 0, h: 0 } as const) : null;
    const b = on && at && e.type !== "contextmenu" ? boxed(on) : null;
    // Let go of off the control it was held from (a pointer captured), or a right click: the point.
    const off = at && on && (!b || x < b.x || x > b.x + b.w || y < b.y || y > b.y + b.h);
    pressed = { on: off ? null : on, at };
  };
  for (const type of ["pointerdown", "pointerup", "click", "contextmenu", "drop", "keydown"]) listen(win, type, pressing, { capture: true, passive: true });
  const anchored = (given: unknown) => {
    if (!Elem || !boxOf || !given || typeof given !== "object") return given;
    const { anchor, ...rest } = (isArr(given) ? { items: given } : given) as { anchor?: unknown };
    if (anchor instanceof Elem) {
      const r = rapply(boxOf, anchor, []) as DOMRect;
      return r.width > 0 && r.height > 0 ? { ...rest, anchor: { x: r.left, y: r.top, w: r.width, h: r.height } } : rest;
    }
    if (anchor !== undefined || !pressed) return given;
    const box = (pressed.on && boxed(pressed.on)) || pressed.at;
    return box ? { ...rest, anchor: box } : given;
  };

  let readied = false;
  const kit2 = ui(cfg.words && cfg.words.ui) as object;
  const pill = freeze({
    kit: cfg.kit,
    ready() {
      if (readied) return;
      readied = true;
      send({ t: "ready" });
      restore();
    },
    /** Marks the Page as holding unsaved work (`true`, the default) or not. */
    dirty(d?: unknown) {
      setDirty(d === undefined ? true : !!d);
    },
    /** What the Page held is saved: a reload is safe again. */
    saved() {
      setDirty(false);
    },
    call: (tool: string, args?: Record<string, unknown>) => call("call", [tool, args ?? {}]),
    data: freeze({
      list: (collection: string, opts?: unknown) => call("data.list", [collection, opts ?? {}]),
      // `subscribe(collection, cb)` too: no query is the empty one.
      subscribe: (collection: string, query: unknown, cb?: unknown) =>
        typeof query === "function" ? follow("data", [collection, {}], query) : follow("data", [collection, query ?? {}], cb),
    }),
    files: freeze({
      list: (node: string, path: string) => call("files.list", [node, path]),
      read: (node: string, path: string) => call("files.read", [node, path]),
      pick: (opts?: unknown) => call("files.pick", [opts ?? {}]),
    }),
    actions: freeze({
      cached: (name: string) => call("actions.cached", [name]),
      run: (name: string, args?: unknown) => call("actions.run", [name, args ?? {}]),
      subscribe: (name: string, cb: unknown) => follow("actions", [name], cb),
    }),
    // `opts.scope`: `"page"` (the View's store, shared; the default) or `"member"` (the viewing member's own).
    store: freeze({
      get: (key: string, opts?: unknown) => call("store.get", opts === undefined ? [key] : [key, opts]),
      set: (key: string, value: unknown, opts?: unknown) => call("store.set", [key, value, opts ?? {}]),
      delete: (key: string, opts?: unknown) => call("store.delete", opts === undefined ? [key] : [key, opts]),
      // `subscribe(cb, opts?)`, or `subscribe(key, cb, opts?)` for one key's changes alone (a feed's refusal, which
      // names no key, still reaches it).
      subscribe: (a: unknown, b?: unknown, c?: unknown) => {
        if (typeof a === "string" && a.length > 0 && typeof b === "function") {
          const key = a;
          const cb = b as (v: unknown) => void;
          return follow("store", c === undefined ? [] : [c], (change: unknown) => {
            const o = change && typeof change === "object" ? (change as { key?: unknown; error?: unknown }) : null;
            if (o && (o.key === key || (o.key === undefined && o.error !== undefined))) cb(change);
          });
        }
        return follow("store", b === undefined ? [] : [b], a);
      },
    }),
    // The viewing member's own sign-ins: the host draws the sheet and keeps them on the hub. Answers are metadata alone.
    auth: freeze({
      status: (provider: unknown, opts?: unknown) => call("auth.status", opts === undefined ? [provider] : [provider, opts]),
      connect: (provider: unknown, opts?: unknown) => call("auth.connect", [provider, opts ?? {}]),
      disconnect: (provider: unknown, opts?: unknown) => call("auth.disconnect", opts === undefined ? [provider] : [provider, opts]),
      subscribe: (provider: unknown, opts: unknown, cb?: unknown) =>
        typeof opts === "function" ? follow("auth", [provider], opts) : follow("auth", opts === undefined ? [provider] : [provider, opts], cb),
    }),
    // Data Contracts (F2): a declared slot's rows, whatever fills it. A call never throws: `{ ok, data, rev }` or
    // `{ ok: false, code, retryAfterMs? }`. A feed hears `{ seq, kind }` alone.
    contract: freeze({
      call: (slot: unknown, op: unknown, input?: unknown, opts?: unknown) => {
        const a = [slot, op, input === undefined ? {} : input, opts === undefined ? {} : opts];
        let size = -1;
        try {
          const text = stringify(a[2]);
          size = typeof text === "string" ? text.length : -1;
        } catch {
          size = -1;
        }
        // Too large, or not JSON at all: never sent (the app holds it to the same 64 KiB as bytes).
        if (size < 0 || size > 65536) return Prom.resolve(freeze({ ok: false, code: "invalid" }));
        return call("contract.call", a).then(
          (v) => v,
          (e) => {
            const c = e && typeof e === "object" ? (e as { code?: unknown }).code : undefined;
            return freeze({ ok: false, code: c === "unknown_call" || c === "unsupported" ? "unsupported" : "invalid" });
          },
        );
      },
      subscribe: (slot: unknown, listener: unknown) => {
        if (typeof listener !== "function") throw new TypeErr("pill: contract.subscribe needs a callback");
        const each = listener as (ev: { seq: number; kind: string }) => void;
        // Delivered together, oldest first: each told on its own.
        return follow("contract", [slot], (batch: unknown) => {
          for (const ev of isArr(batch) ? batch : [batch]) {
            const o = ev && typeof ev === "object" ? (ev as { seq?: unknown; kind?: unknown }) : null;
            if (o) each(freeze({ seq: typeof o.seq === "number" ? o.seq : 0, kind: typeof o.kind === "string" ? o.kind : "reset" }));
          }
        });
      },
    }),
    export: freeze({ csv: (opts: unknown) => call("export.csv", [opts]) }),
    // The frame's origin is opaque, so `navigator.clipboard` always refuses: the host writes it. `true` once written.
    clipboard: freeze({ write: (text: unknown) => call("clipboard.write", [text]) }),
    route: freeze({
      get: () => call("route.get", []),
      set: (params: unknown) => call("route.set", [params]),
      subscribe: (cb: unknown) => follow("route", [], cb),
    }),
    open: (target: unknown) => call("open", [target]),
    menu: (items: unknown) => call("menu", [anchored(items)]),
    confirm: (opts: unknown) => call("confirm", [opts]),
    select: (opts: unknown) => call("select", [opts]),
    toast: (message: unknown, action?: unknown) => call("toast", action === undefined ? [String(message)] : [String(message), action]),
    badge: freeze({ set: (badge: unknown) => call("badge.set", [badge]), clear: () => call("badge.clear", []) }),
    discuss: (brief: unknown) => call("discuss", [brief]),
    charts: charts(false, cfg.words && cfg.words.charts),
    ui: ui3 ? freeze({ ...kit2, ...ui3(kit2, cfg.words && cfg.words.ui) }) : kit2,
    icons: freeze(keys(iconSet)),
  });
  define(win, "pill", { value: pill, writable: false, configurable: false, enumerable: true });
  icons(iconSet, win, iconBoxes);
  switches();
}

/** The bootstrap's source, for a `<script nonce>` that runs before anything of the Page. */
export function frameScript(cfg: BootConfig): string {
  return `"use strict";(${bootFrame.toString()})(${inScript(cfg)}, ${makeCharts.toString()}, ${makeUi.toString()}, ${defineIcons.toString()}, ${inScript(ICONS)}, ${inScript(ICON_BOXES)}, ${tendSwitches.toString()}, ${(cfg.view ?? 3) >= 3 ? makeUi3.toString() : "null"});`;
}
