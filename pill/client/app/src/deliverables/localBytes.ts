// A file's bytes held on this device, for a screen that has no direct HTTP way to its hub (a line through a pill.link
// relay alone): read over the line (`attachment.file`, a node's file read) into a Blob, and handed to the adapters as a
// `blob:` address. The app's `connect-src` allows no `blob:` fetch, so the adapters' readers (`fetchBounded`, pdf.js,
// the Office engine) take the Blob from here by its address instead of fetching it; `<img>`, `<audio>` and `<video>`
// load it as any `blob:` source (`img-src`/`media-src blob:`).

import { heldType } from "./fileTypes";
import type { OnProgress } from "../files/progress";

const held = new Map<string, Blob>();
/** Whose bytes each held address is, where that was said: a provider's synced copy is let go with it (DL-4B). */
const tags = new Map<string, HeldTag>();
/** The addresses of held SVGs are this map's own: counted, never anything a browser loads. */
let heldSvgs = 0;

/** Whose bytes a held file is: a deliverable's, and the cloud provider its copy was pulled from. */
export interface HeldTag {
  deliverableId?: string | null;
  provider?: string | null;
}

/** What a held file is, when its Blob does not say (its name or its type), and whose it is. */
export interface HeldHint extends HeldTag {
  name?: string | null;
  type?: string | null;
}

function keepTag(url: string, tag: HeldTag): void {
  if (tag.deliverableId || tag.provider) tags.set(url, { deliverableId: tag.deliverableId ?? null, provider: tag.provider ?? null });
}

/** Whether held bytes are an SVG drawing, by their type or their name. */
export function isHeldSvg(blob: Blob, hint: HeldHint = {}): boolean {
  return blob.type === "image/svg+xml" || hint.type === "image/svg+xml" || /\.svgz?$/i.test(hint.name ?? "");
}

/**
 * Holds `blob` and gives the address it is known by; let go with `dropLocalFile`. An SVG is never given a `blob:`
 * address: one has the app's origin and, opened in a tab of its own, would run its scripts as the app
 * (`md/imageRef.ts`). It is held under an address of this map alone (`local:`), which only the adapters' readers take
 * (`localFileOf`); the picture is drawn from a `data:` address of its checked bytes.
 */
export function holdLocalFile(blob: Blob, hint: HeldHint = {}): string {
  if (isHeldSvg(blob, hint)) {
    const url = `local:svg-${++heldSvgs}`;
    held.set(url, blob);
    keepTag(url, hint);
    return url;
  }
  // Every other `blob:` address carries a type that says what it is (`#14990` P2-N5): a Blob with none would be sniffed
  // when opened in a tab, and bytes that are really HTML would run as the app. HTML, XML and anything not known is bytes.
  const type = heldType(blob.type, hint);
  const typed = blob.type === type ? blob : new Blob([blob], { type });
  const url = URL.createObjectURL(typed);
  held.set(url, typed);
  keepTag(url, hint);
  return url;
}

/** Says whose bytes an address held here is (one minted elsewhere, then known as a deliverable's). */
export function tagLocalFile(url: string | null | undefined, tag: HeldTag): void {
  if (url && held.has(url)) keepTag(url, { ...tags.get(url), ...tag });
}

/** The tag an address held here carries, if any. */
export function localFileTag(url: string | null | undefined): HeldTag | null {
  return (url && tags.get(url)) || null;
}

/** The Blob an address names, when it is one held here. */
export function localFileOf(url: string | null | undefined): Blob | null {
  return (url && held.get(url)) || null;
}

/**
 * A file read by byte range over the line rather than held whole (`files/relayRange.ts` `RelayRangeSource`, as it
 * looks from here): what a PDF over pill.link is read through, a part at a time as its pages are drawn.
 */
export interface HeldRange {
  probe(signal?: AbortSignal | null): Promise<{ size: number; mime: string; block0: Uint8Array }>;
  /** The bytes from `start` up to (not with) `end`. */
  readRange(start: number, end: number, signal?: AbortSignal | null, onProgress?: OnProgress): Promise<Uint8Array>;
  readAll(signal?: AbortSignal | null, onProgress?: OnProgress): Promise<Blob>;
}

