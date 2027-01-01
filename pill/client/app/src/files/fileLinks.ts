// What a reply says about files, read with no page and no line: a link to a file and what it points at, words written
// as code that are a path, the kind of file a name is, and a harness's directive for a page it made.

/** Where a link to a file points, in what the renderer keeps: the app's own address, never a page's. */
export const FILE_HASH = "#pill-file:";

/** The hub's own mark after a kept picture's words on a chip (`shot.png (att_…)`, `Q3 (was_…)`): never its name. */
const CHIP_SUFFIX = /\s*\((?:att|was)_[0-7][0-9A-HJKMNP-TV-Z]{25}\)\s*$/;

/** A picture's words without the hub's mark after them: `shot.png (att_…)` is `shot.png`. */
export const withoutChipSuffix = (t: string): string => t.replace(CHIP_SUFFIX, "").trim();

/** A link's address that names a file, not a page: no scheme (or `file:`), not a fragment, not another host. */
export function isFileHref(url: string): boolean {
  const u = url.trim();
  if (!u || u.startsWith("#") || u.startsWith("//")) return false;
  if (/^file:/i.test(u)) return true;
  // A Windows drive (`C:\`) is a path; any other `name:` is a scheme.
  if (/^[a-z][a-z0-9+.-]*:/i.test(u) && !/^[a-z]:[\\/]/i.test(u)) return false;
  return true;
}

