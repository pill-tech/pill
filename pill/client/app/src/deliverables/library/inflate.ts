// Something packed, opened a little at a time. A browser unpacks on the page's own thread, and all of what it is handed
// in one go: 64 KB of a file made for it comes to 64 MB before anyone is asked whether that is too much. So it is handed
// a few KB, what comes out is counted before more is given, and the page has its turn in between. Pure but for the
// browser's own inflater.

import { TooLarge } from "./bounds";

/** How much is handed over at once: at the most a file can be packed (about 1,000 to 1), 4 MB of it. */
const PIECE = 4_096;
/** How long the page is kept from its own work before it has a turn. */
const TURN_MS = 8;

/** The page's turn: what waits (a press, a frame) goes first. Not a timer, which a tab out of sight has once a second. */
const turn = (): Promise<void> =>
  new Promise((ok) => {
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = () => (port1.close(), ok());
    port2.postMessage(0);
  });

/**
 * What `bytes` unpack to, piece by piece, to `on`, until it says it has enough (`false`). Throws `TooLarge` once more
 * than `most` has come out, an `AbortError` once `signal` says stop, and what the browser says of bytes that are damaged.
 */
export async function inflate(bytes: Uint8Array, form: "gzip" | "deflate-raw", most: number, on: (piece: Uint8Array) => boolean | void, signal?: AbortSignal): Promise<void> {
  const DS = (globalThis as { DecompressionStream?: typeof DecompressionStream }).DecompressionStream;
  if (!DS) throw new Error("This browser unpacks nothing");
  let at = 0;
  const source = new ReadableStream<Uint8Array>(
    {
      pull(c) {
        if (at >= bytes.length) return c.close();
        c.enqueue(bytes.slice(at, (at += PIECE)));
      },
    },
    { highWaterMark: 0 },
  );
  const reader = source.pipeThrough(new DS(form) as unknown as ReadableWritablePair<Uint8Array, Uint8Array>).getReader();
  let total = 0;
  let since = performance.now();
  try {
    for (;;) {
      if (signal?.aborted) throw new DOMException("Aborted", "AbortError");
      const { done, value } = await reader.read();
      if (done) return;
      total += value.byteLength;
      if (total > most) throw new TooLarge();
      if (on(value) === false) return;
      if (performance.now() - since > TURN_MS) {
        await turn();
        since = performance.now();
      }
    }
  } finally {
    // Read to its end or not, the rest is never unpacked.
    void reader.cancel().catch(() => undefined);
  }
}

/** All of what `bytes` unpack to, at most `most` of it. */
export async function inflated(bytes: Uint8Array, form: "gzip" | "deflate-raw", most: number, signal?: AbortSignal): Promise<Uint8Array> {
  const parts: Uint8Array[] = [];
  let total = 0;
  await inflate(bytes, form, most, (p) => void (parts.push(p), (total += p.byteLength)), signal);
  const out = new Uint8Array(total);
  let at = 0;
  for (const p of parts) out.set(p, at), (at += p.byteLength);
  return out;
}
