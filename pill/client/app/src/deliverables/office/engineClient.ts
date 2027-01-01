// The main-thread handle on Tier 1's engine worker: typed calls over the engine's `{ id, method, args }` protocol, its
// events, and a clean end. The engine's own `DocumentClient` would do the same but drags its inline worker (megabytes)
// into the page bundle; this one is a few lines, takes any worker factory (tests pass a fake), and never blocks.

import type { Events, Methods, OpenResult } from "@p10node/office-engine/core";

export type { Events as EngineEvents, Methods as EngineMethods, OpenResult as EngineOpenResult };

/** What the client needs of a `Worker`. */
export interface EngineWorker {
  onmessage: ((event: { data: unknown }) => void) | null;
  onerror: ((event: { message?: string }) => void) | null;
  postMessage(message: unknown, transfer?: Transferable[]): void;
  terminate(): void;
}

export type EngineWorkerFactory = () => EngineWorker;

type OpenParams = Parameters<Methods["open"]>[1];
type Listener<K extends keyof Events> = (data: Events[K]) => void;

/** How long one call may take before it is given up (opening a large file included). */
export const CALL_TIMEOUT_MS = 60_000;

/** The default factory: this module's ES worker, a chunk of its own. */
export function moduleWorker(): EngineWorker {
  return new Worker(new URL("./engine.worker.ts", import.meta.url), { type: "module", name: "pill-office-engine" }) as unknown as EngineWorker;
}

export class OfficeEngineClient {
  private worker: EngineWorker | null;
  private seq = 0;
  private pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void; timer: ReturnType<typeof setTimeout> }>();
  private listeners = new Map<keyof Events, Set<(d: unknown) => void>>();
  /** An edit the worker has not answered yet, settled either way as it does. */
  private writing: Promise<void> | null = null;
  info: OpenResult | null = null;

  constructor(factory: EngineWorkerFactory = moduleWorker) {
    this.worker = factory();
    this.worker.onmessage = (e) => this.onMessage(e.data);
    this.worker.onerror = (e) => this.failAll(new Error(e?.message || "The Office engine stopped"));
  }

  get closed(): boolean {
    return this.worker === null;
  }

  /** Opens bytes or a URL the worker fetches (an absolute `/files/stream/<ticket>` address). */
  async open(src: ArrayBuffer | Blob | string, params: OpenParams = {}): Promise<OpenResult> {
    this.info = await this.call("open", src, params);
    return this.info;
  }

  /**
   * One call to the engine. The worker answers a read while an edit before it still waits for the workbook's other sheets,
   * with the cells as they were: so what is asked after an `xlsx.set` is sent once that is answered, in the order asked.
   */
  call<M extends keyof Methods>(method: M, ...args: Parameters<Methods[M]>): Promise<ReturnType<Methods[M]>> {
    const run = this.writing ? this.writing.then(() => this.send(method, ...args)) : this.send(method, ...args);
    if (method === "xlsx.set") {
      const done: Promise<void> = run.then(
        () => undefined,
        () => undefined,
      );
      this.writing = done;
      void done.then(() => {
        if (this.writing === done) this.writing = null;
      });
    }
    return run;
  }

  private send<M extends keyof Methods>(method: M, ...args: Parameters<Methods[M]>): Promise<ReturnType<Methods[M]>> {
    const worker = this.worker;
    if (!worker) return Promise.reject(new Error("Document closed"));
    const id = ++this.seq;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.pending.delete(id)) reject(new Error(`The Office engine did not answer ${method}`));
      }, CALL_TIMEOUT_MS);
      this.pending.set(id, { resolve: resolve as (v: unknown) => void, reject, timer });
      const first = (args as unknown[])[0];
      worker.postMessage({ id, method, args }, first instanceof ArrayBuffer ? [first] : []);
    });
  }

  on<K extends keyof Events>(event: K, fn: Listener<K>): () => void {
    let set = this.listeners.get(event);
    if (!set) this.listeners.set(event, (set = new Set()));
    set.add(fn as (d: unknown) => void);
    return () => set!.delete(fn as (d: unknown) => void);
  }

  destroy(): void {
    if (!this.worker) return;
    const w = this.worker;
    this.worker = null;
    w.onmessage = null;
    w.onerror = null;
    w.terminate();
    this.failAll(new Error("Document closed"));
    this.listeners.clear();
  }

  private failAll(error: Error): void {
    for (const p of this.pending.values()) {
      clearTimeout(p.timer);
      p.reject(error);
    }
    this.pending.clear();
  }

  private onMessage(msg: unknown): void {
    if (typeof msg !== "object" || msg === null) return;
    const m = msg as { event?: keyof Events; data?: unknown; id?: number; ok?: boolean; result?: unknown; error?: string };
    if (m.event !== undefined) {
      const set = this.listeners.get(m.event);
      if (set) for (const fn of set) fn(m.data);
      return;
    }
    if (typeof m.id !== "number") return;
    const p = this.pending.get(m.id);
    if (!p) return;
    this.pending.delete(m.id);
    clearTimeout(p.timer);
    if (m.ok) p.resolve(m.result);
    else p.reject(new Error(m.error || "The Office engine failed"));
  }
}

/** Column letters for a 0-based index (0 → A, 26 → AA). */
export function colName(c: number): string {
  let n = c + 1;
  let s = "";
  while (n > 0) {
    const r = (n - 1) % 26;
    s = String.fromCharCode(65 + r) + s;
    n = Math.floor((n - 1) / 26);
  }
  return s;
}

/** A1 address of a 0-based cell range. */
export function a1Of(r0: number, c0: number, r1 = r0, c1 = c0): string {
  const a = `${colName(Math.min(c0, c1))}${Math.min(r0, r1) + 1}`;
  if (r0 === r1 && c0 === c1) return a;
  return `${a}:${colName(Math.max(c0, c1))}${Math.max(r0, r1) + 1}`;
}
