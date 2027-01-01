// The drawing side of the built-in editors: `@p10node/office-engine` in its own worker, opened on the bytes the
// session's view holds (written by `crates/office`), and opened again whenever they change. It only draws (a sheet's
// grid and formats, a document's runs, a slide's picture); every edit goes through the session as typed operations.
// A deck is drawn from a copy made only for the engine (`pptxDrawCopy`): the bytes the session holds are never it.

import { createSignal, onCleanup, type Accessor } from "solid-js";
import { OfficeEngineClient, type EngineOpenResult, type EngineWorkerFactory } from "./engineClient";
import { sharedOfficeWasm, type OfficeWasmClient } from "./wasmClient";

/**
 * What the engine is opened on for the bytes the view holds: the bytes themselves, or a copy made only to be drawn.
 * A copy is the engine's to keep: its buffer is handed to the engine's worker as it is, never copied again.
 */
export type DrawBytes = (bytes: Uint8Array) => Promise<Uint8Array>;

/**
 * A deck as the engine is to draw it: `crates/office`'s copy with each placeholder the engine would place elsewhere
 * than the canvas boxes it (a partial `a:xfrm` it does not merge with the layout's, a centred title on a title-only
 * layout it takes from the master) given its inherited box whole. The bytes as they are when there is nothing to
 * write or the copy cannot be made: the picture is then the engine's own, as before.
 */
export function pptxDrawCopy(wasm: OfficeWasmClient = sharedOfficeWasm()): DrawBytes {
  // Latest only: one copy is made at a time on the shared module, and bytes that come while it is made wait for it.
  // Newer bytes take a waiting one's place, and the bytes they replace are answered as they are: the projection
  // never opens those (newer bytes came), so no copy is made for them.
  let making = false;
  let waiting: { bytes: Uint8Array; answer: (drawn: Uint8Array) => void } | null = null;
  const make = (bytes: Uint8Array, answer: (drawn: Uint8Array) => void): void => {
    making = true;
    new Promise<Uint8Array | null>((r) => r(wasm.renderCopy(bytes)))
      .then((copy) => copy ?? bytes, () => bytes)
      .then((drawn) => {
        answer(drawn);
        const next = waiting;
        waiting = null;
        if (next) make(next.bytes, next.answer);
        else making = false;
      });
  };
  return (bytes) =>
    new Promise((answer) => {
      if (!making) return make(bytes, answer);
      waiting?.answer(waiting.bytes);
      waiting = { bytes, answer };
    });
}

export interface EngineProjection {
  /** The engine, opened on the latest bytes; null until the first open lands. */
  client: Accessor<OfficeEngineClient | null>;
  info: Accessor<EngineOpenResult | null>;
  /** Bumps each time the engine has opened new bytes: read it to redraw. */
  version: Accessor<number>;
  /** The bytes the engine last opened, as handed to `open` (never the drawing copy): set with `version`. */
  opened: Accessor<Uint8Array | null>;
  error: Accessor<string | null>;
  /** Opens these bytes (a copy crosses to the worker); an older open that lands later is dropped. */
  open: (bytes: Uint8Array, name: string) => Promise<EngineOpenResult | null>;
  /** The engine holds these bytes now without opening them: the edit that made them was typed into it (`sheetDelta.ts`). */
  adopt: (bytes: Uint8Array) => void;
}

export function createEngineProjection(factory?: EngineWorkerFactory, draw?: DrawBytes): EngineProjection {
  const [client, setClient] = createSignal<OfficeEngineClient | null>(null, { ownedWrite: true });
  const [info, setInfo] = createSignal<EngineOpenResult | null>(null, { ownedWrite: true });
  const [version, setVersion] = createSignal(0, { ownedWrite: true });
  const [opened, setOpened] = createSignal<Uint8Array | null>(null, { ownedWrite: true });
  const [error, setError] = createSignal<string | null>(null, { ownedWrite: true });
  let engine: OfficeEngineClient | null = null;
  let turn = 0;
  let gone = false;
  /** The open the engine has not answered yet, settled either way as it does. */
  let opening: Promise<void> | null = null;

  const open = async (bytes: Uint8Array, name: string): Promise<EngineOpenResult | null> => {
    if (gone) return null;
    const t = ++turn;
    engine ??= new OfficeEngineClient(factory);
    const e = engine;
    try {
      const drawn = draw ? await draw(bytes) : bytes;
      // Newer bytes came while the copy was made: their open draws, this one never lands after it.
      if (t !== turn || gone) return null;
      // The engine runs two opens at once, and holds the bytes of whichever ends last: one is asked at a time, and bytes
      // overtaken while they wait are never opened.
      if (opening) await opening;
      if (t !== turn || gone) return null;
      // The engine's worker takes the buffer it is given: a draw copy is handed over as it is, and the view's own
      // bytes (or any other view over their buffer, or a view into a larger buffer) are copied first, so they are
      // never taken from the session.
      const whole = drawn.buffer !== bytes.buffer && drawn.byteOffset === 0 && drawn.buffer instanceof ArrayBuffer && drawn.byteLength === drawn.buffer.byteLength;
      const copy = whole ? (drawn.buffer as ArrayBuffer) : drawn.slice().buffer;
      const asked = e.open(copy, { name });
      const done = () => void (opening = null);
      opening = asked.then(done, done);
      const result = await asked;
      if (t !== turn || gone) return null;
      setInfo(result);
      setClient(e);
      setError(null);
      setOpened(bytes);
      setVersion((v) => v + 1);
      return result;
    } catch (err) {
      if (t === turn && !gone) setError(err instanceof Error ? err.message : String(err));
      return null;
    }
  };

  const adopt = (bytes: Uint8Array): void => {
    if (gone) return;
    setOpened(bytes);
    setVersion((v) => v + 1);
  };

  onCleanup(() => {
    gone = true;
    engine?.destroy();
    engine = null;
  });

  return { client, info, version, opened, error, open, adopt };
}
