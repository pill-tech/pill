// Media an ask shows (Asks v2 review blocks, and a picture it brings), read from where it is: a picture the hub keeps
// (`sha256:`), an attachment (`pill-att://`), or a file in the asking thread's folder, read where that thread runs and
// only within the paths it may read (the hub's `files` read). Never a web address. Views showing the same thing at once
// (an ask's card and its full reading) share one read and one address. Once the last of them lets go, it is kept a
// while, bounded by bytes, so a view drawn again (a list scrolled back, a card opened again) is not read again; past
// that bound the oldest kept goes first and its address is let go. At most `MEDIA_CONCURRENCY` are read at once, the
// ones a view shows near the screen first (`priority`): an ask of many pictures never takes every read the hub gives
// this client, and one scrolled away before its turn is never read.

import { createEffect, createSignal, onCleanup, untrack, type Accessor } from "solid-js";
import { awaitPicture, detectPictureMediaType, loadPicture, pictureInMemory, pictureOnDevice, picturesOnline } from "../pictures";
import { link, read } from "../sync";
import { entryOf } from "../files/fileLinks";
import { readKept, readStart, readWhole, readWholeBlob, nodeFor, extOf, PICTURE, MEDIA, safeMediaType, KEPT_PROBE } from "../files/threadFile";
import { SVG, SVG_MOST, blobUrl, dropUrl, fileUrl, pictureType } from "../md/imageRef";
import { blobOfDataUrl } from "../deliverables/overlayStore";
import { pictureSize } from "../deliverables/library/pictureSize";
import { isCadImage, isPictureType } from "../deliverables/adapters/routing";
import { aborted, isStop, throttled, untilAborted } from "../files/progress";
import type { OnProgress, StreamProgress } from "../files/progress";
import { HELD_OVER, HELD_PROBE, HeldBack, askedLoad } from "../lowBandwidth";
import type { HeldFacts, LowBandwidthDecision } from "../lowBandwidth";
import type { DeliverableTarget } from "../deliverables/DeliverableView";
import { mediaErrorText, unavailable } from "./mediaWords";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

export { SOURCE_OFFLINE, mediaErrorText, unavailable } from "./mediaWords";

export type MediaKind = "image" | "video" | "pdf" | "audio";

const HASH = /^sha256:[0-9a-f]{64}$/i;
const ATT = /^pill-att:\/\/([A-Za-z0-9_]+)\/?$/;
/** Any `scheme:` but the two the hub keeps: never read. */
const SCHEME = /^[a-z][a-z0-9+.-]+:/i;

const AUDIO = new Set(["mp3", "wav", "m4a", "ogg", "oga", "opus", "flac", "aac", "weba"]);
const VIDEO = new Set(["mp4", "webm", "mov", "m4v"]);
const IMAGE = new Set(["png", "jpg", "jpeg", "gif", "webp", "svg", "avif"]);

/**
 * What a block's media is: as it says, else by its type, else by its name's ending (as the hub tells it). None for a CAD
 * drawing typed as a picture, even where the block says picture (the hub says so of any `image/` type): no browser draws
 * one.
 */
