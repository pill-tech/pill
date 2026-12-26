// A picture an agent's reply shows in place (`![alt](chart.png)`): a file where the thread runs, read through the hub
// with the thread (`readWhole`), or an attachment the hub keeps (`pill-att://att_…`, read with `attachment.picture`).
// Its bytes are told apart by their first bytes (`pictureType`); a raster picture is drawn from a blob of its own, an
// SVG (only from a file named `.svg`) from a `data:` address, never a `blob:` one, so it can never run as the app. A
// tap opens it in Review, where comments go on the thread's draft, as a link to the file does. A file that cannot be
// drawn is a link to it, whatever its size: past `INLINE_MOST` its bytes come straight from the hub's address where there
// is one, else over the line, how far they have got said in its place; past `inlineAutoMost` it says what it is and how
// large, and a tap opens it. A kept picture is drawn from the hub's own smaller copy (`INLINE_PX`) and opens whole.
// Nothing remote is ever fetched (`imageRef.ts`). On a wiki page, a picture the wiki keeps
// (`pill-wiki-asset://was_…`), read with the wiki it belongs to (`wiki.asset_read`), its bytes told apart the same
// way: never by the type the hub says.
//
// Pictures are kept in a small shared cache (`acquire`): one read and one address for a source however often it is
// shown, read again by no list that draws it again, a few reads at once at most, and an address let go only once
// nothing shows it and it has left the cache.

import { Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, runWithOwner, untrack } from "solid-js";
import type { Accessor, Owner } from "solid-js";
import { render } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import { lineDown, link, read } from "../sync";
import { nodeFor, openThreadFile, readKept, readWholeBlob } from "../files/threadFile";
import { directOrigin, streamBlob } from "../files/stream";
import { sizeWords, throttled, untilAborted } from "../files/progress";
import type { OnProgress, StreamProgress } from "../files/progress";
import { StreamProgressBar } from "../kit/StreamProgressBar";
import { showFile } from "../files/threadFile";
import type { PictureNotesTo } from "../files/threadFile";
import { imageNoteLabel } from "../deliverables/imageNoteLabel";
import { blobOfDataUrl } from "../deliverables/overlayStore";
import { SOURCE_OFFLINE, mediaErrorText } from "../asks/askMedia";
import { IMG_HOST, INLINE_AUTO_MOST, INLINE_MOST, SVG, WIKI_ASSET_SCHEME, dropUrl, imageRef, inlineAutoMost, pictureCaption, pictureLabel, pictureType, readWikiAsset, srcOfMarker, svgUrl } from "./imageRef";
import type { ImageRef, WikiAssetRead } from "./imageRef";

// ------------------------------------------------------------------ attachments

/** Reads an attachment the hub keeps, for a thread that may see it: its bytes (`maxPx`: a thumbnail of a large one;
 * `fit: "cover"`, a square cut from its middle, for a place that crops). */
export type AttachmentReader = (thread: string, id: string, opts?: { most?: number; signal?: AbortSignal; maxPx?: number; fit?: PictureFit }) => Promise<Uint8Array>;

/** How a thumbnail fills its size (`attachment.picture` `fit`): the whole picture, or a square cut from its middle. */
export type PictureFit = "contain" | "cover";
/**
 * How large a kept picture is asked for in a reply, at most, on its longer side (the hub's own most): more than a
 * column is wide on any screen. One the hub made smaller is opened whole.
 */
const INLINE_PX = 2048;
/** A thumbnail asked for in place of the picture whole: its size and how it fills it. */
interface Thumb {
  px: number;
  fit: PictureFit;
}

/** The hub's own read of a kept picture (`attachment.picture`); a hub without it shows the picture as unavailable. */
const hubReader: AttachmentReader = async (thread, id, opts) => {
  // No thread (a draft's chip, before any thread sends it): any the member may see. A hub that makes no thumbnail
  // sends the picture as it is kept.
  const got = await read<{ bytes_b64?: unknown }>("attachment.picture", {
    attachment: id,
    ...(thread ? { thread } : {}),
    ...(opts?.maxPx ? { max_px: opts.maxPx, ...(opts.fit ? { fit: opts.fit } : {}) } : {}),
  });
  if (typeof got?.bytes_b64 !== "string") throw new Error("Picture unavailable");
  return Uint8Array.from(atob(got.bytes_b64), (c) => c.charCodeAt(0));
};

let attachments: AttachmentReader = hubReader;
// Counts the readers set, so a picture already on screen is read again when another one is.
const [readers, setReaders] = createSignal(0, { ownedWrite: true });
/** How attachments are read: the hub's `attachment.picture` unless another is set (`null`: the hub's again). */
export function setAttachmentReader(reader: AttachmentReader | null): void {
  attachments = reader ?? hubReader;
  setReaders((n) => n + 1);
}

// ------------------------------------------------------------------ a wiki's pictures

/**
 * Reads a picture a wiki keeps: always with the wiki (`wiki`: a project's id, or `contact:` and a contact's), which the
 * hub checks it belongs to.
 */
export type WikiAssetReader = (wiki: string, asset: string) => Promise<WikiAssetRead>;

/** The hub's own read of a wiki's picture (`wiki.asset_read`), the wiki always named. */
export const hubWikiReader: WikiAssetReader = (wiki, asset) => readWikiAsset((name, args) => read(name, args), wiki, asset);

