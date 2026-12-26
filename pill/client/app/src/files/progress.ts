// How far a read of a file has got, said the one way everywhere bytes are streamed: a viewer opening a large file, an
// address read in over the line, a download Pill makes itself. `total` is null while nobody has said how large it is.
// Pure: no page, no line, so every reader may import it.

export interface StreamProgress {
  loaded: number;
  total: number | null;
}

export type OnProgress = (p: StreamProgress) => void;

/** How often a bar is moved at most: a fast read says every chunk, and a page drawn for each would slow the read. */
export const PROGRESS_MS = 60;
/** How long a read runs before its bar shows: a quick one never flashes it. */
export const BAR_DELAY_MS = 150;
/** Bytes folded into the Blob at a time (`readBody`): a large file is never all in the page's memory as pieces. */
const FOLD_BYTES = 8 << 20;

/** What `throttled` runs its last word by, so tests drive it with no clock. */
export interface ThrottleClock {
  now: () => number;
  set: (fn: () => void, ms: number) => unknown;
  clear: (t: unknown) => void;
}
const CLOCK: ThrottleClock = { now: () => Date.now(), set: (fn, ms) => setTimeout(fn, ms), clear: (t) => clearTimeout(t as ReturnType<typeof setTimeout>) };

/**
 * `on`, at most once every `ms`, and always the newest said: one held back is said as its turn comes, so a burst of
 * blocks before the line stalls never leaves a bar short of what is in. The last bytes of a file whose size is known are
 * said at once. `stop`: the read is over, nothing held back is said after it.
 */
export function throttled(on: OnProgress, ms = PROGRESS_MS, clock: ThrottleClock = CLOCK): OnProgress & { stop: () => void } {
  let last = Number.NEGATIVE_INFINITY;
  let held: StreamProgress | null = null;
  let timer: unknown = null;
  let over = false;
  const letGo = () => {
    if (timer !== null) clock.clear(timer);
    timer = null;
    held = null;
  };
  const say = (p: StreamProgress) => {
    letGo();
    last = clock.now();
    on(p);
  };
  const next = (p: StreamProgress) => {
    if (over) return;
    const wait = ms - (clock.now() - last);
    if (wait <= 0 || (p.total !== null && p.loaded >= p.total)) return say(p);
    held = p;
    timer ??= clock.set(() => {
      timer = null;
      if (held && !over) say(held);
    }, wait);
  };
  return Object.assign(next, {
    stop: () => {
      over = true;
      letGo();
    },
  });
}

/** How much of the whole is in, 0 to 1; null while the whole is not known. */
export function fractionOf(p: StreamProgress | null | undefined): number | null {
  if (!p || p.total === null || !Number.isFinite(p.total) || p.total <= 0) return null;
  return Math.max(0, Math.min(1, p.loaded / p.total));
}

/**
 * A byte count as people read it, word for word as a Files row says it (`files/explorer.ts` `bytes`): 1 KB is 1024
 * bytes, one decimal under 10 and none from 10 ("812 B", "1.5 KB", "256 KB", "4.9 MB", "12 MB"), and a size that would
 * round to 1024 of a unit said in the next one ("1 MB", never "1024 KB").
 */
export function sizeWords(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let u = 0;
  while (v >= 1023.5 && u < units.length - 1) (v /= 1024), u++;
  return `${v < 10 ? Math.round(v * 10) / 10 : Math.round(v)} ${units[u]}`;
}

/** `sizeWords`, its one decimal kept under 10 (`8.0 MB`): a figure that counts up never changes its width at a whole number. */
const countWords = (n: number): string => sizeWords(n).replace(/^(\d)( [KMGT]B)$/, "$1.0$2");

/** A bar's readout: `4.2 MB / 13 MB`, or what is in alone while the whole is not known. */
export function readoutOf(p: StreamProgress): string {
  return p.total === null ? countWords(p.loaded) : `${countWords(Math.min(p.loaded, p.total))} / ${countWords(p.total)}`;
}

/** A response's whole size, where it says one that counts the bytes read (a compressed answer's length does not). */
export function lengthOf(res: Pick<Response, "headers">): number | null {
  const said = res.headers.get("content-length");
  const encoding = (res.headers.get("content-encoding") ?? "").trim().toLowerCase();
  if (said === null || !/^\d+$/.test(said.trim()) || (encoding && encoding !== "identity")) return null;
  return Number(said);
}

/** Whether a failure is a read let go (a Cancel, the view gone), never one that went wrong. */
export function isStop(e: unknown): boolean {
  const name = e && typeof e === "object" ? (e as { name?: unknown }).name : null;
  return name === "AbortError" || name === "ReadStopped";
}

/** A read let go. */
export const aborted = (): Error => new DOMException("Aborted", "AbortError");

/** `work`, or `aborted` as soon as `signal` is: what waits on a stalled read is free at once, never at its next piece. */
export function untilAborted<T>(work: Promise<T>, signal: AbortSignal): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const off = () => reject(aborted());
    if (signal.aborted) off();
    else signal.addEventListener("abort", off, { once: true });
    void work.then(resolve, reject).finally(() => signal.removeEventListener("abort", off));
  });
}

/**
 * A response's body as a Blob, said as it comes in: its pieces folded into the Blob every `FOLD_BYTES`, which the browser
 * may keep on disk. `stopped`, asked before each piece, or `signal` lets go of the rest (`AbortError`). `most`: past it
 * the read is let go and `over` thrown.
 */
export async function readBody(res: Response, opts: { onProgress?: OnProgress; stopped?: () => boolean; signal?: AbortSignal | null; most?: number; over?: () => Error; type?: string } = {}): Promise<Blob> {
  const type = opts.type ?? res.headers.get("content-type") ?? "";
  const total = lengthOf(res);
  const most = opts.most ?? Infinity;
  const over = opts.over ?? (() => new Error("Past the most read"));
  const letGo = () => opts.signal?.aborted === true || opts.stopped?.() === true;
  const reader = res.body?.getReader?.();
  if (!reader) {
    const blob = await res.blob();
    if (letGo()) throw aborted();
    if (blob.size > most) throw over();
    opts.onProgress?.({ loaded: blob.size, total: blob.size });
    return blob.type === type ? blob : new Blob([blob], { type });
  }
  let acc: Blob | null = null;
  let parts: Uint8Array[] = [];
  let held = 0;
  let loaded = 0;
  const fold = () => {
    if (!parts.length) return;
    acc = new Blob(acc ? [acc, ...(parts as BlobPart[])] : (parts as BlobPart[]), { type });
    parts = [];
    held = 0;
  };
  for (;;) {
    if (letGo()) {
      await reader.cancel().catch(() => undefined);
      throw aborted();
    }
    const { done, value } = await reader.read();
    if (done) break;
    loaded += value.byteLength;
    if (loaded > most) {
      await reader.cancel().catch(() => undefined);
      throw over();
    }
    parts.push(value);
    held += value.byteLength;
    if (held >= FOLD_BYTES) fold();
    opts.onProgress?.({ loaded, total: total !== null && total >= loaded ? total : null });
  }
  fold();
  return acc ?? new Blob([], { type });
}
