// The safety rules the adapters draw by, in one place the tests read: untrusted HTML only in the app's one interactive
// frame (`viz/HtmlView`: scripts alone, an origin of its own, nothing loaded from anywhere), SVG only ever as a picture from a `data:`
// address (the app's own rule, `md/imageRef`: never `blob:`, whose origin is the app's), Mermaid only at
// `securityLevel: "stricter"`, a 3D view only where WebGL starts, and every read bounded by what the main thread can
// carry. Pure, no page.

import { SVG, SVG_MOST, sniff } from "../../md/imageRef";
import { TooLarge } from "../library/bounds";
import { inflated } from "../library/inflate";

export { SVG, SVG_MOST };

/**
 * What runs first in a web page shown from a file, before any of its own script. Such a page was written for a browser
 * and knows nothing of the app, and the frame it runs in (`viz/HtmlView`, `sandbox="allow-scripts"`, an opaque origin)
 * takes from it what a browser gives, each of which would leave it blank, unreadable or dead:
 *
 * - `localStorage`, `sessionStorage` and `document.cookie` throw there, so a page that reads its state in its first line
 *   stops at it. Each is stood in for, in the frame's memory: nothing is kept, and nothing of the app's is reached.
 * - A form's `submit` is never said (`allow-forms` is not given, and is not here either). The press, or Enter, says it to
 *   the page's own listener; the form itself is never sent anywhere. One that closes its dialog (`method="dialog"`)
 *   closes it.
 * - A link to another page takes the frame there, and the view closes for it (`viz/view.ts`, `leave`). One press on an
 *   ordinary link does nothing instead; a link within the page (`#pricing`) works, and so does one the page's own script
 *   answers. A page that sends itself elsewhere by script is still closed.
 * - The view's own first style is for a view an agent wrote for the app (its ink, its 14px, no margin, and stronger than
 *   a page's own `html {}` rule). It is taken out for the browser's own defaults, on the ground of the theme it is seen
 *   in. The ground stands on `body`, where a page's own rule always beats it, and is let go of while the page grounds
 *   its `html` instead. The scrollbar is thin, its track `Canvas`: the theme's own white or black, as in a browser, not
 *   the page's colour (beside a cream page it is a white strip). A clear track would show the app's ground through it,
 *   dark beside a light page.
 *
 * It opens nothing: every line works inside the frame, on the page's own window, and nothing here is a wall. The walls are
 * the frame's origin (no reach into the app, its storage, its cookies or the hub) and its policy (nothing fetched, loaded
 * or sent). One way out is not the policy's to close: WebRTC, which `connect-src` does not cover. The host page's
 * `Connection-Allowlist: ()` closes it in Chrome and Edge; Safari, the Apple apps' web views and Firefox have no such
 * header, so there a page may still reach a server of its own with what is in it or typed in it, never with the app's.
 */