let wikiAssets: WikiAssetReader = hubWikiReader;
/** How a wiki's pictures are read: the hub's `wiki.asset_read` unless another is set (`null`: the hub's again). */
export function setWikiAssetReader(reader: WikiAssetReader | null): void {
  wikiAssets = reader ?? hubWikiReader;
  setReaders((n) => n + 1);
}

// ------------------------------------------------------------------ the shared cache

/** A picture read and ready: its address (`blob:` for a raster picture, `data:` for an SVG) and what it holds. */
interface Pic {
  mime: string;
  url: string;
  /** A raster picture's bytes, for Review's own address. */
  blob: Blob | null;
  size: number;
  /** The hub's smaller copy of a kept picture (`INLINE_PX`), not the picture itself: opened, that is read. */
  scaled?: boolean;
  /** A wiki picture's words, as it was uploaded: its file's name, what it shows, and its caption. */
  meta?: { filename: string; alt: string; caption: string };
}

interface Entry {
  key: string;
  /** How many pictures on screen hold it. */
  refs: number;
  pic: Pic | null;
  ready: Promise<Pic>;
  /** Out of the cache (evicted, failed or cleared): its address goes once nothing holds it. */
  gone: boolean;
  /** How far the read of a large one has got, for every place that waits on it. */
  progress: Accessor<StreamProgress | null>;
  /** Nothing shows it any more, its read still under way: let go of, unless a place shows it again within `LEFT_MS`. */
  left: () => void;
}

/** At most this many pictures kept, of at most this many bytes in all; and this many read at once. */
const KEEP_MOST = 32;
const KEEP_BYTES = 64 << 20;
const READS_AT_ONCE = 4;
/** How long a read nothing shows any more goes on: a list drawn again takes its pictures back well within it. */
const LEFT_MS = 400;

const kept = new Map<string, Entry>();

const letGo = (pic: Pic | null) => dropUrl(pic?.url);

/** Out of the cache, least recently shown first, while it holds too many or too much; never one on screen. */
function trim(): void {
  let bytes = 0;
  for (const e of kept.values()) bytes += e.pic?.size ?? 0;
  for (const e of [...kept.values()]) {
    if (kept.size <= KEEP_MOST && bytes <= KEEP_BYTES) return;
    if (e.refs > 0 || !e.pic) continue;
    kept.delete(e.key);
    e.gone = true;
    bytes -= e.pic.size;
    letGo(e.pic);
  }
}

// Reads waiting for a turn: one that ends hands its turn to the next, as does one no longer `wanted` when its turn comes.
let reading = 0;
const queue: Array<() => void> = [];
async function inTurn<T>(work: () => Promise<T>, wanted: () => boolean): Promise<T> {
  let waited = false;
  if (reading < READS_AT_ONCE) reading++;
  else {
    waited = true;
    await new Promise<void>((go) => queue.push(go));
  }
  try {
    if (waited && !wanted()) throw new Error("No longer shown");
    return await work();
  } finally {
    const next = queue.shift();
    if (next) next();
    else reading--;
  }
}

/**
 * Whether a PNG is as large as a kept picture is asked for (`INLINE_PX` on its longer side), by its header: the hub made
 * it smaller (it scales PNGs alone), or it was exactly so.
 */
function atMostSide(b: Uint8Array): boolean {
  if (b.length < 24 || b[0] !== 0x89 || b[1] !== 0x50) return false;
  const at = (i: number) => ((b[i]! << 24) | (b[i + 1]! << 16) | (b[i + 2]! << 8) | b[i + 3]!) >>> 0;
  return Math.max(at(16), at(20)) === INLINE_PX;
}

/** A picture too large to be read by itself as it is scrolled to (`inlineAutoMost`): how large it is. */
class Unread extends Error {
  constructor(readonly size: number) {
    super("Not read by itself");
  }
}

/**
 * How a large picture's read is followed: how far it has got, whether any place still shows it, and `signal`, aborted
 * once none has for `LEFT_MS`, so a read whose line stalled gives its turn back at once.
 */
interface Follow {
  onProgress: OnProgress;
  wanted: () => boolean;
  signal: AbortSignal;
  /** The picture's own bytes are being read, not the hub's small copy of it. */
  whole: () => void;
}

/** A read's `most` met before it was done: how large the file is. */
class Past extends Error {
  constructor(readonly size: number) {
    super("Past the first most");
  }
}

/**
 * A file's bytes where the thread runs, of up to `inlineAutoMost`: over the line, as any file of a thread's; one past
 * `INLINE_MOST` from the hub's own address where the screen reaches it, else on over the line. Let go once nothing shows
 * it.
 */
