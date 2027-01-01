// A picture in an agent's words (`![alt](src)`), and whether the app may draw it. Only two kinds of source ever are:
// a file where the thread runs (a relative path, an absolute path, `file:///`), read through the hub with the thread
// (the folder it works in and the paths it may read: the hub holds that line, never this code), and an attachment the
// hub keeps (`pill-att://att_…`, or a bare `att_…`). Anything else (`http:`, `https:`, `//host`, `data:`, `blob:`,
// `javascript:`) is never an `<img>`: a remote picture can tell its owner who read it, so it is not fetched at all.
// A wiki (a project's, or a contact's) adds a third, its own pictures (`pill-wiki-asset://was_…`), read through the hub
// for that wiki alone (`wiki.asset_read`); a wiki page draws no other. Words with no thread (a deliverable, a notice, an
// ask's context) draw only what the hub keeps: an attachment, and a wiki's picture with the project it belongs to.
//
// The renderer is told only an inert fragment for an allowed source (`IMG_HASH`), and its `<img>` hook turns that into
// an empty placeholder (`IMG_HOST`) that `LocalImage` mounts into, so the renderer itself never draws an `<img>`.

import { PICTURE, entryOf, extOf, isFileHref, nameOf, pathOfHref, withoutChipSuffix } from "../files/fileLinks";

/** The fragment an allowed picture's source becomes in what the renderer keeps: never a page's address. */
export const IMG_HASH = "#pill-img:";
/** The placeholder a picture is drawn into: `data-limg` its source, `data-alt` its words. */
export const IMG_HOST = "span[data-limg]";

const ATT = /^att_[0-7][0-9A-HJKMNP-TV-Z]{25}$/;
/** A wiki asset's id (`pill_proto::WikiAssetId`): `was_` and a ULID, nothing more. */
export const WIKI_ASSET = /^was_[0-7][0-9A-HJKMNP-TV-Z]{25}$/;
/** How a page names a wiki asset (`pill_proto::wiki::WIKI_ASSET_SCHEME`). */
export const WIKI_ASSET_SCHEME = "pill-wiki-asset://";
/** The most bytes a wiki's SVG holds, and any other picture it keeps (`WIKI_ASSET_SVG_MOST`, `WIKI_ASSET_RASTER_MOST`). */
export const WIKI_SVG_MOST = 2 << 20;
export const WIKI_RASTER_MOST = 8 << 20;

export type ImageRef =
  /** A file the thread names: `picture` when its name says it is one, else it is only linked to. */
  | { kind: "file"; path: string; name: string; picture: boolean }
  /** An attachment the hub keeps, by its id. */
  | { kind: "att"; id: string; name: string }
  /** A picture a wiki keeps, by its id: read only with the wiki (project or contact) it belongs to. */
  | { kind: "wikiAsset"; asset: string };

/**
 * The wiki asset a source names, as `pill_proto::wiki::wiki_asset_of_uri` reads it: `pill-wiki-asset://was_…` (the
 * scheme in any case, a trailing `/` allowed) or a bare `was_…`. Null for anything else, its escapes never read.
 */
export function wikiAssetOf(src: string): string | null {
  const u = src.trim();
  const id = u.slice(0, WIKI_ASSET_SCHEME.length).toLowerCase() === WIKI_ASSET_SCHEME ? u.slice(WIKI_ASSET_SCHEME.length).replace(/\/$/, "") : u;
  return WIKI_ASSET.test(id) ? id : null;
}

const CONTROL = /[\u0000-\u001f\u007f]/;

/** Its escapes read; as written when they do not read. */
const unescaped = (s: string) => {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
};

/**
 * A source that names another machine, or anything but a file: a scheme other than this machine's `file:` (and a
 * Windows drive), or a network path (`//host`, `\\host`, `/\host`, any mix of slashes). Checked as written and with its
 * escapes read, so `ht%74ps://` and `%5C/host` are what they say.
 */
