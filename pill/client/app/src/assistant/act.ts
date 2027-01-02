// The Assistant as the first screen meets it: a command sent (`act`) and how many senders wait (`useWaiting`). What its
// own screens read is in `data.ts`, which says these too. The tests' stand-in is kept here, as a command goes to it.

import { createMemo, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { send, useRows } from "../sync";
import { humanError } from "./humanError";
import type { ThreadPage } from "./logic";

/** What a command came back with: done (with what it made, an `audit_id` among it, and the hub's revision it was done at), or refused in plain words. */
export type Acted = { ok: true; output: Record<string, unknown>; rev?: number } | { ok: false; reason: string };

/** A revealed attachment's bytes, as `assistant.request.attachment` gives them. */
export interface HeldBytes {
  media_type: string;
  bytes_b64: string;
}

/** A stand-in the tests put in: rows by kind, the threads, and how a command changes them. */
export interface Fixture {
  rows: Record<string, Row[]>;
  /** The machines and places not read yet, though the workspace is. */
  placesUnread?: boolean;
  /** How long the hub takes to answer a command, in ms. */
  slow?: number;
  /** How long after its answer a command's change to the rows shows, in ms. */
  rowsLate?: number;
  threads: Record<string, ThreadPage>;
  apply(name: string, args: Record<string, unknown>): { ok: true; output?: Record<string, unknown> } | { ok: false; reason: string };
  /** A held attachment, once revealed; throws for one that is not. */
  attachment(args: { request: string; message: string; part: number }): HeldBytes;
}

const [fixture, setFixtureSignal] = createSignal<Fixture | null>(null, { ownedWrite: true });
/** Bumped each time the stand-in's rows change, so what reads them reads again. */
const [tick, setTick] = createSignal(0, { ownedWrite: true });
export const sent: Array<{ name: string; args: Record<string, unknown> }> = [];
export function setFixture(f: Fixture | null): void {
  sent.length = 0;
  setFixtureSignal(() => f);
  setTick((n) => n + 1);
}
export { fixture, tick };
export const usingFixture = (): boolean => !!fixture();

const str = (v: unknown) => (typeof v === "string" ? v : "");

/** How many senders wait for the owner's OK: the sidebar's count. */
export function useWaiting(): Accessor<number> {
  const real = useRows("assistant_request", () => ({ kind: "assistant_request", where: { state: "waiting" } }));
  return createMemo(() => {
    tick();
    const f = fixture();
    return f ? (f.rows.assistant_request ?? []).filter((r) => str(r.state) === "waiting").length : real().length;
  });
}

/** A command: to the hub, or applied to the stand-in. A refusal comes back in words a person reads, never the hub's own. */
export async function act(name: string, args: Record<string, unknown>): Promise<Acted> {
  const f = fixture();
  if (f) {
    sent.push({ name, args: JSON.parse(JSON.stringify(args)) });
    if (f.slow) await new Promise((done) => setTimeout(done, f.slow));
    const out = f.apply(name, args);
    const show = () => setTick((x) => x + 1);
    if (f.rowsLate) setTimeout(show, f.rowsLate);
    else show();
    return out.ok ? { ok: true, output: out.output ?? {} } : { ok: false, reason: humanError(out.reason) };
  }
  try {
    const a = await send(name, args).answer;
    if (a.ok) {
      const output = (a as { output?: unknown }).output;
      return { ok: true, output: output && typeof output === "object" ? (output as Record<string, unknown>) : {}, rev: a.rev };
    }
    return { ok: false, reason: humanError((a as { reason?: unknown }).reason) };
  } catch (e) {
    return { ok: false, reason: humanError(e instanceof Error ? e.message : String(e)) };
  }
}