async function fileBytes(scope: string, path: string, node: string | null, follow: Follow): Promise<Uint8Array> {
  const stopped = () => !follow.wanted();
  const { signal } = follow;
  const most = inlineAutoMost(path);
  try {
    const { blob } = await readWholeBlob(scope, path, {
      node,
      stopped,
      signal,
      onProgress: (p) => {
        if (p.total !== null && p.total > most) throw new Unread(p.total);
        if (p.total !== null && p.total > INLINE_MOST && directOrigin()) throw new Past(p.total);
        if (p.total !== null && p.total > INLINE_MOST) follow.onProgress(p);
      },
    });
    return new Uint8Array(await blob.arrayBuffer());
  } catch (e) {
    if (!(e instanceof Past)) throw e;
  }
  const direct = await untilAborted(streamBlob({ kind: "node", path, ...(node ? { node } : {}), ...(scope ? { thread: scope } : {}) }, undefined, Infinity, signal, follow.onProgress), signal);
  // Its address did not give it after all (a ticket refused, a proxy in front): the line does.
  const blob = direct?.blob ?? (await readWholeBlob(scope, path, { node, stopped, signal, onProgress: follow.onProgress })).blob;
  return new Uint8Array(await blob.arrayBuffer());
}

/** A kept picture the hub gives no copy of (one larger than it serves so): its own bytes, read a piece at a time. */
async function keptBytes(scope: string, id: string, follow: Follow): Promise<Uint8Array> {
  /** Told by its first piece: anything but a raster picture is read no further (`pictureType` never draws one). */
  const picture = (mime: string) => /^image\//.test(mime) && mime !== SVG;
  const got = await untilAborted(
    readKept(scope || null, id, {
      stopped: () => !follow.wanted(),
      onProgress: follow.onProgress,
      more: (head) => picture(head.mime) && (head.size === null || head.size <= INLINE_AUTO_MOST),
    }),
    follow.signal,
  );
  if (!picture(got.mime)) throw new Error("Not a picture");
  if (!got.complete) throw new Unread(got.size ?? got.blob.size);
  return new Uint8Array(await got.blob.arrayBuffer());
}

/** `scope`: the thread a file or an attachment is read with, or the wiki a wiki's picture belongs to. */
async function load(scope: string, ref: ImageRef, node: string | null, thumb: Thumb | undefined, follow: Follow): Promise<Pic> {
  let meta: Pic["meta"];
  let data: Uint8Array;
  if (ref.kind === "wikiAsset") {
    if (!scope) throw new Error("Picture unavailable");
    const got = await wikiAssets(scope, ref.asset);
    data = got.bytes;
    meta = { filename: got.filename, alt: got.alt, caption: got.caption };
  } else
    data =
      ref.kind === "file"
        ? await fileBytes(scope, ref.path, node, follow)
        : await attachments(scope, ref.id, { maxPx: thumb?.px ?? INLINE_PX, fit: thumb?.fit ?? "contain" }).catch((e: unknown) => {
            // A chip's mark reads no large file for itself; nor is one read again that failed for the line.
            if (thumb || lineDown(e)) throw e;
            follow.whole();
            return keptBytes(scope, ref.id, follow).catch((again: unknown) => {
              throw again instanceof Unread || lineDown(again) ? again : e;
            });
          });
  // Told by its bytes: a wiki picture's type as the hub says it is never taken.
  const mime = pictureType(ref, data, meta?.filename);
  if (!mime) throw new Error("Not a picture");
  if (mime === SVG) {
    // Drawn from a `data:` address in an `<img>`: never a `blob:` one, never markup in the page.
    const url = svgUrl(data);
    return { mime, url, blob: null, size: url.length, ...(meta ? { meta } : {}) };
  }
  const blob = new Blob([data as BlobPart], { type: mime });
  return { mime, url: URL.createObjectURL(blob), blob, size: data.length, ...(ref.kind === "att" && atMostSide(data) ? { scaled: true } : {}), ...(meta ? { meta } : {}) };
}

/**
 * A picture for one place on screen: read once however many places show it (and while it is still being read), and
 * held until `release`. Its address is let go only once it is out of the cache and nothing holds it.
 */
