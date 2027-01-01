// A PDF read from its stream address a part at a time (HTTP `Range`), never whole before its first page is drawn: a
// 2,000-page report opens at once on a phone, and only the pages turned to are read. The hub's stream answers a range
// with `206 Partial Content` and its `Content-Range` (`file_stream.rs`), from any origin (CORS, `Range` allowed and
// `Content-Range` exposed). Its ticket runs out (two idle minutes, fifteen at most): a part asked for after that is
// refused (404, 410), so the address is minted again, once for every part waiting on it, and the part asked again.
// A server that sends the whole file (`200`) gives it whole, as before. A part that fails on the way (the network
// dropped, a gateway said 502, 503 or 504) is asked again twice, a moment apart, before it is said to have failed.

import { isTicketAddress, readRanOut } from "./remint";

/** The first part read: enough for a small PDF whole, and a large one's header. */
export const INITIAL_RANGE = 65_536;
/** The part pdf.js asks for at a time (`rangeChunkSize`). */
export const RANGE_CHUNK = 262_144;

/** `Content-Range: bytes <start>-<end>/<total>` as numbers; null when it says anything else (or `*` for the total). */
export function parseContentRange(h: string | null | undefined): { start: number; end: number; total: number } | null {
  const m = /^\s*bytes\s+(\d+)-(\d+)\/(\d+)\s*$/i.exec(h ?? "");
  if (!m) return null;
  const start = Number(m[1]);
  const end = Number(m[2]);
  const total = Number(m[3]);
  if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || !Number.isSafeInteger(total) || end < start || end >= total) return null;
  return { start, end, total };
}

/** What a PDF is opened from: its parts by range (with the first already read), or its bytes whole. */
export type PdfSource = { kind: "range"; total: number; initial: Uint8Array } | { kind: "whole"; data: Uint8Array };

export type RangeFetch = (url: string, init: RequestInit) => Promise<Response>;

export interface RangeReaderOptions {
  /** The page's `fetch` unless said (the tests). */
  fetch?: RangeFetch;
  /** A fresh address for the file, when the one read from ran out (the host's `remintFileUrl`). */
  remint?: (() => Promise<string | null>) | null;
  /**
   * Whether a re-mint may be asked for now; `ageMs`: how long the address that ran out was read from. The adapter's
   * guard (`remint.ts`) says no to a loop of addresses that fail as soon as they are minted.
   */
  mayRemint?: (ageMs: number) => boolean;
  /** The first part's length (`INITIAL_RANGE` unless said). */
  initial?: number;
  /** The clock (the tests). */
  now?: () => number;
  /** How long to wait before each new try of a part that failed on the way (`RETRY_DELAYS_MS` unless said). */
  retryDelays?: readonly number[];
  /** The wait between tries (the tests). */
  sleep?: (ms: number) => Promise<void>;
  /**
   * The most read of a file given whole where a part was asked for (a server with no ranges). Left out, any size: a PDF is
   * never refused for how large it is.
   */
  wholeMost?: number;
  /** Keep the ranges asked for in `asked` (the tests); never kept unless said, so a long read keeps no list. */
  record?: boolean;
}

/** The waits before a part that failed on the way is asked again: two tries more, a moment apart. */
export const RETRY_DELAYS_MS: readonly number[] = [250, 1_000];

/** Whether an answer is a gateway's that a moment later may not give: 502, 503, 504. */
export const statusTransient = (status: number) => status === 502 || status === 503 || status === 504;

/** Whether a fetch that threw failed on the way (the network dropped: a `TypeError`), never because it was let go. */
export const errorTransient = (e: unknown) => e instanceof TypeError;

/** A signal that stops when either does (`AbortSignal.any`, which an older browser has none of). */
function either(a: AbortSignal, b: AbortSignal): AbortSignal {
  if (typeof AbortSignal.any === "function") return AbortSignal.any([a, b]);
  const ctl = new AbortController();
  for (const s of [a, b]) {
    if (s.aborted) ctl.abort();
    else s.addEventListener("abort", () => ctl.abort(), { once: true, signal: ctl.signal });
  }
  return ctl.signal;
}

