// A text too large to read whole on this device (past `TEXT_MOST`), read a window at a time from its address: the
// first window (`files/stream.ts` `TEXT_WINDOW`, cut after its last whole line) shows at once, Load more adds the next,
// to the file's end; Download saves it whole. A window is a `Range` read of the hub's stream address,
// or a slice of bytes held on this device (`localBytes.ts`: another origin's file read in), or a range read over the
// line (a line through a relay alone). Pure: no page, no Solid; the adapter keeps what is shown and cancels a read when the file changes or closes.

import { localFileOf, localRangeOf } from "../localBytes";
import { NotText, TEXT_WINDOW, firstWindow, moreToShow, nextWindow } from "../../files/stream";
import type { RangeRead, TextView } from "../../files/stream";
import type { OnProgress } from "../../files/progress";
import { readRanOut } from "./remint";

export { NotText, TEXT_WINDOW, firstWindow, moreToShow, nextWindow };
export type { RangeRead, TextView };

/** The address no longer answers (a stream ticket that ran out: 404 or 410): a fresh one may. */
export class AddressGone extends Error {
  constructor(readonly status: number) {
    super("The file's address ran out");
    this.name = "AddressGone";
  }
}

const aborted = () => new DOMException("Aborted", "AbortError");

/**
 * Up to `length` bytes of a body, after its first `skip` (a server that ignored `Range` sends the file whole): the read
 * stops once it has them. `total`: the bytes the body held, when it ended within the read.
 */
async function span(res: Response, skip: number, length: number, signal: AbortSignal, onGot?: (got: number) => void): Promise<{ bytes: Uint8Array; total: number | null }> {
  const reader = res.body?.getReader();
  if (!reader) {
    const all = new Uint8Array(await res.arrayBuffer());
    if (signal.aborted) throw aborted();
    return { bytes: all.slice(skip, skip + length), total: all.byteLength };
  }
  const out = new Uint8Array(length);
  let seen = 0;
  let got = 0;
  for (;;) {
    if (signal.aborted) {
      await reader.cancel().catch(() => undefined);
      throw aborted();
    }
    const { done, value } = await reader.read();
    if (done) return { bytes: out.slice(0, got), total: seen };
    const from = Math.max(0, skip - seen);
    seen += value.byteLength;
    if (from < value.byteLength) {
      const take = value.subarray(from, from + (length - got));
      out.set(take, got);
      got += take.byteLength;
      onGot?.(got);
    }
    if (got >= length) {
      await reader.cancel().catch(() => undefined);
      return { bytes: out, total: null };
    }
  }
}

/** A response's whole size: `Content-Range`'s total on a 206, `Content-Length` on a 200; null when it says none. */
function sizeSaid(res: Response): number | null {
  if (res.status === 206) {
    const m = /\/\s*(\d+)\s*$/.exec(res.headers.get("content-range") ?? "");
    return m ? Number(m[1]) : null;
  }
  const n = Number(res.headers.get("content-length") ?? "");
  return res.headers.has("content-length") && Number.isFinite(n) && n >= 0 ? n : null;
}

/**
 * How a window of the file at `url` is read, stopped by `signal`: bytes held on this device are sliced; a range read
 * held here (a file over pill.link) reads just the blocks the window is in, never fetched; an address is asked for `Range: bytes=<offset>-<end>` (a server that sends the whole file instead is read only as far as the window).
 * A refused address that ran out throws `AddressGone`; past the file's end, no bytes. `onProgress`: how much of each
 * window asked is in, of the bytes the window holds.
 */
export function rangeReadOf(url: string, signal: AbortSignal, onProgress?: OnProgress): RangeRead {
  return async (offset, length) => {
    if (signal.aborted) throw aborted();
    const local = localFileOf(url);
    if (local) {
      const bytes = new Uint8Array(await local.slice(offset, offset + length).arrayBuffer());
      if (signal.aborted) throw aborted();
      return { bytes, size: local.size };
    }
    const range = localRangeOf(url);
    if (range) {
      const { size } = await range.probe(signal);
      return { bytes: await range.readRange(offset, offset + length, signal, onProgress), size };
    }
    const res = await fetch(url, { signal, referrerPolicy: "no-referrer", headers: { Range: `bytes=${offset}-${offset + length - 1}` } });
    if (res.status === 416) {
      await res.body?.cancel().catch(() => undefined);
      return { bytes: new Uint8Array(0), size: offset };
    }
    if (readRanOut(res.status)) {
      await res.body?.cancel().catch(() => undefined);
      throw new AddressGone(res.status);
    }
    if (!res.ok) {
      await res.body?.cancel().catch(() => undefined);
      throw new Error(`The file did not load (${res.status})`);
    }
    const partial = res.status === 206;
    const said = sizeSaid(res);
    const window = said === null ? null : Math.max(0, Math.min(length, said - offset));
    const { bytes, total } = await span(res, partial ? 0 : offset, length, signal, onProgress && ((got) => onProgress({ loaded: got, total: window })));
    // Where nobody said how large it is: what the read saw, and one byte more while it stopped short of the end.
    const size = said ?? (partial ? offset + bytes.length + (bytes.length < length ? 0 : 1) : total ?? offset + bytes.length + 1);
    return { bytes, size };
  };
}

/** What the reader is told when a window could not be read. */
export function whyNot(e: unknown): string {
  if (e instanceof NotText) return "This file isn’t text";
  if (e instanceof AddressGone) return "The file’s address ran out";
  return "This file couldn’t be read";
}

/** What the reader is told when a further window could not be read: the reason only when it says more than that. */
export function whyNotMore(e: unknown): string {
  return e instanceof NotText || e instanceof AddressGone ? `More of this file couldn’t be read: ${whyNot(e)}` : "More of this file couldn’t be read";
}

/**
 * Reads with `read` from `url`; when the address ran out (`AddressGone`), once more from a fresh one (`remint`) when
 * there is a way to make it, else the same refusal.
 */
export async function withFreshAddress<T>(url: string, remint: (() => Promise<string | null>) | undefined, read: (url: string) => Promise<T>): Promise<T> {
  try {
    return await read(url);
  } catch (e) {
    if (!(e instanceof AddressGone) || !remint) throw e;
    const fresh = await remint();
    if (!fresh) throw e;
    return read(fresh);
  }
}