function acquire(thread: string, src: string, ref: ImageRef, node: string | null, thumb?: Thumb, fresh = false): { ready: Promise<Pic>; progress: Accessor<StreamProgress | null>; release: () => void } {
  // A wiki's picture never changes (`immutable`): kept by its wiki and its id, however the page names it. A
  // thumbnail is kept apart from the picture whole, and a square one (`cover`) apart from one whole (`contain`).
  const key = ref.kind === "wikiAsset" ? `wiki\u0000${thread}\u0000${ref.asset}` : `${thread}\u0000${src}\u0000${node ?? ""}${thumb ? `\u0000${thumb.px}\u0000${thumb.fit}` : ""}`;
  let e = kept.get(key);
  // Tried again (`fresh`): a picture read already is read once more (its bytes may not draw), its address let go once
  // nothing shows it; a read still on its way is joined. A failed read is never kept, so it is read again anyway.
  if (e && fresh && e.pic) {
    kept.delete(key);
    e.gone = true;
    if (e.refs === 0) letGo(e.pic);
    e = undefined;
  }
  if (e) {
    // Shown again: the most recently shown.
    kept.delete(key);
    kept.set(key, e);
  } else {
    const [progress, setProgress] = createSignal<StreamProgress | null>(null, { ownedWrite: true });
    const entry: Entry = { key, refs: 0, pic: null, gone: false, ready: undefined as unknown as Promise<Pic>, progress, left: () => {} };
    // Its turn come with nothing showing it any more: not read, and out of the cache at once, so a place that shows it
    // later reads it again.
    const wanted = () => {
      if (entry.refs > 0) return true;
      if (kept.get(key) === entry) kept.delete(key);
      entry.gone = true;
      return false;
    };
    const said = throttled((p) => void setProgress(p));
    const ctl = new AbortController();
    // The hub's small copy of a kept picture comes in one piece and is kept for the next place: never let go of.
    let whole = ref.kind === "file";
    const follow: Follow = { onProgress: said, wanted: () => entry.refs > 0, signal: ctl.signal, whole: () => void (whole = true) };
    entry.left = () =>
      void setTimeout(() => {
        if (!whole || entry.refs > 0 || entry.pic || entry.gone) return;
        // Out of the cache first: a place that shows it from here on reads it anew, never joins a read let go.
        if (kept.get(key) === entry) kept.delete(key);
        entry.gone = true;
        ctl.abort();
      }, LEFT_MS);
    entry.ready = inTurn(() => load(thread, ref, node, thumb, follow), wanted).then(
      (pic) => {
        said.stop();
        entry.pic = pic;
        // Read for a place no longer here, and out of the cache meanwhile: its address is let go at once.
        if (entry.gone && entry.refs === 0) letGo(pic);
        else trim();
        return pic;
      },
      (err: unknown) => {
        said.stop();
        // Not kept: shown again, it is read again.
        if (kept.get(key) === entry) kept.delete(key);
        entry.gone = true;
        throw err;
      },
    );
    kept.set(key, entry);
    e = entry;
  }
  const held = e;
  held.refs++;
  let done = false;
  return {
    ready: held.ready,
    progress: held.progress,
    release: () => {
      if (done) return;
      done = true;
      held.refs--;
      if (held.refs > 0) return;
      if (held.gone) return letGo(held.pic);
      if (!held.pic) held.left();
      trim();
    },
  };
}

/** Empties the cache, letting go of every address nothing shows (one still shown goes when it leaves). For tests. */
export function resetImageCache(): void {
  for (const e of kept.values()) {
    e.gone = true;
    if (e.refs === 0) letGo(e.pic);
  }
  kept.clear();
}

/** What the cache holds and is reading, for tests. */
export function imageCacheState(): { kept: number; reading: number; waiting: number } {
  return { kept: kept.size, reading, waiting: queue.length };
}

/**
 * A kept picture by its attachment id, small in a chip (a draft's, read back after its page was left): its address
 * while it is wanted and ready, else null (not a picture, not kept, still reading). Read through the shared cache with
 * no thread, as the member sees any, as a square thumbnail (`CHIP_PX`, `cover`: the chip crops); let go when the chip
 * goes.
 */
export function useKeptPicture(id: Accessor<string | null>): Accessor<string | null> {
  const [url, setUrl] = createSignal<string | null>(null, { ownedWrite: true });
  const key = createMemo(() => {
    const at = id();
    return at && ATT_ID.test(at) ? `${at}\u0000${readers()}` : "";
  });
  createEffect(
    () => key(),
    (k) => {
      setUrl(null);
      if (!k) return;
      const at = k.slice(0, k.indexOf("\u0000"));
      const { ready, release } = acquire("", `pill-att://${at}`, { kind: "att", id: at, name: at }, null, { px: CHIP_PX, fit: "cover" });
      let live = true;
      ready.then(
        (pic) => live && setUrl(pic.url),
        () => live && setUrl(null),
      );
      return () => {
        live = false;
        release();
      };
    },
  );
  return url;
}

const ATT_ID = /^att_[0-7][0-9A-HJKMNP-TV-Z]{25}$/;
/** How large a chip's picture is asked for: a square, its short side made this (an 18px square at up to 5 pixels a
 * point), cut from its middle as the chip shows it, so a tall page's capture stays sharp. */
export const CHIP_PX = 96;

// ------------------------------------------------------------------ a picture

/**
 * Why a picture is not shown: its machine or sandbox away, or this device's line to the hub down a moment (`away`),
 * larger than is read by itself here (`large`: its size is said, and a tap opens it), any other read, decode or missing file (`unavailable`), or never read at all
 * (`none`: a file that is no picture, a wiki's picture outside its wiki).
 */
type Why = "away" | "large" | "unavailable" | "none";
type State = { s: "wait" } | { s: "ok"; pic: Pic } | { s: "no"; why: Why; size?: number };

/** Why a read failed, as the tile says it: never the words the machine or the hub said. */
function whyFailed(err: unknown): Exclude<Why, "none"> {
  const said = err instanceof Error ? err.message : typeof err === "string" ? err : "";
  if (err instanceof Unread) return "large";
  // This device's line down a moment (`offline`, `the line dropped`): the source is out of reach, not broken, and it
  // is read again by itself once the line is back.
  if (lineDown(err)) return "away";
  // The asks' own reading of an away source (askMedia's AWAY), not a second one.
  return mediaErrorText(err, "image") === SOURCE_OFFLINE ? "away" : "unavailable";
}

/** The tile's status token for each reason: two words at most, never a sentence. */
const WHY_WORDS: Record<Why, string> = {
  away: SOURCE_OFFLINE,
  large: "Picture",
  unavailable: "Preview unavailable",
  none: "Preview unavailable",
};