export function mediaKindOf(m: { src?: unknown; media_kind?: unknown; mime?: unknown }): MediaKind | null {
  const said = typeof m.media_kind === "string" ? m.media_kind : "";
  if (said === "video" || said === "pdf" || said === "audio") return said;
  const mime = typeof m.mime === "string" ? m.mime.toLowerCase() : "";
  if (isCadImage(mime)) return null;
  if (said === "image") return said;
  if (mime.startsWith("image/")) return "image";
  if (mime.startsWith("video/")) return "video";
  if (mime.startsWith("audio/")) return "audio";
  if (mime === "application/pdf") return "pdf";
  const src = typeof m.src === "string" ? m.src : "";
  if (HASH.test(src)) return "image";
  const ext = (src.split(/[?#]/)[0]!.split(".").pop() ?? "").toLowerCase();
  if (IMAGE.has(ext)) return "image";
  if (VIDEO.has(ext)) return "video";
  if (AUDIO.has(ext)) return "audio";
  if (ext === "pdf") return "pdf";
  return null;
}

/**
 * What a type says a piece of media is: a picture, a clip, a recording or a PDF; else null. For a kept file whose block
 * says neither (`pill-att://` alone), told once its bytes are read (`useAskMedia`'s `kind`).
 */
export function mediaKindFromMime(mime: string | null | undefined): MediaKind | null {
  const t = (mime ?? "").toLowerCase().split(";")[0]!.trim();
  if (isPictureType(t)) return "image";
  if (t.startsWith("video/")) return "video";
  if (t.startsWith("audio/")) return "audio";
  if (t === "application/pdf") return "pdf";
  return null;
}

/** Why a `src` is not read at all (`mayShow`): asking again changes nothing. Two words, as a row's own faults. */
export const NOT_SHOWN = (): string => t("inbox.media.unsupported");

/** Whether a `src` is one an ask may show: a kept picture, an attachment or a path; never a web address or a script. */
export function mayShow(src: string): boolean {
  const s = src.trim();
  if (!s || s.includes("\0")) return false;
  if (HASH.test(s) || ATT.test(s)) return true;
  return !SCHEME.test(s);
}

/** What a piece of media is called on screen: its title, else its file's name; never a hash or an attachment's id. */
export function mediaName(m: { src?: unknown; title?: unknown }, fallback = t("inbox.media.picture")): string {
  const title = typeof m.title === "string" ? m.title.trim() : "";
  if (title) return title;
  const src = typeof m.src === "string" ? m.src : "";
  if (HASH.test(src) || ATT.test(src)) return fallback;
  return src.split("/").pop() || fallback;
}

/**
 * What a piece of media is called on screen, and in the notes on it: its title, else its caption, else its file's name
 * (`mediaName`). The hub names a file it keeps for an ask by its file's name when the ask gave neither.
 */
export function mediaTitle(m: { src?: unknown; title?: unknown; caption?: unknown }, fallback = t("inbox.media.picture")): string {
  const caption = typeof m.caption === "string" ? m.caption.trim() : "";
  const title = typeof m.title === "string" ? m.title.trim() : "";
  return title || caption || mediaName(m, fallback);
}

/** What a piece of media of a kind is called when nothing names it: a clip, a recording, a document, a picture. */
export function mediaFallback(kind: MediaKind | null): string {
  return kind === "video" ? t("inbox.media.clip") : kind === "audio" ? t("inbox.media.recording") : kind === "pdf" ? t("inbox.media.document") : t("inbox.media.picture");
}

/**
 * What a piece of media of a kind is called wherever it goes: on screen, over the overlay that opens it, and as the
 * file it downloads as (`mediaTitle`: its title, else its caption, else its file's name, else its kind's word).
 */
export function mediaLabel(m: { src?: unknown; title?: unknown; caption?: unknown }, kind: MediaKind | null): string {
  return mediaTitle(m, mediaFallback(kind));
}

const said = (v: unknown): string => (typeof v === "string" ? v : "");

/** A file the hub keeps, by its address (`pill-att://<id>`). */
export const ATT_SRC = /^pill-att:\/\/(att_[0-9A-Za-z]+)\/?$/;
/** A picture the hub keeps by its hash. */
export const HASH_SRC = /^sha256:[0-9a-f]{64}$/i;

/**
 * The type a piece of media is opened as: its asker's when that is one shown here; else what its bytes told once read
 * (a generic `application/octet-stream` never hides a PDF the hub told); else whatever its asker said.
 */
export const saidOrTold = (m: { mime?: unknown }, told: string | null): string | null => safeMediaType(said(m.mime))?.mime ?? told ?? (said(m.mime).trim() || null);

/**
 * What the overlay opens for a piece of media, never read whole here first: a file in the asking thread's folder on its
 * machine (`node`), an attachment the hub keeps (`artifact`), or a picture the hub keeps by its hash, from the `data:`
 * address that shows it already (`url`, made a file by `fromDataUrl`). Null when it can't be opened from here. Called
 * as it is on screen (`mediaLabel`): its title, else its caption, else its file's name, never "Picture" for a kept file
 * a caption names; a kept or local file is saved by that name too.
 */
export function mediaTarget(
  m: { src?: unknown; title?: unknown; caption?: unknown; media_kind?: unknown; mime?: unknown },
  url: string | null,
  thread: string | null,
  fromDataUrl: (url: string) => Blob | null,
  told: MediaKind | null = null,
  toldMime: string | null = null,
): DeliverableTarget | null {
  const src = said(m.src).trim();
  const k = mediaKindOf(m) ?? told;
  const name = mediaLabel(m, k);
  // A picture or a clip already read here opens from the bytes that show it: at once, never read again.
  const read = k !== "pdf" ? askMediaBytes(url) : null;
  if (read) return { kind: "local", blob: read.type ? read : new Blob([read], { type: mimeOf(src, k, saidOrTold(m, toldMime)) }), name };
  const att = ATT_SRC.exec(src);
  const type = (saidOrTold(m, toldMime) ?? "").toLowerCase();
  if (att) return { kind: "artifact", attachment: att[1]!, name, ...(type ? { mime: type } : k === "pdf" ? { mime: "application/pdf" } : {}), thread };
  if (HASH_SRC.test(src)) {
    const blob = url ? fromDataUrl(url) : null;
    return blob ? { kind: "local", blob, name } : null;
  }
  if (!src || !mayShow(src) || !thread) return null;
  // The thread's node when the copy holds its row; else none, and the hub reads it where the thread runs.
  return { kind: "node", node: nodeFor(thread), path: src, thread };
}

/**
 * What notes on a piece of media are anchored to (`noteSinkOf`'s `subjectName`): a file the hub keeps by its own
 * address (`pill-att://`, `sha256:`), so two untitled ones never share their pins; a file where its thread runs by its
 * name, as its notes always were.
 */
export function mediaSubject(m: { src?: unknown; title?: unknown }, fallback = t("inbox.media.picture")): string {
  const src = typeof m.src === "string" ? m.src.trim() : "";
  return HASH.test(src) || ATT.test(src) ? src : mediaName(m, fallback);
}

/**
 * The type a file in the thread's folder is read as: by its name's ending; with none, the type its asker gave when it is
 * one shown here (`safeMediaType`: never a page, never an SVG), so a browser plays an untyped recording (Safari refuses
 * one with no type).
 */
export const mimeOf = (path: string, kind: MediaKind | null, said?: string | null): string => {
  const e = extOf(path);
  const own = entryOf(PICTURE, e) ?? entryOf(MEDIA, e)?.mime;
  if (own) return own;
  const given = e ? null : safeMediaType(said);
  return given?.mime ?? (kind === "pdf" ? "application/pdf" : "application/octet-stream");
};

/** The most bytes anything is read for, to show in place, unless a view asks for less (as `readWhole` reads). */
const READ_MOST = 32 << 20;
/** The most bytes kept once no view shows them, and how many things: a phone holds several cards' pictures at once. */
export const KEEP_MOST = 24 << 20;
const KEEP_COUNT = 32;
/**
 * The most reads of media at once: half the reads the hub runs for a client at once, so the rest of the app (the
 * sidebar, a file, a thread) is never kept waiting behind an ask's pictures.
 */
export const MEDIA_CONCURRENCY = 4;
/** How soon a view wants what it shows: `high` near the screen (or unknown), `low` further away. */
export type MediaPriority = "high" | "low";

/**
 * What a file or an attachment was read into, shared by every view that shows it at once (an ask's card and its full
 * reading): read once; once the last view showing it lets go, kept (`kept`) until the bound pushes it out.
 */
interface Shared {
  key: string;
  refs: number;
  url: string | null;
  bytes: number;
  /**
   * What it was read as: a kept file a block says nothing of (`pill-att://` alone) is told by its bytes. Kept with it,
   * so every view sharing it, and one drawn again from `kept`, knows it too. A PDF is told and never read (`url` null).
   */
  kind: MediaKind | null;
  mime: string | null;
  /** Kept by the shared picture cache (`pictures.ts`): never kept here too once no view shows it. */
  cached: boolean;
  wait: Promise<string>;
  /** How soon it is wanted: the sooner of the views that asked for it. */
  priority: MediaPriority;
  /** Starts its read: set while it waits its turn (`waiting`), gone once it has it. */
  start: (() => void) | null;
  /** Asked for by a person while media is held: how far it has got, and how to stop it. Null for any other, and once it ends. */
  asked: Asked | null;
}
interface Asked {
  progress: Accessor<StreamProgress | null>;
  stop: () => void;
}
/** How a read asked for is followed. */
interface Following {
  onProgress: OnProgress;
  signal: AbortSignal;
}
const shared = new Map<string, Shared>();
/** Reads waiting their turn, by how soon they are wanted, oldest first; and how many run now. */
const waiting: Record<MediaPriority, Shared[]> = { high: [], low: [] };
let running = 0;
/** What reads run now, and wait their turn: for the tests. */
export const mediaReads = () => ({ running, waiting: waiting.high.length + waiting.low.length });

/** Starts the reads that wait, the sooner wanted first, while fewer than `MEDIA_CONCURRENCY` run. */
function pump(): void {
  while (running < MEDIA_CONCURRENCY) {
    const next = waiting.high.shift() ?? waiting.low.shift();
    if (!next) return;
    next.start?.();
  }
}

/** Takes it out of the reads that wait, if it waits. */
function unqueue(e: Shared): boolean {
  const line = waiting[e.priority];
  const at = line.indexOf(e);
  if (at < 0) return false;
  line.splice(at, 1);
  return true;
}

/** A read that waits, now wanted soon (its view scrolled near): it goes ahead of every one wanted later. */
function promote(e: Shared): void {
  if (e.priority === "high" || !e.start || !unqueue(e)) return;
  e.priority = "high";
  waiting.high.push(e);
}
/** What no view shows now, kept a while: oldest first. */
const kept = new Map<string, Shared>();
let keptBytes = 0;

/**
 * The bytes behind each address this module made, while it holds it: a picture already drawn opens full size from them
 * (the Deliverable Overlay), never read again. `connect-src` takes no `blob:` address, so they are kept here. An SVG's
 * `data:` address is its bytes already: held as `null` and read back from the address itself (`blobOfDataUrl`, as a
 * picture the hub keeps by its hash is): never held as a Blob; made only on open.
 */
const bytesByUrl = new Map<string, Blob | null>();
/** The bytes an address this module made shows, while it is held (shown or kept). */
export function askMediaBytes(url: string | null | undefined): Blob | null {
  if (!url || !bytesByUrl.has(url)) return null;
  return bytesByUrl.get(url) ?? (url.startsWith("data:") ? blobOfDataUrl(url) : null);
}

/**
 * An address a read made, kept with the bytes behind it. A read stopped meanwhile (`follow`) makes none: an answer that
 * comes in one piece comes all the same, and nobody would let go of its address.
 */
function addressOf(follow: Following | undefined, make: () => string, bytes: Blob | null): string {
  if (follow?.signal.aborted) throw aborted();
  const url = make();
  bytesByUrl.set(url, bytes);
  return url;
}
/** Lets go of an address this module made, and of the bytes behind it. */
function dropAddress(url: string): void {
  bytesByUrl.delete(url);
  dropUrl(url);
}

/** How many addresses this module made are held now (shown or kept): for the tests. */
let held = 0;
export const heldUrls = () => held;
/** What is kept now that no view shows: for the tests. */
export const keptMedia = () => ({ count: kept.size, bytes: keptBytes });

/** Lets go of it outright: no view shows it and it is kept no more. */
function drop(e: Shared): void {
  if (shared.get(e.key) === e) shared.delete(e.key);
  if (kept.get(e.key) === e) {
    kept.delete(e.key);
    keptBytes -= e.bytes;
  }
  if (e.url) {
    if (e.url.startsWith("blob:")) held -= 1;
    dropAddress(e.url);
    e.url = null;
  }
}

/** Keeps what no view shows now, newest last; the oldest go while more than the bound is kept. */
function keep(e: Shared): void {
  if (e.cached || e.bytes > KEEP_MOST || shared.get(e.key) !== e) return drop(e);
  kept.set(e.key, e);
  keptBytes += e.bytes;
  while (keptBytes > KEEP_MOST || kept.size > KEEP_COUNT) drop(kept.values().next().value!);
}

/** Lets go of a read that waits its turn and that no view wants any more: it is never started. */
function cancel(e: Shared): void {
  if (!e.start || !unqueue(e)) return;
  e.start = null;
  if (shared.get(e.key) === e) shared.delete(e.key);
}

/**
 * Lets go of everything kept that no view shows, and of any read waiting its turn that no view wants: for the tests,
 * and for a client that signs out.
 */
export function flushAskMedia(): void {
  heldKnown.clear();
  for (const e of [...kept.values()]) drop(e);
  for (const e of [...waiting.high, ...waiting.low]) if (e.refs <= 0) cancel(e);
}

/**
 * Takes a share of what `key` names: kept, it is shown again; else read with `load` when no view holds it yet, in its
 * turn (`pump`), as soon as `priority` says. One already waiting its turn is wanted sooner if this view wants it soon.
 */
/**
 * What a read gives: its address, its size, and what it was read as (`kind` `pdf` with no address: told, not read).
 * `cached`: an address the shared picture cache holds.
 */
type Got = { url: string | null; bytes: number; kind?: MediaKind | null; mime?: string | null; cached?: boolean };

function take(key: string, load: (follow?: Following) => Promise<Got | null>, priority: MediaPriority = "high", asks = false): Shared {
  let e = shared.get(key);
  if (e && kept.get(key) === e) {
    kept.delete(key);
    keptBytes -= e.bytes;
  }
  if (e) {
    if (priority === "high") promote(e);
    // Asked for while it waited its turn: it waits no more.
    if (asks && e.start && unqueue(e)) e.start();
  } else {
    let ended = () => {};
    const entry: Shared = { key, refs: 0, url: null, bytes: 0, kind: null, mime: null, cached: false, wait: Promise.resolve(""), priority, start: null, asked: null };
    let follow: Following | undefined;
    if (asks) {
      const [progress, setProgress] = createSignal<StreamProgress | null>(null, { ownedWrite: true });
      const said = throttled((p) => void setProgress(p));
      const ctl = new AbortController();
      follow = { onProgress: said, signal: ctl.signal };
      const stop = () => {
        if (shared.get(key) === entry) shared.delete(key);
        ctl.abort();
      };
      const forget = askedLoad(stop);
      entry.asked = { progress, stop };
      ctl.signal.addEventListener("abort", () => (said.stop(), forget()), { once: true });
      ended = () => (said.stop(), forget(), (entry.asked = null));
    }
    // A read let go before its turn (`cancel`) never settles: no view waits for it any more.
    entry.wait = new Promise<string>((resolve, reject) => {
      entry.start = () => {
        entry.start = null;
        running += 1;
        // Whatever `load` returns (a promise or not) or throws, the turn is given back once it settles; started at
        // once, not a tick later, so a read asked for is on its way as soon as it has its turn.
        let read: Promise<Got | null>;
        try {
          read = Promise.resolve(follow ? untilAborted(load(follow), follow.signal, (got) => void (got?.url && !got.cached && dropAddress(got.url))) : load());
        } catch (err) {
          read = Promise.reject(err);
        }
        read
          .then(
            (got) => {
              if (!got || (!got.url && got.kind !== "pdf")) {
                if (shared.get(key) === entry) shared.delete(key);
                // No words of its own: each view says it in its kind's (`unavailable`).
                throw new Error();
              }
              entry.url = got.url;
              entry.bytes = got.bytes;
              entry.kind = got.kind ?? null;
              entry.mime = got.mime ?? null;
              entry.cached = got.cached ?? false;
              if (got.url?.startsWith("blob:")) held += 1;
              // Every view let it go while it was read: kept, as anything no view shows.
              if (entry.refs === 0) keep(entry);
              return got.url ?? "";
            },
            (err: unknown) => {
              // Failed: the next view to ask reads it again.
              if (shared.get(key) === entry) shared.delete(key);
              throw err;
            },
          )
          .finally(() => {
            running -= 1;
            ended();
            pump();
          })
          .then(resolve, reject);
      };
    });
    shared.set(key, entry);
    // One asked for starts at once, never behind what loads by itself.
    if (asks) entry.start?.();
    else waiting[priority].push(entry);
    e = entry;
  }
  e.refs += 1;
  pump();
  return e;
}

/**
 * Gives a share back: the last one keeps it a while (`keep`); one still being read is kept once read (`take`); one
 * still waiting its turn is never read (`cancel`).
 */
function give(e: Shared): void {
  e.refs -= 1;
  if (e.refs > 0) return;
  if (e.url || e.kind) keep(e);
  else cancel(e);
}

/** What `useAskMedia` says of media held in low-bandwidth mode (`lowBandwidth.ts`). */
export interface HeldMedia {
  /** Held until asked for, or being read as asked: what is known of it (`size` null: nothing yet). Null when it is neither. */
  facts: Accessor<HeldFacts | null>;
  /** It is being read as asked: how far it has got, null while nothing is known. Undefined when it is not. */
  progress: Accessor<StreamProgress | null | undefined>;
  /** A person asked for it (Load, and Retry of one that failed). */
  load: () => void;
  /** Held again, its read stopped. */
  cancel: () => void;
}
const UNKNOWN: HeldFacts = { size: null };
/** What the first bytes of those held said, by what they name, so a view drawn again does not read them again. */
const heldKnown = new Map<string, HeldFacts & { kind: MediaKind | null; mime: string | null }>();

/**
 * Reads media an ask shows, for the thread that asked: its address once read (an address this view shares is given
 * back when the source changes or the view goes), or why not. `most`: the most bytes a file is read for; left out, as
 * much as `READ_MOST`. `type`: what a file whose name has no ending
 * is, as its asker said (`mimeOf`). `priority`: how soon this view wants it (`high`, near the screen, unless said);
 * read in its turn, at most `MEDIA_CONCURRENCY` at once. `hold`: a share of what shows now for something that outlives
 * this view (Review), and how to give it back; nothing to give back for an address this module does not make. `retry`:
 * reads again what could not be read, at once, without waiting for the line to open again. `kind` and `mime`: what it
 * was read as, once read; a kept file a block says nothing of (`pill-att://` alone) is told by its bytes, a PDF by its
 * first piece and never read further (`kind` `pdf`, `url` null). Null before then, and for what is not read so.
 *
 * `spares`: in low-bandwidth mode, whether what is over `HELD_OVER` is held until asked for (`held`): only its first bytes
 * are read, which say what it is and how large. Null: not known yet, and nothing is read. One the hub keeps by its hash has
 * no part of it to read: it is drawn where this device has it, else held with nothing known of it.
 *
 * A picture the hub keeps by its hash is read the same way, through the shared picture cache: drawn from the device
 * with no line; not there and no line, Source offline until the line opens; and one whose read was given up on is
 * drawn as soon as it comes after all, whoever asked.
 */
export function useAskMedia(
  thread: Accessor<string | null>,
  src: Accessor<string | null>,
  kind: Accessor<MediaKind | null> = () => null,
  most: Accessor<number | undefined> = () => undefined,
  type: Accessor<string | null | undefined> = () => null,
  priority: Accessor<MediaPriority> = () => "high",
  spares: LowBandwidthDecision = NEVER_SPARES,
): { held: HeldMedia; url: Accessor<string | null>; kind: Accessor<MediaKind | null>; mime: Accessor<string | null>; why: Accessor<string>; hold: () => () => void; retry: () => void } {
  const [url, setUrl] = createSignal<string | null>(null, { ownedWrite: true });
  const [resolvedKind, setResolvedKind] = createSignal<MediaKind | null>(null, { ownedWrite: true });
  const [resolvedMime, setResolvedMime] = createSignal<string | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  // Asked again by the person (`retry`): read again, as when the line opens again.
  const [again, setAgain] = createSignal(0, { ownedWrite: true });
  // Low-bandwidth mode: what is held, and whether a person asked for what this view shows (`askedFor`).
  const [facts, setFacts] = createSignal<HeldFacts | null>(null, { ownedWrite: true });
  const [following, setFollowing] = createSignal<Accessor<StreamProgress | null> | null>(null, { ownedWrite: true });
  let askedFor = false;
  let sourceOf = "";
  // The share this view holds, to give back; a kept picture's address belongs to the shared picture cache.
  let owned: Shared | null = null;
  let asked = 0;
  // What is shown now, by what it was read from: a line opening again (`link`) reads again only what is not shown.
  // One that could not be read is asked for again only then, or for something else: never because what shows it was
  // drawn again (its ask changed around it).
  let shown = "";
  let got = false;
  let tried: number | null = null;
  let triedAgain = 0;
  let triedUp = true;
  // A picture the hub keeps by its hash whose read came to nothing: said again as the line goes.
  let failed = false;
  // Stops waiting for a picture the hub keeps by its hash (`awaitPicture`).
  let stopWaiting: (() => void) | null = null;
  const letGo = () => {
    if (owned) {
      give(owned);
      owned = null;
    }
  };
  const unwait = () => {
    stopWaiting?.();
    stopWaiting = null;
  };
  onCleanup(() => {
    asked += 1;
    unwait();
    letGo();
  });
  const hold = (): (() => void) => {
    const e = owned;
    if (!e?.url) return () => {};
    e.refs += 1;
    let given = false;
    return () => {
      if (given) return;
      given = true;
      give(e);
    };
  };
  const retry = () => {
    if (!got && why() && why() !== NOT_SHOWN()) setAgain((n) => n + 1);
  };
  // Scrolled near the screen while its read waits its turn: it goes ahead of those further away.
  createEffect(
    () => priority(),
    (p) => {
      if (p === "high" && owned) promote(owned);
    },
  );
  createEffect(
    // `up`: for a picture the hub keeps by its hash alone, which is asked for only while the status says the line is
    // open; that may be said a moment after `link` counts it.
    () => [thread(), src(), kind(), most(), type(), link(), again(), HASH.test((src() ?? "").trim()) ? picturesOnline() : true, spares()] as const,
    ([t, s, k, m, said, line, n, up]) => {
      // Something else shown here is decided for itself, and nobody asked for it.
      const source = JSON.stringify([t, s]);
      if (source !== sourceOf) {
        if (sourceOf) spares.again();
        sourceOf = source;
        askedFor = false;
      }
      const decided = askedFor ? true : untrack(spares);
      // Whether this line holds things back is not known yet: nothing is read until it is.
      if (decided === null) return;
      const key = JSON.stringify([t, s, k, m ?? null, said ?? null, ...(decided ? [askedFor ? "asked" : "held"] : [])]);
      if (key === shown && (got || (line === tried && n === triedAgain && (triedUp || !up)))) {
        // The line went while it was read, which fails the read a moment before the status says so: not the picture's
        // fault, and read again once the line is back.
        if (!got && !up) {
          triedUp = false;
          if (failed) setWhy(mediaErrorText(new Error("not connected"), k));
        }
        return;
      }
      tried = line;
      triedAgain = n;
      triedUp = up;
      shown = key;
      got = false;
      failed = false;
      const mine = ++asked;
      unwait();
      letGo();
      setUrl(null);
      setResolvedKind(null);
      setResolvedMime(null);
      setWhy("");
      setFacts(null);
      setFollowing(null);
      if (!s) return;
      const at = s.trim();
      if (!mayShow(at)) return void setWhy(NOT_SHOWN());
      const holds = decided && !askedFor;
      const heldKey = JSON.stringify([t, at]);
      const fail = (e: unknown) => {
        if (mine !== asked) return;
        // Stopped where else it is shown: held again here too.
        if (askedFor && isStop(e)) return void heldAgain();
        setFollowing(null);
        // Down for the line alone, one nobody asked for decides again on the next.
        if (!askedFor && lineWent(e)) spares.again();
        setWhy(mediaErrorText(e, k));
      };
      /** Held: what is known of it said, what it is told beside it. */
      const keepBack = (known: (HeldFacts & { kind: MediaKind | null; mime: string | null }) | null) => {
        got = true;
        setFacts(known ?? UNKNOWN);
        if (known) (setResolvedKind(known.kind), setResolvedMime(known.mime));
      };
      if (decided && askedFor) {
        setFacts(heldKnown.get(heldKey) ?? UNKNOWN);
        setFollowing(() => NOTHING_YET);
      }
      if (HASH.test(at)) {
        // Kept by the shared picture cache, which holds its address.
        const show = (u: string) => {
          if (mine !== asked || got) return;
          got = true;
          spares.keep();
          unwait();
          setWhy("");
          setFacts(null);
          setFollowing(null);
          setUrl(u);
        };
        const now = pictureInMemory(at);
        if (now) return show(now);
        if (holds) {
          setFacts(UNKNOWN);
          // This device may have it all the same: then nothing is asked of the hub.
          void pictureOnDevice(at).then((u) => {
            if (mine !== asked) return;
            if (!u) return keepBack(null);
            setFacts(null);
            show(u);
          });
          return;
        }
        // Read by another surface, or after its own read was given up on: drawn all the same. A read of it still
        // waiting its turn here is then not needed.
        stopWaiting = awaitPicture(at, (u) => {
          if (mine !== asked || got) return;
          show(u);
          letGo();
        });
        const share = take(
          JSON.stringify(["picture", at]),
          () =>
            loadPicture(at).then((u): Got | null => {
              if (u) return { url: u, bytes: u.length, cached: true };
              // Not on the device, and no line to ask the hub on: not its fault, and read again once there is one.
              if (!untrack(picturesOnline)) throw new Error("not connected");
              return null;
            }),
          untrack(priority),
        );
        owned = share;
        share.wait.then(show).catch((e: unknown) => {
          if (mine !== asked || got) return;
          letGo();
          failed = true;
          fail(untrack(picturesOnline) ? e : new Error("not connected"));
        });
        return;
      }
      const att = ATT.exec(at);
      // An attachment the hub keeps is read for the member with no thread too; a file only where its thread runs.
      if (!t && !att) return void setWhy(unavailable(k));
      const mime = mimeOf(at, k, said);
      // The thread's node when the copy holds its row; else none, and the hub reads it where the thread runs.
      const node = t ? nodeFor(t) : null;
      const load: (follow?: Following) => Promise<Got | null> = att
        ? (follow) => {
            const id = att[1]!;
            const on = t ? { thread: t } : {};
            // A picture (or a kept file a block says nothing of): its drawable copy first, its bytes telling its type.
            const picture = (): Promise<Got> =>
              read<{ bytes_b64?: unknown; media_type?: unknown }>("attachment.picture", { attachment: id, ...on }).then((res) => {
                if (typeof res?.bytes_b64 !== "string") throw new Error();
                const given = safeMediaType(typeof res.media_type === "string" ? res.media_type : null);
                const type = detectPictureMediaType(res.bytes_b64) ?? (given?.media === "image" ? given.mime : null) ?? (k === "image" ? "application/octet-stream" : null);
                // Its bytes say nothing a browser draws, and the block never said it was a picture: read it as a file.
                if (!type) throw new Error();
                const bytes = Uint8Array.from(atob(res.bytes_b64), (c) => c.charCodeAt(0));
                // One copy of the picture: the Blob it is drawn from is the one kept for whoever opens it.
                const blob = new Blob([bytes as BlobPart], { type });
                const url = addressOf(follow, () => (type === SVG ? fileUrl(bytes, type) : blobUrl(blob, type)), blob);
                return { url, bytes: bytes.length, kind: "image", mime: type };
              });
            // A clip, a recording, a PDF, or a kept file with no drawable copy: its first piece says what it is (the hub
            // tells its type by its bytes) and how large. A PDF is read no further (it opens in the overlay, read by
            // range there); one that is not shown here costs that one small read.
            const file = (): Promise<Got | null> => {
              let type: string | null = null;
              let as: MediaKind | null = null;
              const cap = m ?? READ_MOST;
              // What the hub told by its bytes; only a file it could not tell (`application/octet-stream`) is read as its
              // asker typed it, else as the block said (a clip or a recording). One the hub told as something not shown
              // here (a zip, a page) is never read further.
              const tell = (hubSaid: string): [string | null, MediaKind | null] => {
                const own = hubSaid.toLowerCase().split(";")[0]!.trim();
                if (own === SVG) return [SVG, "image"];
                const told = safeMediaType(own)?.mime ?? null;
                if (told) return [told, mediaKindFromMime(told)];
                if (own && own !== "application/octet-stream") return [null, null];
                const given = safeMediaType(said)?.mime ?? null;
                if (given) return [given, mediaKindFromMime(given)];
                return [null, k === "video" || k === "audio" ? k : null];
              };
              return readKept(t, id, {
                ...(follow ? { onProgress: follow.onProgress, stopped: () => follow.signal.aborted } : { probeLength: KEPT_PROBE }),
                more: (head) => {
                  [type, as] = tell(head.mime);
                  const fits = (most: number) => head.size === null || head.size <= most;
                  if (as === "video" || as === "audio") return fits(cap);
                  if (as === "image") return type === SVG ? fits(Math.min(SVG_MOST, cap)) : !/^image\/hei[cf]/.test(type ?? "") && fits(cap);
                  return false;
                },
              }).then(async (got): Promise<Got | null> => {
                // `more` is asked only when the first piece is not all of it: a small file is told here instead.
                if (as === null && type === null) [type, as] = tell(got.mime);
                const told = as as MediaKind | null;
                if (told === "pdf") return { url: null, bytes: 0, kind: "pdf", mime: "application/pdf" };
                // Read whole, and no larger than it may be (a hub that said no size, or less than it gave).
                if (!told || !got.complete || !got.blob.size || got.blob.size > cap) return null;
                if (told === "image") {
                  if (type === SVG) {
                    if (got.blob.size > SVG_MOST) return null;
                    const data = new Uint8Array(await got.blob.arrayBuffer());
                    // An SVG's address is `data:`, never `blob:` (`md/imageRef.ts`).
                    const url = addressOf(follow, () => fileUrl(data, SVG), null);
                    return { url, bytes: data.length, kind: "image", mime: SVG };
                  }
                  const head = new Uint8Array(await got.blob.slice(0, PICTURE_HEAD).arrayBuffer());
                  const sniffed = pictureType({ kind: "att", id, name: "" }, head);
                  if (!sniffed || sniffed === SVG || /^image\/hei[cf]/.test(sniffed)) return null;
                  const url = addressOf(follow, () => blobUrl(got.blob, sniffed), got.blob.type === sniffed ? got.blob : got.blob.slice(0, got.blob.size, sniffed));
                  return { url, bytes: got.blob.size, kind: "image", mime: sniffed };
                }
                const typed = type ?? "application/octet-stream";
                const url = addressOf(follow, () => blobUrl(got.blob, typed), got.blob.type === typed ? got.blob : got.blob.slice(0, got.blob.size, typed));
                return { url, bytes: got.blob.size, kind: told, mime: typed };
              });
            };
            if (k === "video" || k === "audio" || k === "pdf") return file();
            // Asked for: its own bytes, how far they have got said; what a browser draws only from the hub's copy (a phone's
            // photo, known to be one from its first bytes or told so here), from that. Stopped, nothing more is asked for.
            if (follow && heldKnown.get(heldKey)?.heic) return picture();
            if (follow)
              return file().then((got) => {
                if (!got && follow.signal.aborted) throw aborted();
                return got ?? picture();
              });
            // Its drawable copy first; one the hub does not serve so (an SVG, a picture it made no preview of, one larger
            // than it serves), or a kept file a block says nothing of: its bytes, read as the file it is.
            return picture().catch(() => file());
          }
        : mime === SVG
          ? // An SVG's address is `data:`, never `blob:` (`md/imageRef.ts`).
            (follow) =>
              (follow ? bytesFollowed(t!, at, node, Math.min(SVG_MOST, m ?? SVG_MOST), follow) : readWhole(t!, at, Math.min(SVG_MOST, m ?? SVG_MOST), node)).then(({ data }) => {
                const url = addressOf(follow, () => fileUrl(data, mime), null);
                return { url, bytes: data.length };
              })
          : // Read a piece at a time into a Blob, typed as it is shown: never a second copy of it in the page.
            (follow) =>
              readWholeBlob(t!, at, { node, most: m ?? READ_MOST, ...(follow ?? {}) }).then(({ blob }) => {
                // As read: whoever opens it types it by its name (`holdLocalFile`), as the overlay does.
                const url = addressOf(follow, () => blobUrl(blob, mime), blob);
                return { url, bytes: blob.size };
              });
      // An attachment read as the block says it is (a picture, a clip, a recording, or nothing said): each its own read.
      const whole = JSON.stringify([t, node, at, att ? ["att", k] : mime, att && k !== "video" && k !== "audio" ? null : (m ?? null)]);
      const there = shared.get(whole);
      if (holds && there?.asked) {
        // Asked for already, here or where it is shown too, and still on its way: it says how far, as it did.
        askedFor = true;
        shown = JSON.stringify([...(JSON.parse(key) as unknown[]).slice(0, -1), "asked"]);
        setFacts(heldKnown.get(heldKey) ?? UNKNOWN);
      }
      const starts = holds && !there;
      if (starts) {
        const known = heldKnown.get(heldKey);
        if (known) return keepBack(known);
        setFacts(UNKNOWN);
      }
      const share = starts ? take(JSON.stringify(["start", whole]), () => startOf(t, at, att?.[1] ?? null, node, k, mime, said ?? null), untrack(priority)) : take(whole, load, untrack(priority), askedFor);
      owned = share;
      if (share.asked) {
        const { progress } = share.asked;
        setFollowing(() => progress);
      }
      share.wait
        .then((u) => {
          if (mine !== asked) return;
          got = true;
          spares.keep();
          setFacts(null);
          setFollowing(null);
          setResolvedKind(share.kind);
          setResolvedMime(share.mime);
          setUrl(u || null);
        })
        .catch((e: unknown) => {
          if (mine !== asked) return;
          // Failed: given back, so a read again (`link`) asks anew.
          letGo();
          if (e instanceof HeldBack) {
            const known = heldKnown.get(heldKey);
            return keepBack(known ?? { ...e.facts, kind: null, mime: null });
          }
          if (!askedFor) setFacts(null);
          fail(e);
        });
    },
  );
  const heldAgain = () => {
    asked += 1;
    askedFor = false;
    got = true;
    // As a view that held it from the start keeps it: nothing reads it until it is asked for.
    shown = shown.replace(/"asked"\]$/, '"held"]');
    letGo();
    unwait();
    setWhy("");
    setFollowing(null);
    if (!untrack(facts)) setFacts(UNKNOWN);
  };
  const held: HeldMedia = {
    facts,
    progress: () => {
      const f = following();
      return f ? f() : undefined;
    },
    load: () => {
      askedFor = true;
      got = false;
      setWhy("");
      setFollowing(() => NOTHING_YET);
      setAgain((n) => n + 1);
    },
    cancel: () => {
      const share = owned;
      heldAgain();
      share?.asked?.stop();
    },
  };
  return { held, url, kind: resolvedKind, mime: resolvedMime, why, hold, retry };
}

const NOTHING_YET = () => null;
const NEVER_SPARES: LowBandwidthDecision = Object.assign(() => false, { keep: () => {}, again: () => {} });
/** Whether a read failed because this device's line went, not for the file (`sync.ts` `lineDown`). */
const lineWent = (e: unknown): boolean => ["offline", "the line dropped", "not connected"].includes(e instanceof Error ? e.message : "");

/** A machine's file read as asked, how far it has got said: all its bytes in one piece. */
async function bytesFollowed(thread: string, path: string, node: string | null, most: number, follow: Following): Promise<{ data: Uint8Array }> {
  const { blob } = await readWholeBlob(thread, path, { node, most, ...follow });
  return { data: new Uint8Array(await blob.arrayBuffer()) };
}

/**
 * The start of a piece of media, for low-bandwidth mode: all of it where it is at most `HELD_OVER`, a PDF told and read no
 * further (it opens in the overlay), else held by what its first `HELD_PROBE` bytes say of it.
 */
async function startOf(thread: string | null, at: string, att: string | null, node: string | null, kind: MediaKind | null, mime: string, said: string | null): Promise<Got | null> {
  const id = JSON.stringify([thread, at]);
  const back = (size: number | null, head: Uint8Array, as: MediaKind | null, type: string | null, name = "", heic = false): never => {
    const px = as === "image" ? pictureSize(head) : null;
    const facts: HeldFacts = { size, ...(px ? { w: px.w, h: px.h } : {}), ...(name ? { name } : {}), ...(heic ? { heic } : {}) };
    heldKnown.delete(id);
    heldKnown.set(id, { ...facts, kind: as, mime: type });
    if (heldKnown.size > 256) heldKnown.delete(heldKnown.keys().next().value!);
    throw new HeldBack(facts);
  };
  if (!att) {
    const got = await readStart(thread, at, { node, probe: HELD_PROBE, most: HELD_OVER });
    if (!got.all) return back(got.size, got.head, kind, null);
    if (mime === SVG) {
      const url = fileUrl(got.all, mime);
      bytesByUrl.set(url, null);
      return { url, bytes: got.all.length };
    }
    const blob = new Blob([got.all as BlobPart]);
    const url = blobUrl(blob, mime);
    bytesByUrl.set(url, blob);
    return { url, bytes: blob.size };
  }
  const got = await readKept(thread, att, { probeLength: HELD_PROBE, more: (h) => h.size !== null && h.size <= HELD_OVER && !/^image\/hei[cf]/i.test(h.mime) && h.mime !== "application/pdf" });
  const own = got.mime.toLowerCase().split(";")[0]!.trim();
  const type = own === SVG ? SVG : (safeMediaType(own)?.mime ?? (own && own !== "application/octet-stream" ? null : (safeMediaType(said)?.mime ?? null)));
  const as = type ? mediaKindFromMime(type) : own === "application/octet-stream" && (kind === "video" || kind === "audio") ? kind : null;
  if (as === "pdf") return { url: null, bytes: 0, kind: "pdf", mime: "application/pdf" };
  const heic = /^image\/hei[cf]/i.test(own);
  if (!as && !heic) return null;
  const head = new Uint8Array(await got.blob.arrayBuffer());
  if (!got.complete || heic) return back(got.size, head, as ?? "image", type, got.name, heic);
  const typed = as === "image" && type !== SVG ? pictureType({ kind: "att", id: att, name: "" }, head) : type;
  if (as === "image" && !typed) return null;
  const url = typed === SVG ? fileUrl(head, SVG) : blobUrl(got.blob, typed ?? "application/octet-stream");
  bytesByUrl.set(url, typed === SVG ? null : got.blob);
  return { url, bytes: head.length, kind: as, mime: typed ?? "application/octet-stream" };
}

/** The largest kept picture read for a preview of its own (a sent file of an answer or its comment). */
export const KEPT_PICTURE_MOST = 20 << 20;

/** The bytes a kept picture's type is told by (`md/imageRef.ts` `sniff`). */
const PICTURE_HEAD = 512;

/**
 * Whether a kept file is read for a preview of its own: a picture by the type it was sent as, at most
 * `KEPT_PICTURE_MOST` (or of a size not known yet), and never an SVG (drawn from a `blob:` address, opened in a tab of
 * its own, it would run its scripts as the app) or HEIC (which a browser draws only through the hub's preview).
 */
export function keptPictureShown(mime: string, size: number | null): boolean {
  const m = mime.trim().toLowerCase();
  if (!isPictureType(m) || m === SVG || /^image\/hei[cf]/.test(m)) return false;
  return size === null || size <= KEPT_PICTURE_MOST;
}

/**
 * A kept file's own preview (`attachment.file`), read as the ask's other media are: in its turn, at most
 * `MEDIA_CONCURRENCY` at once, shared by every view showing it and kept a while once none does. Its address only for a
 * picture whose bytes say it is one the app draws (`pictureType`: never an SVG for an attachment), made by `blobUrl`;
 * else, or while it is read, or when it could not be read, null, and the file keeps its kind's mark.
 */
export function useKeptPicture(id: Accessor<string>, mime: Accessor<string>, size: Accessor<number | null>): Accessor<string | null> {
  const [url, setUrl] = createSignal<string | null>(null, { ownedWrite: true });
  let owned: Shared | null = null;
  let asked = 0;
  const letGo = () => {
    if (owned) {
      give(owned);
      owned = null;
    }
  };
  onCleanup(() => {
    asked += 1;
    letGo();
  });
  createEffect(
    () => [id(), mime(), size()] as const,
    ([at, said, bytes]) => {
      const mine = ++asked;
      letGo();
      setUrl(null);
      if (!at || !keptPictureShown(said, bytes) || typeof URL.createObjectURL !== "function") return;
      const load = () =>
        // `readKept`: its pieces sized and paced for the line it is on (`relay`, `wide`, `binary`).
        readKept(null, at, { more: (head) => head.size === null || head.size <= KEPT_PICTURE_MOST }).then(async (got) => {
          if (!got.complete || !got.blob.size) return null;
          const head = new Uint8Array(await got.blob.slice(0, PICTURE_HEAD).arrayBuffer());
          const type = pictureType({ kind: "att", id: at, name: "" }, head);
          if (!type || type === SVG || /^image\/hei[cf]/.test(type)) return null;
          return { url: blobUrl(got.blob, type), bytes: got.blob.size };
        });
      const share = take(JSON.stringify(["kept-picture", at]), load);
      owned = share;
      share.wait
        .then((u) => {
          if (mine === asked) setUrl(u);
        })
        .catch(() => {
          if (mine === asked) letGo();
        });
    },
  );
  return url;
}