/** Thrown once the reader is let go: what was asked is no longer wanted. */
export class RangeAborted extends Error {
  constructor() {
    super("The PDF was closed");
    this.name = "AbortError";
  }
}

/** Thrown when more came than was asked for, or than is read whole: the rest is never taken. */
export class RangeOverrun extends Error {
  constructor() {
    super("More came than was asked for");
    this.name = "RangeOverrun";
  }
}

/** A body's bytes, counted as they come: past `most` it is let go and refused, whatever its headers said. */
async function bodyWithin(res: Response, most: number): Promise<Uint8Array> {
  const reader = res.body?.getReader();
  if (!reader) {
    const all = new Uint8Array(await res.arrayBuffer());
    if (all.byteLength > most) throw new RangeOverrun();
    return all;
  }
  const parts: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    total += value.byteLength;
    if (total > most) {
      await reader.cancel().catch(() => undefined);
      throw new RangeOverrun();
    }
    parts.push(value);
  }
  if (parts.length === 1) return parts[0]!;
  const out = new Uint8Array(total);
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.byteLength;
  }
  return out;
}

/**
 * Reads one PDF's parts from its address: `open` reads the first part and says whether the rest can be read by range;
 * `read` reads a part, minting the address again (once, for every part that waits on it) when it ran out. `abort`
 * stops every read in flight; nothing read after lands.
 */
export class RangeReader {
  /** The address read from now. */
  url: string;
  /** When the address read from now was taken. */
  private since: number;
  private readonly ctl = typeof AbortController === "function" ? new AbortController() : null;
  private reminting: Promise<string | null> | null = null;
  private readonly fetcher: RangeFetch;
  private readonly now: () => number;
  /** Ranges asked for, kept only when `record` says (the tests): `[begin, end]`, end inclusive, as the header says. */
  readonly asked: Array<[number, number]> = [];
  aborted = false;

  private readonly opts: RangeReaderOptions;

  constructor(url: string, opts: RangeReaderOptions = {}) {
    this.opts = opts;
    this.url = url;
    this.now = opts.now ?? (() => Date.now());
    this.since = this.now();
    this.fetcher = opts.fetch ?? ((u, init) => fetch(u, init));
  }

  /** Whether a fresh address is being minted now (the host's address changes under it: the adapter keeps its document). */
  get isReminting(): boolean {
    return this.reminting !== null;
  }

  /**
   * The host's address, changed by this reader's own re-mint: read from it from now on. One held on this device (a file
   * that moved to pill.link) is never taken, as nothing here may fetch it: its holder reads it.
   */
  adopt(url: string): void {
    if (isTicketAddress(url) && url !== this.url) {
      this.url = url;
      this.since = this.now();
    }
  }

  abort(): void {
    this.aborted = true;
    this.ctl?.abort();
  }

  private get(url: string, range: [number, number] | null, signal?: AbortSignal | null): Promise<Response> {
    if (this.aborted || signal?.aborted) return Promise.reject(new RangeAborted());
    if (range && this.opts.record) this.asked.push(range);
    const headers: Record<string, string> = range ? { Range: `bytes=${range[0]}-${range[1]}` } : {};
    const stop = signal && this.ctl ? either(this.ctl.signal, signal) : (signal ?? this.ctl?.signal);
    return this.fetcher(url, { credentials: "omit", headers, ...(stop ? { signal: stop } : {}) });
  }

  /**
   * A fresh address once the one `stale` ran out: every part waiting on the same address waits on one re-mint. Null
   * when none may be minted (no host, or the guard says no) or none came.
   */
  private async fresh(stale: string): Promise<string | null> {
    // Minted already by another part since this one asked: read from it.
    if (this.url !== stale) return this.url;
    if (!this.reminting) {
      const remint = this.opts.remint;
      const age = this.now() - this.since;
      if (!remint || (this.opts.mayRemint && !this.opts.mayRemint(age))) return null;
      this.reminting = remint()
        .catch(() => null)
        .then((url) => {
          // What is held on this device (a range read over pill.link) is its holder's to read, never fetched.
          if (!isTicketAddress(url)) return null;
          if (!this.aborted) this.adopt(url!);
          return url;
        })
        .finally(() => {
          this.reminting = null;
        });
    }
    await this.reminting;
    return this.aborted ? null : this.url !== stale ? this.url : null;
  }