/** A Retry that fails at once stays busy at least this long, so the tap is seen to have done something. */
const RETRY_HOLD_MS = 380;
/** What the picture's polite status says while a tapped Retry reads it again; once that fails, the tile's status token. */
const RETRYING = "Retrying";

/** A picture with a stroke through it: what the tile shows in place of the picture. */
const PictureOff = (): JSX.Element => (
  <svg class="limg-err-i" viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M4.5 2.5h8a1 1 0 0 1 1 1v8M13.5 13.5h-10a1 1 0 0 1-1-1v-9" />
    <path d="m2.5 11 3-3 2.5 2.5" />
    <circle cx="10.5" cy="5.5" r="1" />
    <path d="m1.5 1.5 13 13" />
  </svg>
);

/** A picture, whole: one that is only not read by itself here. */
const PictureMark = (): JSX.Element => (
  <svg class="limg-err-i" viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="2.5" y="2.5" width="11" height="11" rx="1" />
    <path d="m2.5 11 3-3 2.5 2.5 1.5-1.5 4 4" />
    <circle cx="10.5" cy="5.5" r="1" />
  </svg>
);

/**
 * One picture.
 *
 * - `linked`: inside a link of the reply's, so it is only drawn there (no button of its own inside a link), and a tap
 *   or a key opens what the link names.
 * - `wiki`: on a wiki page, the wiki whose pictures it draws (a project's id, or `contact:` and a contact's; `thread` is
 *   then empty): a wiki's picture is read with it and with nothing else, and drawn nowhere without it.
 * - `noteTo`: where notes made on it once it is opened go, when the words it is in say (an ask's answer, a page's
 *   notes, a Markdown deliverable's own notes, a thread's draft; null: only shown). Left out, a thread's reply's
 *   picture takes notes on the thread's draft where it takes messages, as it always has.
 */