const ranges = new Map<string, HeldRange>();
/** The most bytes of a held range read whole (`readHeldBounded`), where it was held with one: a card's glimpse. */
const wholeMosts = new Map<string, number>();
/** What lets go of an address held here that is no Blob: a range read, or a stream a player reads (`files/relayStream.ts`). */
const closers = new Map<string, () => void>();
let heldRanges = 0;

/**
 * Holds a range read (a PDF over pill.link, or a file past what is read whole there) under an address of this map alone
 * (`local:range-…`), which only the adapters' readers take (`localRangeOf`); `close` runs once it is let go with
 * `dropLocalFile`. `wholeMost`: never read whole past this many bytes, whatever its reader takes (a card, which opens by
 * itself as it is scrolled to).
 */
export function holdLocalRange(range: HeldRange, close: () => void, wholeMost?: number): string {
  const url = `local:range-${++heldRanges}`;
  ranges.set(url, range);
  if (wholeMost !== undefined) wholeMosts.set(url, wholeMost);
  closers.set(url, close);
  return url;
}

/** The range read an address names, when it is one held here. */
export function localRangeOf(url: string | null | undefined): HeldRange | null {
  return (url && ranges.get(url)) || null;
}

/**
 * Holds a stream's address (a player reads it by HTTP Range: this machine's media proxy, or the page's own service
 * worker, `files/relayStream.ts`) until it is let go with `dropLocalFile`, which runs `close`. `range`: what it reads
 * from, so the page's own readers (a recording's waveform) take its bytes from here (`localRangeOf`), never by a
 * `fetch` of the stream's address (a proxy on another origin, with a token, that answers no CORS).
 */
export function holdLocalStream(url: string, close: () => void, range?: HeldRange | null): void {
  closers.set(url, close);
  if (range) ranges.set(url, range);
}

/**
 * The bytes an address held here names, at most `most` (past it, how large it is), stopped by `signal`: a held Blob,
 * or a range read or a stream's source read whole (`readAll`) once it is known to fit. Null for an address not held
 * here (the caller fetches it). Never a `fetch` of anything. `onProgress`: how far a range read has got, block by block.
 */
export async function readHeldBounded(url: string, most: number, signal: AbortSignal, onProgress?: OnProgress): Promise<{ s: "ok"; bytes: Uint8Array } | { s: "big"; size: number } | null> {
  const aborted = () => {
    if (signal.aborted) throw new DOMException("Aborted", "AbortError");
  };
  const local = localFileOf(url);
  if (local) {
    if (local.size > most) return { s: "big", size: local.size };
    const buf = new Uint8Array(await local.arrayBuffer());
    aborted();
    return { s: "ok", bytes: buf };
  }
  const range = localRangeOf(url);
  if (!range) return null;
  const { size } = await range.probe(signal);
  aborted();
  if (size > Math.min(most, wholeMosts.get(url) ?? Infinity)) return { s: "big", size };
  const buf = new Uint8Array(await (await range.readAll(signal, onProgress)).arrayBuffer());
  aborted();
  return { s: "ok", bytes: buf };
}

/** Whether an address is a stream or a range read held here: no Blob to save, so a download reads the file again. */
export function isHeldStream(url: string | null | undefined): boolean {
  return !!url && closers.has(url);
}

export function dropLocalFile(url: string | null | undefined): void {
  const close = url ? closers.get(url) : undefined;
  if (url && close) {
    closers.delete(url);
    ranges.delete(url);
    wholeMosts.delete(url);
    try {
      close();
    } catch {
      // Let go whatever its closing says.
    }
    return;
  }
  if (!url || !held.has(url)) return;
  held.delete(url);
  tags.delete(url);
  if (url.startsWith("blob:")) URL.revokeObjectURL(url);
}

function sweep(match: (tag: HeldTag) => boolean): number {
  const gone = [...tags].filter(([, tag]) => match(tag)).map(([url]) => url);
  for (const url of gone) dropLocalFile(url);
  return gone.length;
}

/** Lets go of every address held for a deliverable's bytes (its copy purged, its view gone): how many. */
export function sweepLocalFilesByDeliverable(deliverableId: string | null | undefined): number {
  return deliverableId ? sweep((tag) => tag.deliverableId === deliverableId) : 0;
}

/** Lets go of every address held for a cloud provider's copies (its account disconnected): how many. */
export function sweepLocalFilesByProvider(provider: string | null | undefined): number {
  return provider ? sweep((tag) => tag.provider === provider) : 0;
}