/** The path a file link names, without `file://` and with its escapes read. */
export function pathOfHref(url: string): string {
  let u = url.trim().replace(/^file:\/\//i, "");
  try {
    u = decodeURIComponent(u);
  } catch {
    // Kept as written.
  }
  return u;
}

/** Escapes read, or `null` when they are broken. */
function unescaped(s: string): string | null {
  try {
    return decodeURIComponent(s);
  } catch {
    return null;
  }
}

/** A node's id as the record writes it (`nod_` and a ULID). */
const NODE_ID = /^nod_[0-7][0-9A-HJKMNP-TV-Z]{25}$/;

/** A file on a node and its path: what a file link names. `node` null: the thread's own machine. */
export interface FileTarget {
  path: string;
  node: string | null;
}

/**
 * A link the hub wrote for a file on a node (docs/record.md): `pill-file://<node>/<percent-encoded path>`, the node
 * empty for the thread's own machine and the path keeping its own leading `/` (`pill-file:////src/app.ts`).
 */
function pillFile(url: string): FileTarget | null {
  const m = /^pill-file:\/\/([^/]*)\/(.+)$/i.exec(url.trim());
  if (!m || (m[1] && !NODE_ID.test(m[1]))) return null;
  const path = unescaped(m[2]!);
  return path && !/[\u0000-\u001f\u007f]/.test(path) ? { path, node: m[1] || null } : null;
}

/** A link's address the hub wrote for a file on a node (`pill-file://`). */
export function isPillFileHref(url: string): boolean {
  return pillFile(url) !== null;
}

/**
 * The renderer's address for a file link: the app's own fragment, so a tap never leaves the app. A file on a named
 * node reads `#pill-file://<node>/<path>`, each part escaped: an escaped path never starts with `//`, so the two
 * never read as each other, and both start with `FILE_HASH`.
 */
export function fileHref(url: string): string {
  const on = pillFile(url);
  if (on) return `${FILE_HASH}//${encodeURIComponent(on.node ?? "")}/${encodeURIComponent(on.path)}`;
  return FILE_HASH + encodeURIComponent(pathOfHref(url));
}

/** What a file link's fragment (`fileHref`) names: its path, and the node when it names one. */
export function parseFileHash(href: string): FileTarget | null {
  if (!href.startsWith(FILE_HASH)) return null;
  const rest = href.slice(FILE_HASH.length);
  const m = /^\/\/([^/]*)\/(.*)$/.exec(rest);
  const node = m ? unescaped(m[1]!) : "";
  const path = unescaped(m ? m[2]! : rest);
  if (!path || node === null || (node && !NODE_ID.test(node))) return null;
  return { path, node: node || null };
}

/** Words written as code that are a file's path: a name with an extension, maybe in folders, nothing else. */
export function looksLikePath(text: string): boolean {
  const t = text.trim();
  if (!t || t.length > 300 || /\s/.test(t)) return false;
  return /^(~\/|\/|\.{1,2}\/)?([\w@.+-]+\/)*[\w@+-][\w@.+-]*\.[A-Za-z0-9]{1,8}$/.test(t) && !/^\d+(\.\d+)+$/.test(t);
}

export const nameOf = (path: string) => path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
export const extOf = (path: string) => {
  const n = nameOf(path);
  return n.includes(".") ? n.split(".").pop()!.toLowerCase() : "";
};

export const PICTURE: Record<string, string> = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp", svg: "image/svg+xml", avif: "image/avif" };
export const MEDIA: Record<string, { kind: "video" | "pdf" | "audio"; mime: string }> = {
  mp4: { kind: "video", mime: "video/mp4" },
  m4v: { kind: "video", mime: "video/mp4" },
  webm: { kind: "video", mime: "video/webm" },
  mov: { kind: "video", mime: "video/quicktime" },
  pdf: { kind: "pdf", mime: "application/pdf" },
  // Recordings, typed so every browser plays them (Safari refuses an untyped one).
  mp3: { kind: "audio", mime: "audio/mpeg" },
  m4a: { kind: "audio", mime: "audio/mp4" },
  wav: { kind: "audio", mime: "audio/wav" },
  ogg: { kind: "audio", mime: "audio/ogg" },
  oga: { kind: "audio", mime: "audio/ogg" },
  opus: { kind: "audio", mime: "audio/ogg" },
  aac: { kind: "audio", mime: "audio/aac" },
  flac: { kind: "audio", mime: "audio/flac" },
  weba: { kind: "audio", mime: "audio/webm" },
};
const HTML = new Set(["html", "htm"]);
/** Files no browser draws and that are never text: a phone's HEIC photo, a camera's TIFF or raw. Downloaded, never read as words. */
export const BINARY = new Set(["heic", "heif", "tif", "tiff", "dng"]);
/** A phone's photo only WebKit draws (`mayDrawHeic`); elsewhere its JPEG preview stands in (`previewsBeside`). */
export const HEIF: Record<string, string> = { heic: "image/heic", heif: "image/heif" };

/** What `table` itself has under `key`: never what every object inherits, as a file named `foo.constructor` or `foo.__proto__` would read. */
export const entryOf = <T>(table: Readonly<Record<string, T>>, key: string): T | undefined => (Object.hasOwn(table, key) ? table[key] : undefined);

/** The most bytes a name the hub or a node keeps a file under has (`safe_name` in `pill-files`). */
const NAME_MOST = 120;
const bytesOf = (text: string) => new TextEncoder().encode(text).length;

/** `name` cut as `safe_name` cuts a name past `NAME_MOST` bytes: its extension (up to 16 bytes) kept, its stem cut. */
export function capName(name: string): string {
  if (bytesOf(name) <= NAME_MOST) return name;
  const dot = name.lastIndexOf(".");
  const ext = dot > 0 && bytesOf(name.slice(dot)) <= 16 ? name.slice(dot) : "";
  const room = NAME_MOST - bytesOf(ext);
  let stem = "";
  for (const ch of ext ? name.slice(0, dot) : name) {
    if (bytesOf(stem + ch) > room) break;
    stem += ch;
  }
  stem = stem.replace(/[. ]+$/, "");
  return `${stem || "file"}${ext}`;
}

/**
 * Where a HEIC copied onto a thread's machine (`.pill/attachments/<id>/<name>`) has its JPEG preview beside it: one made
 * there or the hub's, each named `<stem>-preview.jpg`, cut as a kept name is.
 */
export function previewsBeside(path: string): string[] {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  const dir = path.slice(0, cut + 1);
  const name = path.slice(cut + 1);
  const dot = name.lastIndexOf(".");
  const stem = dot > 0 ? name.slice(0, dot) : name;
  return [`${dir}${capName(`${stem}-preview.jpg`)}`];
}

/**
 * Whether this browser may draw a HEIC itself: WebKit's (Safari 17 on, every browser on an iPhone or iPad, the app's own
 * web view), never Chrome's, Edge's or Firefox's. Whether it does is still tried on the photo (`draws`).
 */
export function mayDrawHeic(ua: string = globalThis.navigator?.userAgent ?? ""): boolean {
  return /AppleWebKit\//.test(ua) && !/(Chrome|Chromium|Edg|OPR|Firefox)\//.test(ua);
}

export type Kind = "picture" | "pdf" | "video" | "audio" | "html" | "binary" | "text";
export function kindOf(path: string): Kind {
  const e = extOf(path);
  if (entryOf(PICTURE, e)) return "picture";
  const media = entryOf(MEDIA, e);
  if (media) return media.kind;
  if (HTML.has(e)) return "html";
  if (BINARY.has(e)) return "binary";
  return "text";
}

/** What a file may be shown as when its name has no ending: a picture, a clip, a recording or a PDF. */
export type MediaAs = "image" | "video" | "audio" | "pdf";

/**
 * The type a file is said to be (an ask's `media_type`), when it is one this app shows in place and may type a file as:
 * a recording, a clip, a picture that is no SVG (an SVG is drawn only when its name says so), or a PDF. Its essence,
 * lower case, without parameters; null for any other (`text/html` above all: never typed so here).
 */
export function safeMediaType(said: string | null | undefined): { media: MediaAs; mime: string } | null {
  const t = (said ?? "").toLowerCase().split(";")[0]!.trim();
  const m = /^([a-z]+)\/([a-z0-9][a-z0-9!#$&^_.+-]{0,126})$/.exec(t);
  if (!m) return null;
  if (m[1] === "audio") return { media: "audio", mime: t };
  if (m[1] === "video") return { media: "video", mime: t };
  if (m[1] === "image" && t !== "image/svg+xml") return { media: "image", mime: t };
  if (t === "application/pdf") return { media: "pdf", mime: t };
  return null;
}

/**
 * A Codex Visualize directive left in a reply (`U+E200 visualize U+E202 {"path": …, "mode": "wide"} U+E201`), from
 * before Codex's plugin was turned off for pill or from a harness that still writes one. Read so its page is shown in
 * the app's own view and the private-use characters never reach the screen.
 */
export interface Directive {
  kind: string;
  path: string | null;
  wide: boolean;
}

const OPEN = "\uE200";
const MID = "\uE202";
const CLOSE = "\uE201";
const DIRECTIVE = /\uE200([A-Za-z0-9_-]{1,40})\uE202([^\uE200\uE201]*)\uE201/g;

/** A reply's text in pieces: its words, and each directive in it. A broken one is dropped, never shown. */
export function directives(text: string): Array<{ text: string } | { directive: Directive }> {
  if (!text.includes(OPEN) && !text.includes(CLOSE) && !text.includes(MID)) return [{ text }];
  const out: Array<{ text: string } | { directive: Directive }> = [];
  let at = 0;
  for (const m of text.matchAll(DIRECTIVE)) {
    if (m.index! > at) out.push({ text: text.slice(at, m.index) });
    let body: unknown = null;
    try {
      body = JSON.parse(m[2]!);
    } catch {
      body = null;
    }
    const b = (body && typeof body === "object" ? body : {}) as Record<string, unknown>;
    const path = typeof b.path === "string" && b.path.trim() ? b.path.trim() : null;
    out.push({ directive: { kind: m[1]!, path, wide: b.mode === "wide" } });
    at = m.index! + m[0].length;
  }
  if (at < text.length) out.push({ text: text.slice(at) });
  // What is left of a directive cut short, or one still streaming: its marks and its name never show.
  return out
    .map((p) => ("text" in p ? { text: p.text.replace(/\uE200[^\uE200\uE201]*(\uE201|$)/g, "").replace(/[\uE200\uE201\uE202]/g, "") } : p))
    .filter((p) => !("text" in p) || p.text.length > 0);
}

// ------------------------------------------------------------------ a link to a file goes to Files (2.5)

/**
 * A file link's path made absolute: as written when it is absolute (`/…`, `~/…`, a Windows drive), else under the
 * folder the thread works in (`folder`), `.` and `..` read. Null when it is relative and no folder is known. A folder
 * that is itself relative (`sub`, where a command `cd sub` with no folder of its own) is climbed out of as a relative
 * path is (`sub` and `../a.ts` is `a.ts`, `..` and `a.ts` is `../a.ts`); a root or a drive (`/`, `\\server\share`,
 * `C:`) never is. Above the home folder (`~/..`) is a folder not known here: null.
 */
export function absoluteIn(folder: string | null | undefined, path: string): string | null {
  const p = path.trim();
  if (!p) return null;
  if (/^(\/|~(\/|$)|[a-z]:[\\/])/i.test(p)) return p;
  if (!folder) return null;
  const base = folder.replace(/[\\/]+$/, "");
  const rooted = base === "" || /^([\\/]|~(\/|$)|[a-z]:([\\/]|$))/i.test(base);
  const out: string[] = [];
  for (const part of `${base}/${p}`.split("/")) {
    if (part === "." || (part === "" && out.length > 0)) continue;
    if (part === "..") {
      if (rooted && out.length === 1 && out[0] === "~") return null;
      if (rooted ? out.length > 1 : out.length > 0 && out[out.length - 1] !== "..") out.pop();
      else if (!rooted) out.push("..");
      continue;
    }
    out.push(part);
  }
  return out.join("/") || (rooted ? "/" : ".");
}

/** The Files address of a file on a machine (`#/files/<machine>/<path>`), as the app's router writes it. */
export function filesHashOf(node: string, path: string): string {
  return `#/files/${encodeURIComponent(node)}/${encodeURIComponent(path)}`;
}

/** A view's id from a path: what `readView` takes (letters, digits, `_`, `-`, `.`), the same for the same file. */
export function viewIdOf(path: string): string {
  let h = 0;
  for (let i = 0; i < path.length; i++) h = (Math.imul(h, 31) + path.charCodeAt(i)) | 0;
  const base = nameOf(path).replace(/[^A-Za-z0-9_.-]+/g, "-").slice(0, 60) || "page";
  return `file-${base}-${(h >>> 0).toString(36)}`;
}