export function LocalImage(props: { thread: string; src: string; alt: string; messageable?: boolean; linked?: boolean; node?: string | null; wiki?: string; caption?: string; noteTo?: PictureNotesTo }): JSX.Element {
  const [state, setState] = createSignal<State>({ s: "wait" }, { ownedWrite: true });
  // Each Retry reads the picture again (`fresh`), the tile kept in place, busy, until the read settles.
  const [tries, setTries] = createSignal(0, { ownedWrite: true });
  const [retrying, setRetrying] = createSignal(false, { ownedWrite: true });
  // Why it last failed: what the tile still says while it is read again.
  const [lastWhy, setLastWhy] = createSignal<Why>("none", { ownedWrite: true });
  // What the picture's polite status says to a screen reader: empty until a tapped Retry, then `Retrying`, then why it
  // failed; emptied once the picture is back. A read again by itself (a line come back) says nothing.
  const [cue, setCue] = createSignal("", { ownedWrite: true });
  /** How far the read under way has got, where it is a large one: every place that shows it follows the one read. */
  const [reading, setReading] = createSignal<Accessor<StreamProgress | null> | null>(null, { ownedWrite: true });
  const coming = () => reading()?.() ?? null;
  const ref = () => imageRef(props.src);
  const wiki = () => ref()?.kind === "wikiAsset";
  /** What a picture is read with: its wiki for a wiki's picture, else the thread. */
  const scope = () => (wiki() ? (props.wiki ?? "") : props.thread);
  // A file is read on the node the thread runs on: the one given, else the one its row names.
  const node = () => nodeFor(props.thread, props.node);
  const draws = () => {
    const r = ref();
    return !!r && (r.kind === "att" || (r.kind === "wikiAsset" ? !!props.wiki : r.picture));
  };
  // Keyed by its words, in a memo (which tells an equal value from a new one), so props read again with the same
  // values (a parent drawn again as its words stream) never read the picture again. An attachment's key holds its
  // reader, so one set later reads it again.
  const key = createMemo(() => {
    const r = imageRef(props.src);
    if (!r || (r.kind === "file" && !r.picture) || (r.kind === "wikiAsset" && !props.wiki)) return "";
    return `${scope()}\u0000${props.src}\u0000${r.kind === "file" ? (node() ?? "") : readers()}\u0000${tries()}`;
  });
  let triedAt = 0;
  // Whether it last failed only because this device's line was down: read again by itself once a line opens.
  let transient = false;
  // Whether the tile held the focus when the read that settled began: the picture that takes its place gets it.
  let tileEl: HTMLElement | undefined;
  let openEl: HTMLButtonElement | undefined;
  let refocus = false;
  // When the last Retry was tapped, and the busy hold a Retry that failed at once still keeps (let go on unmount, on a
  // new key, on success and when a line opens during it). `voiced`: the read under way answers a tap, so it may hold
  // busy and its status says how it went; `okVoiced`: the picture shown came back on a tap (a decode failure is said).
  let retriedAt = 0;
  let voiced = false;
  let okVoiced = false;
  let hold: ReturnType<typeof setTimeout> | undefined;
  const letHoldGo = () => {
    if (hold === undefined) return;
    clearTimeout(hold);
    hold = undefined;
  };
  onCleanup(letHoldGo);
  createEffect(
    () => key(),
    (k) => {
      letHoldGo();
      if (!k) {
        transient = false;
        setState({ s: "no", why: "none" });
        return void setRetrying(false);
      }
      const r = imageRef(props.src)!;
      // A new count of Retry reads the picture again, past the cache.
      const t = untrack(tries);
      const fresh = t !== triedAt;
      triedAt = t;
      setState({ s: "wait" });
      const { ready, progress, release } = acquire(scope(), props.src, r, r.kind === "file" ? node() : null, undefined, fresh);
      setReading(() => progress);
      let live = true;
      ready.then(
        (pic) => {
          if (!live) return;
          transient = false;
          letHoldGo();
          okVoiced = voiced;
          voiced = false;
          refocus = !!tileEl?.isConnected && tileEl.contains(document.activeElement);
          setState({ s: "ok", pic });
          setRetrying(false);
          setCue("");
        },
        (err: unknown) => {
          if (!live) return;
          const w = whyFailed(err);
          transient = lineDown(err);
          setLastWhy(w);
          setState({ s: "no", why: w, ...(err instanceof Unread ? { size: err.size } : {}) });
          // A tapped Retry that failed at once stays busy a moment, so the tap is seen; then its status says why,
          // politely. A read again by itself neither holds nor speaks.
          const tap = voiced;
          voiced = false;
          okVoiced = false;
          const settle = () => {
            hold = undefined;
            setRetrying(false);
            if (tap) setCue(WHY_WORDS[w]);
          };
          const left = tap ? RETRY_HOLD_MS - (performance.now() - retriedAt) : 0;
          letHoldGo();
          if (left > 0) hold = setTimeout(settle, left);
          else settle();
        },
      );
      return () => {
        live = false;
        letHoldGo();
        release();
      };
    },
  );
  // A line to the hub opened again: a picture that failed only because the line was down is read again by itself, the
  // tile kept in place. Never part of the key, so a picture already shown is never drawn again as a line comes back.
  let lineAt = untrack(link);
  createEffect(
    () => link(),
    (n) => {
      if (n === lineAt) return;
      lineAt = n;
      if (!transient || untrack(state).s !== "no") return;
      // Only a tapped Retry's busy hold keeps it busy: let go of it and read again now, the line never dropped. A read
      // still on its way settles by itself.
      let tap = false;
      if (hold !== undefined) {
        letHoldGo();
        tap = true;
      } else if (untrack(retrying)) return;
      transient = false;
      // Silent, but for the tap it answers: that one still says how it went.
      readAgain(false, tap);
    },
  );
  // Retry had the focus and the picture came back: the button that opens it takes the focus, never the page's body.
  createEffect(
    () => state().s,
    (s) => {
      if (s !== "ok" || !refocus) return;
      refocus = false;
      // Never scrolled to: a tall picture that came back stays where the reader is.
      openEl?.focus({ preventScroll: true });
    },
  );
  const name = () => {
    const r = ref();
    return r?.kind === "file" ? r.name : "";
  };
  /** A wiki picture's words as it was uploaded, once it is read. */
  const meta = () => {
    const s = state();
    return s.s === "ok" ? s.pic.meta : undefined;
  };
  const caption = () => {
    // A wiki picture's own caption first, then the words the page gives it, then the words it was uploaded with.
    // A chip's words (`shot.png (att_…)`) are no caption: the picture's name says them (R2-P2-1).
    return pictureCaption(props.caption?.trim() || meta()?.caption || props.alt.trim() || meta()?.alt || "", name());
  };
  /** What it is called on screen and to a screen reader: its words, its file's name, or "Picture"; never an id. */
  const label = () => {
    // A chip's words name it without the hub's mark after them: `shot.png (att_…)` is "shot.png".
    return pictureLabel(props.alt.trim() || meta()?.alt || "", caption(), name());
  };
  const draft = () => (props.messageable !== false && !wiki() ? props.thread : null);
  /** Where its notes go: the words' own say first. */
  const notesTo = (): PictureNotesTo => (props.noteTo !== undefined ? props.noteTo : draft());
  /** Its subject as notes name it: the file's path or the kept picture's address, and what it is called on screen. */
  const subjectOf = (r: ImageRef) =>
    r.kind === "file"
      ? { name: r.path, title: r.name }
      : r.kind === "wikiAsset"
        ? { name: `${WIKI_ASSET_SCHEME}${r.asset}`, title: caption() || label() }
        : { name: `pill-att://${r.id}`, title: label() };
  /**
   * Its name before the document it is in makes it its own (`data-note-base`): the document numbers repeats in its
   * order (`uniqueImageLabels`) onto `data-note-label`, which a deliverable's notes call it by.
   */
  const noteLabel = () => {
    const r = ref();
    if (!r) return undefined;
    const s = subjectOf(r);
    return imageNoteLabel(s.title, s.name);
  };
  // The overlay shows the picture's own bytes, already read: a raster picture's Blob, an SVG's from its `data:` address.
  // Its comments are on the file's path, or the attachment's own address (two pictures with the same words, or none,
  // are never one), while it is called by its words on screen.
  let shown: HTMLElement | undefined;
  const open = () => {
    const s = state();
    const r = ref();
    if (s.s !== "ok" || !r) return;
    // The hub's smaller copy is drawn here: opened, the picture itself, read whole as it opens.
    if (r.kind === "att" && s.pic.scaled) return openWhole(r);
    const blob = s.pic.blob ?? blobOfDataUrl(s.pic.url);
    if (!blob) return;
    const subject = subjectOf(r);
    const ext = /\.([a-z0-9]{1,8})$/i.exec(r.kind === "file" ? r.path : (s.pic.meta?.filename ?? ""))?.[1];
    const file = /\.[a-z0-9]{1,8}$/i.test(subject.title) || !ext ? subject.title : `${subject.title}.${ext}`;
    // A wiki doc's picture opens as the page's (Back and More follow it); a reply's, as its thread's.
    // Its name in the document it is in, made its own there (`Image 2`), so its notes are never another picture's.
    const label = shown?.dataset.noteLabel || noteLabel();
    showFile({ kind: "local", blob, name: file || "Picture" }, notesTo(), subject.name, { title: subject.title, ...(label ? { label } : {}), ...(wiki() ? { context: "page" as const } : {}) });
  };
  /** Opens a kept picture as the hub keeps it, read whole there with its progress said; its notes as this one's are. */
  const openWhole = (r: Extract<ImageRef, { kind: "att" }>) => {
    const s = state();
    const subject = subjectOf(r);
    const label = shown?.dataset.noteLabel || noteLabel();
    showFile({ kind: "artifact", attachment: r.id, name: subject.title || "Picture", ...(s.s === "ok" ? { mime: s.pic.mime } : {}), thread: props.thread || null }, notesTo(), subject.name, { title: subject.title, ...(label ? { label } : {}) });
  };
  const picture = (url: string) => (
    <img
      class="limg-i"
      src={url}
      alt={label()}
      decoding="async"
      draggable="false"
      onError={() => {
        transient = false;
        setLastWhy("unavailable");
        setState({ s: "no", why: "unavailable" });
        // Read again on a tap, its bytes did not draw: said, as a failed Retry is.
        if (okVoiced) setCue(WHY_WORDS.unavailable);
        okVoiced = false;
      }}
    />
  );
  /** Why it is not shown: while it is read again, why it last failed. */
  const why = (): Why => {
    const s = state();
    return s.s === "no" ? s.why : lastWhy();
  };
  /** What the tile calls it: its words or its file's name, else "Picture"; never an id, a path or an error. */
  const tileName = () => caption() || name() || "Picture";
  /** Why, in a word or two; one not read by itself, what it is and how large. */
  const status = () => {
    const s = state();
    return why() === "large" && s.s === "no" && s.size ? sizeWords(s.size) : WHY_WORDS[why()];
  };
  /**
   * Reads the picture again past the cache, the tile kept in place, busy. `tap`: a person's Retry, whose hold starts now
   * and whose status says `Retrying`; `voice`: its outcome is said (a tap's, or a read that takes a tap's place).
   */
  const readAgain = (tap: boolean, voice = tap) => {
    if (tap) {
      retriedAt = performance.now();
      setCue(RETRYING);
    }
    voiced = voice;
    setRetrying(true);
    setTries((n) => n + 1);
  };
  /** A tap on Retry: never a second read while one is busy. */
  const retry = () => {
    if (untrack(retrying)) return;
    readAgain(true);
  };
  /** A tile in place of a picture that could not be shown: its name, why in a word or two, and what can be done. */
  const tile = () => (
    <span ref={tileEl} class="limg-err" data-note-base={noteLabel()} role="group" aria-label={`${tileName()}, ${status()}`} data-why={why()} aria-busy={retrying() ? "true" : undefined}>
      <Show when={why() === "large"} fallback={<PictureOff />}>
        <PictureMark />
      </Show>
      <span class="limg-err-t">
        <span class="limg-err-n" title={tileName()}>
          {tileName()}
        </span>
        <span class="limg-err-s">{status()}</span>
      </span>
      <Show when={draws()}>
        <span class="limg-err-a">
          <Show when={why() === "large"}>
            <button
              type="button"
              class="limg-err-b"
              onClick={(e) => {
                e.preventDefault();
                e.stopPropagation();
                const r = ref();
                if (r?.kind === "file") void openThreadFile(props.thread, r.path, props.messageable !== false, { node: node() });
                else if (r?.kind === "att") openWhole(r);
              }}
            >
              Open
            </button>
          </Show>
          <Show when={why() !== "large"}>
          <button
            type="button"
            class="limg-err-b"
            aria-disabled={retrying() ? "true" : undefined}
            onClick={(e) => {
              e.preventDefault();
              e.stopPropagation();
              retry();
            }}
          >
            Retry
          </button>
          </Show>
        </span>
      </Show>
    </span>
  );
  const words = () => (
    <Show when={caption()}>
      {(c) => (
        // The button, or the picture's own alt, already says it: read once.
        <span class="limg-c" aria-hidden={props.linked && c() !== label() ? undefined : "true"}>
          {c()}
        </span>
      )}
    </Show>
  );
  return (
    <>
      <Switch>
        <Match when={state().s === "ok" && (state() as Extract<State, { s: "ok" }>)}>
          {(ok) => (
            <Show
              when={!props.linked}
              fallback={
                <span class="limg-v limg-l" data-note-base={noteLabel()}>
                  {picture(ok().pic.url)}
                  {words()}
                </span>
              }
            >
              <span class="limg-v" data-note-base={noteLabel()} ref={(el) => (shown = el)}>
                <button
                  ref={openEl}
                  type="button"
                  class="limg-b"
                  aria-label={`Open ${label()}`}
                  onClick={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    open();
                  }}
                >
                  {picture(ok().pic.url)}
                </button>
                {words()}
              </span>
            </Show>
          )}
        </Match>
        <Match when={state().s === "wait" && draws() && !retrying()}>
          <span class="limg-w" data-note-base={noteLabel()}>
            {/* The picture to come; its bar beside it, never inside it: what a picture holds is not read. */}
            <span class="limg-w-p" role="img" aria-busy="true" aria-label={label()} />
            <Show when={coming()}>{(p) => <StreamProgressBar class="limg-w-bar" progress={p()} label={label()} compact />}</Show>
          </span>
        </Match>
        <Match when={!props.linked && ref()?.kind === "file" && !(ref() as Extract<ImageRef, { kind: "file" }>).picture && (ref() as Extract<ImageRef, { kind: "file" }>)}>
          {(f) => (
            <button
              type="button"
              class="lk limg-f"
              onClick={(e) => {
                e.preventDefault();
                e.stopPropagation();
                void openThreadFile(props.thread, f().path, props.messageable !== false, { node: node() });
              }}
            >
              {caption() || f().name}
            </button>
          )}
        </Match>
        <Match when={!props.linked && !!ref()}>{tile()}</Match>
        <Match when={ref()?.kind === "file" && !(ref() as Extract<ImageRef, { kind: "file" }>).picture}>
          <span class="limg-x">{label()}</span>
        </Match>
        <Match when={!!ref()}>
          {/* Inside a link: only words, no button of its own (the link's tap is the link's). */}
          <span class="limg-x limg-xl" data-note-base={noteLabel()} role="img" aria-label={`${tileName()}, ${status()}`}>
            <PictureOff />
            <span class="limg-err-n">{tileName()}</span>
            <span class="limg-err-s">{status()}</span>
          </span>
        </Match>
      </Switch>
      {/* Read by a screen reader as a tapped Retry starts and as it fails: a token, never a sentence. Outside the busy
          tile and outside the Switch, so it is never deferred while the tile is busy and never made again (holding
          words already said) as the tile and the picture take each other's place. None inside a link: no Retry there. */}
      <Show when={!props.linked}>
        <span class="limg-sr" role="status" aria-live="polite">
          {cue()}
        </span>
      </Show>
    </>
  );
}