const PAGE_START = `(() => {
  const me = document.currentScript;
  if (me) me.remove();
  const root = document.documentElement;
  const base = document.querySelector("style");
  const mode = root.dataset.mode === "dark" ? "dark" : "light";
  const lay = (own) => { if (base) base.textContent = ":where(html){color-scheme:" + mode + ";scrollbar-width:thin;scrollbar-color:" + (mode === "dark" ? "rgba(244,244,241,.22)" : "rgba(18,19,17,.22)") + " Canvas}" + (own ? "" : ":where(body){background:Canvas}"); };
  const ground = () => { const s = getComputedStyle(root); lay(s.backgroundImage !== "none" || !/^(transparent|rgba\\(0, 0, 0, 0\\))$/.test(s.backgroundColor)); };
  lay(false);
  addEventListener("DOMContentLoaded", ground);
  addEventListener("load", ground);
  new MutationObserver(ground).observe(root, { attributes: true });
  const store = () => {
    const kept = new Map();
    const api = {
      getItem: (k) => (kept.has(String(k)) ? kept.get(String(k)) : null),
      setItem: (k, v) => void kept.set(String(k), String(v)),
      removeItem: (k) => void kept.delete(String(k)),
      clear: () => kept.clear(),
      key: (i) => [...kept.keys()][i] ?? null,
      get length() { return kept.size; },
    };
    return new Proxy(api, {
      get: (t, k) => (k in t ? t[k] : kept.get(k)),
      set: (t, k, v) => (kept.set(String(k), String(v)), true),
      has: (t, k) => k in t || kept.has(k),
      deleteProperty: (t, k) => (kept.delete(String(k)), true),
      ownKeys: () => [...kept.keys()],
      getOwnPropertyDescriptor: (t, k) => (kept.has(k) ? { value: kept.get(k), writable: true, enumerable: true, configurable: true } : undefined),
    });
  };
  for (const name of ["localStorage", "sessionStorage"]) {
    try { void window[name]; } catch { Object.defineProperty(window, name, { value: store(), configurable: true }); }
  }
  try { void document.cookie; } catch { Object.defineProperty(document, "cookie", { get: () => "", set: () => {}, configurable: true }); }
  const submit = (form, by) => {
    if (!form.hasAttribute("novalidate") && !(by && by.formNoValidate) && !HTMLFormElement.prototype.reportValidity.call(form)) return;
    const goes = form.dispatchEvent(new SubmitEvent("submit", { bubbles: true, cancelable: true, submitter: by || null }));
    const how = (by && by.getAttribute("formmethod")) || form.getAttribute("method") || "";
    const box = goes && how.toLowerCase() === "dialog" ? form.closest("dialog") : null;
    if (box) by && by.hasAttribute("value") ? box.close(by.value) : box.close();
  };
  const SENDS = "button:not([type=button i],[type=reset i]),input[type=submit i],input[type=image i]";
  addEventListener("click", (e) => {
    const link = e.defaultPrevented ? null : e.composedPath().find((n) => n instanceof Element && /^(a|area)$/i.test(n.localName) && (n.hasAttribute("href") || n.hasAttribute("xlink:href")));
    if (link && !/^\\s*(#|javascript:)/i.test(link.getAttribute("href") ?? link.getAttribute("xlink:href"))) return e.preventDefault();
    const by = !e.defaultPrevented && e.target instanceof Element ? e.target.closest(SENDS) : null;
    if (!by || by.disabled || !by.form) return;
    e.preventDefault();
    submit(by.form, by);
  });
  addEventListener("keydown", (e) => {
    const at = e.target;
    if (e.key !== "Enter" || e.defaultPrevented || e.isComposing || e.keyCode === 229 || !(at instanceof HTMLInputElement) || !at.form || at.matches("[type=button i],[type=reset i],[type=submit i],[type=image i]")) return;
    if (![...at.form.elements].some((x) => x.matches(SENDS))) submit(at.form, null);
  });
  HTMLFormElement.prototype.requestSubmit = function (by) { submit(this, by); };
})();`;

/** A page's own doctype, taken off: the one written before it is the document's. */
const DOCTYPE = /^\s*<!doctype\b[^>]*>/i;

/**
 * A web page read from a file, as `viz/HtmlView` is handed it: one whole document, `PAGE_START` first and the page after
 * it as written. The view puts its policy and its bridge before all of it (`viz/view.ts` `viewPage`, `POLICY`), and the
 * parser folds the page's own `<html>` and `<head>` into the open head they stand in. So the policy never waits on
 * finding a `<head>` in the page's own words (one in a comment or a string would do), and no doctype is written twice.
 */
export function previewDoc(html: string): string {
  return `<!doctype html><script>${PAGE_START}</script>${html.replace(DOCTYPE, "")}`;
}

/**
 * A module script's `import` or `export … from`, whatever it names: an address, a path, or a bare name (`"react"`),
 * which nothing in the frame resolves. Read in `codeOf` the script, where a statement starts, so `Array.from("a")` is not
 * one, and only with `from` (or nothing) right before the name, so a key `import: "Import CSV"` is not either. A clause
 * ends at the next `import` or `export`, so many never closed are read once, not once each, and at 20,000 characters:
 * each one read takes room on the engine's stack, and a clause of millions would throw.
 */