function elsewhere(s: string): boolean {
  const n = s.replace(/\\/g, "/");
  if (n.startsWith("//")) return true;
  if (/^file:/i.test(n)) return !/^file:\/\/(localhost)?\/(?!\/)/i.test(n);
  return /^[a-z][a-z0-9+.-]*:/i.test(n) && !/^[a-z]:\//i.test(n);
}

/** What a picture's source names, or null when it may not be drawn (anything remote, any other scheme). */
export function imageRef(src: string): ImageRef | null {
  const u = src.trim();
  if (!u || u.length > 2048 || CONTROL.test(u)) return null;
  const asset = wikiAssetOf(u);
  if (asset !== null) return { kind: "wikiAsset", asset };
  if (/^pill-wiki-asset:/i.test(u)) return null;
  const att = /^pill-att:\/\/([^/?#]+)\/?$/i.exec(u)?.[1] ?? (ATT.test(u) ? u : null);
  if (att !== null) return ATT.test(att) ? { kind: "att", id: att, name: att } : null;
  const read = unescaped(u);
  if (CONTROL.test(read) || elsewhere(u) || elsewhere(read) || !isFileHref(u)) return null;
  const path = pathOfHref(u.replace(/^file:\/\/localhost\//i, "file:///"));
  if (!path || CONTROL.test(path) || elsewhere(path)) return null;
  return { kind: "file", path, name: nameOf(path), picture: !!entryOf(PICTURE, extOf(path)) };
}

/**
 * Where words that may draw pictures are read, and so which pictures they may draw:
 * - `thread`: a reply, inside its thread: a file where the thread runs, or an attachment the hub keeps. A wiki's picture
 *   (an agent echoing the Markdown an upload answers) is dropped, never a box saying it is unavailable.
 * - `wiki`: a wiki page: only the wiki's own pictures, read with the page's wiki.
 * - `hub`: words with no thread to read files with (a deliverable, a notice, an ask's context): only what the hub
 *   keeps. An attachment always; a wiki's picture only with the project it belongs to (`project`), read with it alone.
 *   A file (a relative or absolute path, `file:`) names nothing here, and is dropped.
 */
export type PictureMode = "thread" | "wiki" | "hub";

/**
 * The renderer's `urlTransform` for a picture's source: an allowed one as the app's own fragment, any other dropped
 * (anything remote, always). `mode`: where the words are read (`PictureMode`; `true` is `wiki`, `false` `thread`).
 * `project`: in `hub` mode, whether the words name the project whose wiki's pictures they may draw.
 */
export function imageSrc(url: string, mode: PictureMode | boolean = "thread", project = false): string | null {
  const ref = imageRef(url);
  if (!ref || !mayDraw(ref, mode === true ? "wiki" : mode === false ? "thread" : mode, project)) return null;
  return IMG_HASH + encodeURIComponent(url.trim());
}

/** Whether a picture's source may be drawn where words are read (`PictureMode`). */
export function mayDraw(ref: ImageRef, mode: PictureMode, project = false): boolean {
  if (mode === "wiki") return ref.kind === "wikiAsset";
  if (mode === "hub") return ref.kind === "att" || (ref.kind === "wikiAsset" && project);
  return ref.kind !== "wikiAsset";
}

/** The source a placeholder's fragment holds, when it is still one the app may draw. */
export function srcOfMarker(marker: string | undefined | null): string | null {
  if (!marker?.startsWith(IMG_HASH)) return null;
  let src: string;
  try {
    src = decodeURIComponent(marker.slice(IMG_HASH.length));
  } catch {
    return null;
  }
  return imageRef(src) ? src : null;
}

const ENTITY: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", "#39": "'", "#x27": "'" };
const unescape = (s: string) => s.replace(/&(amp|lt|gt|quot|apos|#39|#x27);/g, (_, e: string) => ENTITY[e]!);
const escape = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

/**
 * The renderer's `<img>` hook: a picture the app may draw becomes an empty placeholder for `LocalImage`; any other is
 * dropped, as every picture was before. It never returns an `<img>`.
 */
export function imgHook(html: string): string {
  const src = srcOfMarker(unescape(/\ssrc="([^"]*)"/.exec(html)?.[1] ?? ""));
  if (src === null) return "";
  const alt = unescape(/\salt="([^"]*)"/.exec(html)?.[1] ?? "");
  return `<span class="limg" data-limg="${escape(IMG_HASH + encodeURIComponent(src))}" data-alt="${escape(alt)}"></span>`;
}

/** A picture a wiki keeps, as the hub gives it: its bytes and what it was uploaded as. */
export interface WikiAssetRead {
  bytes: Uint8Array;
  filename: string;
  alt: string;
  caption: string;
}

/** The most base64 a wiki picture's bytes can take: an 8 MiB picture's. Nothing longer is decoded. */
const WIKI_B64_MOST = Math.ceil(WIKI_RASTER_MOST / 3) * 4;

const said = (v: unknown) => (typeof v === "string" ? v.trim() : "");

/** How a contact's wiki is named where one string names a wiki (`contact:ctc_…`); a project's is its id alone. */
export const CONTACT_WIKI_KEY = "contact:";

/**
 * The wiki one string names (`wiki/scope.ts` `scopeKey` writes it): a contact's (`contact:ctc_…`), else a project's
 * id. Null for nothing.
 */
export function wikiOfKey(key: string): { project: string } | { contact: string } | null {
  if (key.startsWith(CONTACT_WIKI_KEY)) {
    const contact = key.slice(CONTACT_WIKI_KEY.length);
    return contact ? { contact } : null;
  }
  return key ? { project: key } : null;
}

/**
 * A wiki's picture read through the hub (`wiki.asset_read`), always with the wiki it belongs to (`wiki`: a project's id,
 * or `contact:` and a contact's): the hub refuses one from any other wiki, and an answer that names another asset or
 * wiki, or holds more than the wiki keeps, is refused here too. Its bytes are only bytes: what they are is told from
 * them (`pictureType`), never from the type the answer says.
 */
export async function readWikiAsset(read: (name: string, args: Record<string, unknown>) => Promise<unknown>, wiki: string, asset: string): Promise<WikiAssetRead> {
  const of = wikiOfKey(wiki);
  if (!of || !WIKI_ASSET.test(asset)) throw new Error("Picture unavailable");
  const got = (await read("wiki.asset_read", { asset, ...of })) as Record<string, unknown> | null | undefined;
  const b64 = got?.bytes_b64;
  if (typeof b64 !== "string" || b64.length > WIKI_B64_MOST || !/^[A-Za-z0-9+/]*={0,2}$/.test(b64)) throw new Error("Picture unavailable");
  // The hub always says which asset and wiki it answers for: an answer that does not, or names another, is refused.
  const same = "contact" in of ? got!.contact === of.contact && (got!.project ?? null) === null : got!.project === of.project && (got!.contact ?? null) === null;
  if (got!.id !== asset || !same) throw new Error("Picture unavailable");
  const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
  return { bytes, filename: said(got!.filename), alt: said(got!.alt), caption: said(got!.caption) };
}

/**
 * A picture in a reply past this many bytes is read with its progress said in its place, and shared by no other read:
 * never a most for what is drawn.
 */
export const INLINE_MOST = 16 << 20;
/**
 * A picture in a reply read by itself as it is scrolled to, at most: past it, it says what it is and how large, and a tap
 * opens it, where it is read whole.
 */
export const INLINE_AUTO_MOST = 64 << 20;
/**
 * An SVG read unasked beside other things (a reply's, an ask's picture, a card's glimpse over the line) is at most this
 * many bytes: a browser draws all of one again at every size. One opened is drawn at any size: always from a `data:`
 * address, never a `blob:` one (see `svgUrl`).
 */
export const SVG_MOST = 4 << 20;
/** The most a file a reply shows is read by itself, by its name: a drawing's is less than a photograph's. */
export const inlineAutoMost = (path: string): number => (extOf(path) === "svg" ? SVG_MOST : INLINE_AUTO_MOST);
export const SVG = "image/svg+xml";

/** How much of a file's start is read to tell an SVG: its declaration, comments and doctype come before `<svg`. */
const SVG_HEAD = 16 << 10;

const space = (c: number) => c === 32 || c === 9 || c === 10 || c === 13 || c === 12;

/**
 * Whether text is an SVG: its first element is `<svg`, after a BOM, an XML declaration, comments and a doctype (with
 * an internal subset, as Illustrator writes). Read in one pass over at most `SVG_HEAD` characters, each looked at a
 * bounded number of times: no pattern that can backtrack.
 */
function svgText(t: string): boolean {
  const n = t.length;
  let i = t.charCodeAt(0) === 0xfeff ? 1 : 0;
  const skip = () => {
    while (i < n && space(t.charCodeAt(i))) i++;
  };
  skip();
  if (t.startsWith("<?xml", i)) {
    const end = t.indexOf("?>", i + 5);
    if (end < 0) return false;
    i = end + 2;
  }
  for (;;) {
    skip();
    if (t.startsWith("<!--", i)) {
      const end = t.indexOf("-->", i + 4);
      if (end < 0) return false;
      i = end + 3;
      continue;
    }
    if (t.slice(i, i + 9).toLowerCase() === "<!doctype") {
      let j = i + 9;
      for (;;) {
        if (j >= n) return false;
        const c = t[j];
        if (c === ">") break;
        // An internal subset or a quoted name: to its end, whatever it holds (a `>` in an entity's value).
        const close = c === "[" ? "]" : c === '"' || c === "'" ? c : null;
        if (close) {
          const end = t.indexOf(close, j + 1);
          if (end < 0) return false;
          j = end + 1;
        } else j++;
      }
      i = j + 1;
      continue;
    }
    break;
  }
  return /^<svg[\s>/]/i.test(t.slice(i, i + 5));
}

/**
 * What a picture's bytes are, told by their first bytes, never by a name: PNG, JPEG, GIF, WebP, AVIF, or SVG (as
 * text). Null for anything else, which is never drawn.
 */
export function sniff(bytes: Uint8Array): string | null {
  const b = bytes;
  const at = (i: number, ...v: number[]) => v.every((x, j) => b[i + j] === x);
  const ascii = (i: number, s: string) => at(i, ...[...s].map((c) => c.charCodeAt(0)));
  if (at(0, 0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a)) return "image/png";
  if (at(0, 0xff, 0xd8, 0xff)) return "image/jpeg";
  if (ascii(0, "GIF87a") || ascii(0, "GIF89a")) return "image/gif";
  if (ascii(0, "RIFF") && ascii(8, "WEBP")) return "image/webp";
  if (ascii(4, "ftypavif") || ascii(4, "ftypavis")) return "image/avif";
  if (svgText(new TextDecoder("utf-8", { fatal: false, ignoreBOM: true }).decode(b.subarray(0, SVG_HEAD)))) return SVG;
  return null;
}

/**
 * What a picture the app draws is, or null when it is not drawn: told by its bytes, never by a type the hub says, and
 * an SVG only from a file named `.svg` (a `.png`, or an attachment, never turns into a drawing that could hold markup).
 * A wiki asset's name is the one it was uploaded under (`filename`), and it is drawn only within the wiki's own
 * bounds: an SVG of at most 2 MiB, any other picture of at most 8 MiB.
 */
export function pictureType(ref: ImageRef, bytes: Uint8Array, filename = ""): string | null {
  const mime = sniff(bytes);
  if (ref.kind === "wikiAsset") {
    if (!mime) return null;
    if (mime === SVG) return /\.svg$/i.test(filename.trim()) && bytes.byteLength <= WIKI_SVG_MOST ? SVG : null;
    return bytes.byteLength <= WIKI_RASTER_MOST ? mime : null;
  }
  if (mime === SVG && !(ref.kind === "file" && extOf(ref.path) === "svg")) return null;
  return mime;
}

/** Whole groups of three bytes, so each piece's base64 ends with no padding and the pieces join as one. */
const B64_PIECE = 0x8000 - (0x8000 % 3);

/**
 * Bytes as base64, a piece at a time: a whole file spread into one call would overflow the stack, and one held as a
 * second string first would double what a large drawing takes.
 */
export function base64(bytes: Uint8Array): string {
  const out: string[] = [];
  for (let i = 0; i < bytes.length; i += B64_PIECE) out.push(btoa(String.fromCharCode(...bytes.subarray(i, i + B64_PIECE))));
  return out.join("");
}

/**
 * The address an SVG is drawn from: `data:`, never `blob:`. A `blob:` address has the app's own origin, so an SVG
 * opened from one in a tab of its own would run its scripts as the app (and could read what the app keeps); a `data:`
 * address has none, and a browser will not open one as a page.
 */
export function svgUrl(bytes: Uint8Array): string {
  return `data:${SVG};base64,${base64(bytes)}`;
}

/**
 * The Blob behind each `blob:` address made here (`fileUrl`, `blobUrl`), until `dropUrl` lets it go: a Download saves
 * those bytes (`files/download.ts` `blobOf`), as the app's `connect-src` allows no `blob:` fetch.
 */
const blobs = new Map<string, Blob>();

/** Makes a `blob:` address for `blob`, kept with it until `dropUrl`. */
function held(blob: Blob): string {
  const url = URL.createObjectURL(blob);
  blobs.set(url, blob);
  return url;
}

/** The Blob a `blob:` address made here names, until it is let go; null for any other. */
export function blobOf(url: string | null | undefined): Blob | null {
  return (url && blobs.get(url)) || null;
}

/**
 * A file's address on this device, from its bytes: an SVG's is `data:` (`svgUrl`), of any size, never `blob:`; any
 * other's a `blob:` of its own, let go with `dropUrl`.
 */
export function fileUrl(bytes: Uint8Array, mime: string): string {
  if (mime === SVG) return svgUrl(bytes);
  return held(new Blob([bytes as BlobPart], { type: mime }));
}

/**
 * A file's `blob:` address from a Blob already read (`readWholeBlob`), typed as `mime` without copying its bytes; never
 * an SVG's (`fileUrl` gives that its `data:` one). Let go with `dropUrl`.
 */
export function blobUrl(blob: Blob, mime: string): string {
  if (mime === SVG) throw new Error("Can't show this here.");
  return held(blob.type === mime ? blob : blob.slice(0, blob.size, mime));
}

/** Lets go of an address `fileUrl` made: a `blob:` one (a `data:` one holds nothing to let go). */
export function dropUrl(url: string | null | undefined): void {
  if (!url?.startsWith("blob:")) return;
  blobs.delete(url);
  URL.revokeObjectURL(url);
}

/** Words that hold a kept picture's id anywhere (an attachment's, a wiki asset's): never what a picture is called. */
const HOLDS_ID = [new RegExp(ATT.source.slice(1, -1)), new RegExp(WIKI_ASSET.source.slice(1, -1))];
const holdsPictureId = (t: string): boolean => HOLDS_ID.some((re) => re.test(t));

/**
 * The words drawn under a picture (`.limg-c`): what the page or the upload says of it, unless that is only its file's
 * name or carries an id. A chip's words (`shot.png (att_…)`) carry one: no caption, the name says it already.
 */
export function pictureCaption(words: string, name: string): string {
  const a = words.trim();
  return a && a !== name && !holdsPictureId(a) ? a : "";
}

/**
 * What a picture is called on screen and to a screen reader: its words without the hub's mark after them
 * (`shot.png (att_…)` is "shot.png"), else its caption, its file's name, or "Picture"; never an id.
 */
export function pictureLabel(alt: string, caption: string, name: string): string {
  const a = withoutChipSuffix(alt.trim());
  return (a && !holdsPictureId(a) ? a : "") || caption || name || "Picture";
}

/** A picture's address as one thing, however it is written (`pill-att://att_…`, `PILL-ATT://…/`, `att_…`, a wiki asset's, a path). */
export function pictureKey(src: string): string {
  const r = imageRef(src);
  return !r ? src : r.kind === "att" ? `att:${r.id}` : r.kind === "wikiAsset" ? `was:${r.asset}` : `file:${r.path}`;
}