/**
 * The pictures drawn in one text's placeholders (`imgHook`). The renderer patches the block still arriving, and
 * redraws everything when its options change, which empties a placeholder: each picture is kept by its source, how
 * many times that source came before it and whether it is in a link, and put back in its placeholder after every
 * paint, so it is never drawn again while the words around it stream. A picture whose placeholder is gone is let go.
 * Each is drawn under `owner` (the words' own), never as a root of nobody's: a paint runs in an effect's callback.
 */
/**
 * `opts.keep`: whether a placeholder's source may be drawn here at all (one it refuses is never read, left empty);
 * `opts.still`: each picture only drawn, with no button to open it, as one inside a link is.
 */
/** `opts.noteTo`: where notes on each picture opened go (`LocalImage` `noteTo`), read as it is opened. */
export function inlineImages(thread: () => string, messageable: () => boolean, owner: Owner | null, wiki?: () => string, opts?: { keep?: (src: string) => boolean; still?: boolean; noteTo?: () => PictureNotesTo | undefined }) {
  const shown = new Map<string, { node: HTMLElement; alt: (a: string) => void; stop: () => void }>();
  return {
    sync(root: HTMLElement): void {
      const seen = new Map<string, number>();
      const here = new Set<string>();
      for (const host of root.querySelectorAll<HTMLElement>(IMG_HOST)) {
        const src = srcOfMarker(host.dataset.limg);
        if (src === null || (opts?.keep && !opts.keep(src))) continue;
        const n = seen.get(src) ?? 0;
        seen.set(src, n + 1);
        const linked = !!host.closest("a") || !!opts?.still;
        const key = `${n}\u0000${linked ? 1 : 0}\u0000${src}`;
        here.add(key);
        let k = shown.get(key);
        const alt = host.dataset.alt ?? "";
        if (!k) {
          const node = document.createElement("span");
          node.className = "limg-m";
          let setAlt!: (a: string) => void;
          const stop = runWithOwner(owner, () =>
            render(() => {
              const [a, set] = createSignal(alt, { ownedWrite: true });
              setAlt = (v) => set(v);
              return <LocalImage thread={thread()} src={src} alt={a()} messageable={messageable()} linked={linked} wiki={wiki?.()} noteTo={opts?.noteTo?.()} />;
            }, node),
          )!;
          k = { node, alt: setAlt, stop };
          shown.set(key, k);
        } else k.alt(alt);
        if (k.node.parentNode !== host || host.childNodes.length !== 1) host.replaceChildren(k.node);
      }
      for (const [key, k] of shown) {
        if (here.has(key)) continue;
        k.stop();
        k.node.remove();
        shown.delete(key);
      }
    },
    dispose(): void {
      for (const k of shown.values()) {
        k.stop();
        k.node.remove();
      }
      shown.clear();
    },
  };
}