const IMPORTS = /(?:^|[;}\n\r\u2028\u2029])[^\S\n\r\u2028\u2029]*(?:import\b\s*|(?:import\b|export\s*[*{])(?:(?!\b(?:im|ex)port\b)[^"';=/]){0,20000}\bfrom\s*)["']/;
/** The same asked for as it runs: `import("react")`, its name in any quotes (`codeOf` writes them all as `""`). */
const IMPORT_CALL = /(?<![.\w$#])import\s*\(\s*"/;
/**
 * What stands before a `/` that opens a regular expression; after anything else, it divides. `+` and `-` are here, `++` and
 * `--` are not (`n++ / 2`), nor is `of`: minified code has variables of that name (`of/2`). A `.` is not, a spread's `...` is.
 * A property named by one of the words here is not that keyword (`o.default / 2`, `this.#default / 2`).
 */
const BEFORE_REGEX = /(?:^|[(,=:[!&|?{;>~^%*<]|(?<!\+)\+|(?<!-)-|\.{3}|(?<![.\w$#])(?:return|default|typeof|case|in|do|else|void|delete|throw|yield|await))$/;
/** What ends a line of a script, and so a `//` comment. */
const LINE_END = /[\n\r\u2028\u2029]/g;

/**
 * Where the string or regular expression that `mark` opened before `at` ends: past its own `mark`, or with its line. U+2028
 * and U+2029 end a regular expression's line, but may stand in a string.
 */
function literalEnd(js: string, at: number, mark: string): number {
  let set = false; // In a regular expression's `[…]`, where a `/` is only itself.
  for (let i = at; i < js.length; i++) {
    const c = js[i]!;
    if (c === "\\") i += js.startsWith("\r\n", i + 1) ? 2 : 1;
    else if (c === "\n" || c === "\r" || (mark === "/" && (c === "\u2028" || c === "\u2029"))) return i;
    else if (c === mark && !set) return i + 1;
    else if (mark === "/" && (c === "[" || c === "]")) set = c === "[";
  }
  return js.length;
}

/** Where a template's text, read from `at`, stops: past its closing backtick, or past the `${` of code within it. */
function templateEnd(js: string, at: number): number {
  for (let i = at; i < js.length; i++) {
    const c = js[i]!;
    if (c === "\\") i++;
    else if (c === "`") return i + 1;
    else if (c === "$" && js[i + 1] === "{") return i + 2;
  }
  return js.length;
}

/**
 * A script's code alone, for `IMPORTS` and `IMPORT_CALL` to read: its comments taken out, and each string, template and
 * regular expression written `""`. So an import with a comment among its names is seen whole, and the words of one in a
 * comment, a JSDoc type or a string are not taken for one. Read once, end to end. Not a parser: a regular expression right
 * after a `)`, a `}` or a loop's `of` is read as a division, and what is in it as code. A quote or backtick in it then opens
 * a string that is not there, and a sign, a keyword or an escaped `/` before its closing `/` (`/\d+/`, `/do/`, `/\//`) a
 * regular expression or a comment: an import after it can be missed, or words in a string taken for one.
 */
function codeOf(js: string): string {
  const marks = /\/[/*]?|["'`{}]/g;
  const out: string[] = [];
  const holes: number[] = []; // For each template whose `${…}` is being read, the braces open in it.
  let from = 0;
  let before = "";
  for (let m = marks.exec(js); m; m = marks.exec(js)) {
    const mark = m[0];
    const near = js.slice(Math.max(from, m.index - 64), m.index).trimEnd();
    if (near) before = near;
    let end = marks.lastIndex;
    let as = '""';
    if (mark === "//" || mark === "/*") {
      LINE_END.lastIndex = end;
      const shut = mark === "//" ? (LINE_END.exec(js)?.index ?? -1) : js.indexOf("*/", end);
      end = shut < 0 ? js.length : mark === "//" ? shut : shut + 2;
      as = "\n";
    } else if (mark === "{") {
      if (holes.length) holes[holes.length - 1]!++;
      continue;
    } else if (mark === "`" || mark === "}") {
      if (mark === "}" && (!holes.length || holes[holes.length - 1]!-- > 0)) continue;
      if (mark === "}") holes.pop();
      end = templateEnd(js, end);
      if (js[end - 1] === "{") holes.push(0);
      before = js[end - 1] === "{" ? "{" : '"';
    } else {
      if (mark === "/" && !BEFORE_REGEX.test(before)) continue;
      end = literalEnd(js, end, mark);
      before = '"';
    }
    out.push(js.slice(from, m.index), as);
    from = marks.lastIndex = end;
  }
  out.push(js.slice(from));
  return out.join("");
}

/** Where a tag begun before `at` ends (its `>`, never one inside a quoted value); -1 when it never does. */
function tagEnd(html: string, at: number): number {
  let quote = "";
  for (let i = at; i < html.length; i++) {
    const c = html[i]!;
    if (quote) quote = c === quote ? "" : quote;
    else if (c === '"' || c === "'") quote = c;
    else if (c === ">") return i;
  }
  return -1;
}

/**
 * Whether a page asks for a script that is not in it: `<script src>`, an import map, or a module that imports anything
 * (an address, a path or a bare name). None loads in the frame, so a page drawn by one (a dev server's `index.html`,
 * one built on a CDN's library) stays blank, and the surface says why. Only what the reader is told hangs on it, never
 * what may run. The page is read end to end in one pass, so none is slow to read however it is written.
 */
export function linksScripts(html: string): boolean {
  const next = /<!--|<script(?=[\s/>])/gi;
  const close = /<\/script/gi;
  for (let m = next.exec(html); m; m = next.exec(html)) {
    if (m[0] === "<!--") {
      const end = html.indexOf("-->", next.lastIndex);
      if (end < 0) return false;
      next.lastIndex = end + 3;
      continue;
    }
    const end = tagEnd(html, next.lastIndex);
    if (end < 0) return false;
    const tag = html.slice(next.lastIndex, end);
    if (/(?:^|[\s/"'])src\s*=/i.test(tag)) return true;
    const type = /(?:^|[\s/"'])type\s*=\s*(?:["']\s*)?(module|importmap)\b/i.exec(tag)?.[1]?.toLowerCase();
    if (type === "importmap") return true;
    close.lastIndex = end;
    const shut = close.exec(html)?.index ?? html.length;
    if (type === "module") {
      const code = codeOf(html.slice(end + 1, shut));
      if (IMPORTS.test(code) || IMPORT_CALL.test(code)) return true;
    }
    next.lastIndex = shut;
  }
  return false;
}

/**
 * Mermaid's settings: its strictest, so no link but a relative one and no picture in a label. The adapters draw
 * diagrams through the app's sandboxed diagram frame (`wiki/Mermaid.tsx`), which sets these same values and locks the
 * ones a diagram's own front matter could change.
 */
export const MERMAID_CONFIG = Object.freeze({ securityLevel: "stricter", startOnLoad: false, imageLabels: false } as const);

/** The MIME type a picture's bytes are shown as. SVG is always `image/svg+xml`, so `<img>` draws it script-free. */
export function imageMime(ext: string, mime: string): string {
  const e = ext.toLowerCase();
  if (e === "svg" || e === "svgz") return SVG;
  const m = mime.toLowerCase();
  if (m.startsWith("image/")) return m;
  const by: Record<string, string> = {
    png: "image/png",
    jpg: "image/jpeg",
    jpeg: "image/jpeg",
    webp: "image/webp",
    gif: "image/gif",
    avif: "image/avif",
    bmp: "image/bmp",
    ico: "image/x-icon",
  };
  return by[e] ?? "application/octet-stream";
}

/**
 * How a picture is shown: always as an `<img>` source, never as markup. A raster image streams straight from its own
 * address. An SVG is read whole, of any size (an `.svgz` un-gzipped within `svgzMost`), told to be an SVG by its own
 * bytes, and shown from a `data:` address (`md/imageRef` `fileUrl`), never a `blob:` one.
 */
export type ImagePlan = { via: "url" } | { via: "data"; gz: boolean };
export function imagePlan(ext: string, mime: string): ImagePlan {
  if (imageMime(ext, mime) !== SVG) return { via: "url" };
  return { via: "data", gz: ext.toLowerCase() === "svgz" || mime.toLowerCase().includes("gzip") };
}

/** Whether bytes are an SVG drawing, told by the bytes themselves (`md/imageRef` `sniff`), never by a name. */
export const isSvgBytes = (bytes: Uint8Array): boolean => sniff(bytes) === SVG;

/** Whether bytes are gzipped (`1f 8b`). */
export const isGzip = (bytes: Uint8Array): boolean => bytes[0] === 0x1f && bytes[1] === 0x8b;

/** An `.svgz` this large or less, un-gzipped, opens whatever it was squeezed from. */
export const SVGZ_ANY = 64 << 20;
/** Past `SVGZ_ANY`, how many times its own size an `.svgz` may open to: drawings squeeze to a tenth or so, a gzip bomb to a thousandth. */
export const SVGZ_RATIO = 100;
/** However large it is squeezed, no more than this: its base64 address stays well inside the longest text a browser holds (2^29 characters). */
export const SVGZ_CEILING = 256 << 20;

/** The most bytes an `.svgz` of `size` bytes may open to: a large drawing always fits, a gzip bomb never fills memory. */
export const svgzMost = (size: number): number => Math.min(SVGZ_CEILING, Math.max(SVGZ_ANY, size * SVGZ_RATIO));

/** Gzipped bytes that open to more than was asked for: nothing past that is kept. */
export class OpensPast extends Error {
  constructor() {
    super("It opens to more than it should");
  }
}

/**
 * Gzipped bytes un-gzipped, stopping (and failing, `OpensPast`) once more than `most` bytes come out. Handed to the browser
 * a few KB at a time (`library/inflate.ts`): what it is handed it unpacks whole, before any of it can be counted.
 */
export async function gunzipBounded(bytes: Uint8Array, most: number): Promise<Uint8Array> {
  try {
    return await inflated(bytes, "gzip", most);
  } catch (e) {
    throw e instanceof TooLarge ? new OpensPast() : e;
  }
}

/**
 * An SVG file's own bytes: an `.svgz` (or any gzipped SVG) un-gzipped within `svgzMost`, and in a card's glimpse (`card`)
 * to no more than a card reads (`CARD_MOST`), however small it is squeezed. Null for a card's past that: it says what the
 * file is and how large. Anything else past its bound fails (`OpensPast`). `limit`: a lower bound its host sets (a file of
 * an archive, which opens to no more than any other there).
 */
export async function svgBytes(bytes: Uint8Array, card: boolean, limit = Infinity): Promise<Uint8Array | null> {
  if (!isGzip(bytes)) return bytes;
  const most = Math.min(limit, svgzMost(bytes.byteLength));
  try {
    return await gunzipBounded(bytes, card ? Math.min(CARD_MOST, most) : most);
  } catch (e) {
    if (card && e instanceof OpensPast) return null;
    throw e;
  }
}

/** An embedded buffer past the bound its reader set: never words for the screen. */
const PAST_BOUND = "Past its bound";

/**
 * A `data:` address's bytes, decoded here (base64 or percent-encoded), at most `most` of them. A 3D model's embedded
 * buffers are read this way rather than fetched: the app's `connect-src` allows neither `data:` nor `blob:`.
 */
export function decodeDataUri(uri: string, most: number): Uint8Array {
  const comma = uri.indexOf(",");
  if (!uri.startsWith("data:") || comma < 0) throw new Error("Not a data: address");
  const head = uri.slice(5, comma);
  const body = uri.slice(comma + 1);
  if (/;base64$/i.test(head)) {
    // Base64 is 4 characters for 3 bytes: refused before decoding when it could be larger than `most`.
    if (Math.floor((body.length * 3) / 4) > most + 3) throw new Error(PAST_BOUND);
    const bin = atob(body.replace(/\s+/g, ""));
    if (bin.length > most) throw new Error(PAST_BOUND);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }
  const out = new TextEncoder().encode(decodeURIComponent(body));
  if (out.byteLength > most) throw new Error(PAST_BOUND);
  return out;
}

/** Something that can make a canvas, for WebGL detection (a page's `document`, or a test's stand-in). */
export interface CanvasMaker {
  createElement(tag: "canvas"): { getContext(kind: string, opts?: unknown): unknown };
}

/** Whether WebGL starts here: a WebGL 2 (or 1) context can be made. Never throws. */
export function webglAvailable(doc: CanvasMaker | null | undefined): boolean {
  if (!doc) return false;
  try {
    const c = doc.createElement("canvas");
    const gl = (c.getContext("webgl2") ?? c.getContext("webgl")) as { getExtension?: (n: string) => { loseContext?: () => void } | null } | null;
    if (!gl) return false;
    // The probe's own context is let go at once: browsers cap how many live at a time.
    gl.getExtension?.("WEBGL_lose_context")?.loseContext?.();
    return true;
  } catch {
    return false;
  }
}

export type Model3dState =
  | { s: "nowebgl" }
  | { s: "unsupported" }
  | { s: "load"; format: "glb" | "gltf" | "stl" | "obj" | "ply" };

const MESH = new Set(["glb", "gltf", "stl", "obj", "ply"]);

/**
 * What a 3D view does with a file: WebGL first (none, and it says so, never a blank canvas), then the loader by format.
 * CAD files never come here (`routing.ts`): the fallback card has them.
 */
export function model3dState(ext: string, webgl: boolean): Model3dState {
  if (!webgl) return { s: "nowebgl" };
  const e = ext.toLowerCase();
  if (MESH.has(e)) return { s: "load", format: e as "glb" | "gltf" | "stl" | "obj" | "ply" };
  return { s: "unsupported" };
}

/**
 * The most bytes a code file, a Markdown document, a diff or a page is read whole as text, to be edited and highlighted;
 * past it, its text is read a window at a time. Never a most for what is shown: a page or a document of any size is read
 * whole for its Preview.
 */
export const TEXT_MOST = 4 << 20;
/** Text past this many characters is shown plain: highlighting it whole would hold the main thread too long. */
export const HIGHLIGHT_MOST = 2 << 20;
/**
 * A Markdown document past this many characters opens on its Source (plain), its Preview drawn only when the reader asks
 * for it: drawing one that large whole holds the main thread too long to do unasked. An HTML page past it still opens on
 * its Preview (the browser's own parser draws it, and its size is mostly pictures written in it); its Source is plain.
 */
export const PREVIEW_MOST = 1 << 20;
/**
 * The most bytes a table (CSV, TSV, JSON Lines) is read whole, which is what lets it be edited; past it its first
 * `DATA_WINDOW` bytes are read, cut after a whole row, and drawn at once. A JSON document has no first rows to read
 * alone: it is read whole, of any size.
 */
export const DATA_WHOLE_MOST = 32 << 20;
/** How much of a table past `DATA_WHOLE_MOST` is read and drawn (the cell cap, `tabular.ts` `CELLS_MOST`, still holds). */
export const DATA_WINDOW = 8 << 20;
/**
 * A card's glimpse (`placement: "inline"`) reads no more than this of a file, as it is scrolled to by itself: past it, a
 * table's or a text's first window, else what the file is and how large, in a token each. Opened, any file is read whole.
 */
export const CARD_MOST = 8 << 20;
/** The most bytes an audio file is downloaded whole for its waveform. */
export const WAVEFORM_DECODE_MOST = 24 << 20;
/** The waveform is decoded at this rate: plenty for bars, a fraction of the PCM a 44.1 kHz decode makes. */
export const WAVEFORM_RATE = 8000;
/** The most PCM bytes a waveform decode may make (duration × rate × channels × 4). */
export const PCM_MOST = 32 << 20;
/** The most pixels a PDF page's canvas holds; past it the page is drawn smaller and scaled up by CSS (iOS caps ~16.7 MP). */
export const MAX_CANVAS_PIXELS = 12_000_000;

/**
 * Whether a recording's waveform may be decoded: its duration is known, and the PCM a decode at `WAVEFORM_RATE` makes
 * (counted for two channels, as the channel count is not known before decoding) stays within `PCM_MOST`.
 */
export function waveformFits(durationS: number, channels = 2): boolean {
  if (!Number.isFinite(durationS) || durationS <= 0) return false;
  return durationS * WAVEFORM_RATE * channels * 4 <= PCM_MOST;
}