  /** A request, asked again (twice, a moment apart) while it fails on the way; its last answer, or what it threw. */
  private async steady(url: string, range: [number, number] | null, signal?: AbortSignal | null): Promise<Response> {
    const delays = this.opts.retryDelays ?? RETRY_DELAYS_MS;
    const sleep = this.opts.sleep ?? ((ms: number) => new Promise<void>((r) => setTimeout(r, ms)));
    for (let i = 0; ; i++) {
      let res: Response;
      try {
        res = await this.get(url, range, signal);
      } catch (e) {
        if (this.aborted || signal?.aborted) throw new RangeAborted();
        if (!errorTransient(e) || i >= delays.length) throw e;
        await sleep(delays[i]!);
        continue;
      }
      if (!statusTransient(res.status) || i >= delays.length) return res;
      await sleep(delays[i]!);
      if (this.aborted || signal?.aborted) throw new RangeAborted();
    }
  }

  /** A request, asked again once at a fresh address if its ticket ran out. */
  private async ask(range: [number, number] | null, signal?: AbortSignal | null): Promise<Response> {
    const at = this.url;
    let res = await this.steady(at, range, signal);
    if (readRanOut(res.status)) {
      const again = await this.fresh(at);
      if (again) res = await this.steady(again, range, signal);
    }
    if (this.aborted || signal?.aborted) throw new RangeAborted();
    return res;
  }

  /**
   * Reads the first part: by range when the server gives one (`206` with a `Content-Range` for a file larger than the
   * part), else the whole file as it came.
   */
  async open(): Promise<PdfSource> {
    const n = Math.max(1, this.opts.initial ?? INITIAL_RANGE);
    const res = await this.ask([0, n - 1]);
    if (!res.ok) throw new Error(`The PDF did not load (${res.status})`);
    const wholeMost = this.opts.wholeMost ?? Infinity;
    const bytes = await bodyWithin(res, res.status === 206 ? n : wholeMost);
    if (this.aborted) throw new RangeAborted();
    if (res.status === 206) {
      const r = parseContentRange(res.headers.get("Content-Range"));
      if (r && r.start === 0 && r.total > bytes.length) return { kind: "range", total: r.total, initial: bytes };
      // The part was all of it.
      if (r && r.start === 0 && bytes.length >= r.total) return { kind: "whole", data: bytes.subarray(0, r.total) };
      // A range with no size it says: read whole, as before.
      const whole = await this.ask(null);
      if (!whole.ok) throw new Error(`The PDF did not load (${whole.status})`);
      // (Asked for whole: a part given now is no file.)
      if (whole.status === 206) throw new Error("The PDF did not load (a part came for the whole)");
      return { kind: "whole", data: await bodyWithin(whole, wholeMost) };
    }
    return { kind: "whole", data: bytes };
  }

  /** Reads `[begin, end)`: the bytes pdf.js asked for, or an archive's entry. `signal`: lets go of this read alone. */
  async read(begin: number, end: number, signal?: AbortSignal | null): Promise<Uint8Array> {
    const res = await this.ask([begin, end - 1], signal);
    if (!res.ok) throw new Error(`Part of the PDF did not load (${res.status})`);
    if (res.status === 206) {
      // Told before a byte is taken: a part that does not say it is the one asked for is never read as if it were.
      const r = parseContentRange(res.headers.get("Content-Range"));
      if (!r || r.start !== begin || r.end >= end) {
        await res.body?.cancel().catch(() => undefined);
        throw new Error("Part of the PDF did not load (another range came)");
      }
    }
    const bytes = await bodyWithin(res, res.status === 206 ? end - begin : (this.opts.wholeMost ?? Infinity));
    if (this.aborted || signal?.aborted) throw new RangeAborted();
    if (res.status === 206) return bytes;
    // The whole file, the range not taken: the part asked for of it.
    return bytes.subarray(begin, end);
  }
}
