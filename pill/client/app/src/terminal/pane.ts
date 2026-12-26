// How one pane stands, worked out from its terminal's events: Catching up, Reconnecting, ended, gone, refused. Pure: a
// state and an event give the next state.

import type { TerminalEvent } from "@pill/sync";
import { REMOTE_OFF, isGone } from "./reasons";

export interface Pane {
  /** Lagged: its output comes again from the start. */
  catching: boolean;
  /** Its machine, or the line, away for now. */
  offline: boolean;
  /** Why it can't be watched here any more. */
  gone: string | null;
  /** Ended; `code` null where no exit was heard: it was closed, here or on another device. */
  exited: { code: number | null; signal?: string } | null;
  /** Its machine refused input: remote commands are off there. */
  refusedOff: boolean;
}

export const paneOf = (session: { exited: boolean; exit_code?: number }, catching = false): Pane => ({
  catching,
  offline: false,
  gone: null,
  exited: session.exited ? { code: session.exit_code ?? null } : null,
  refusedOff: false,
});

/** `p` after an event of its terminal. */
export function paneAfter(p: Pane, k: TerminalEvent["event"]): Pane {
  switch (k.kind) {
    case "exit":
      return { ...p, exited: { code: k.exit_code, ...(k.signal ? { signal: k.signal } : {}) } };
    case "status":
      // Closed from another device: said here as its status alone. One that ended says how a moment later (`exit`).
      return k.exited && !p.exited ? { ...p, exited: { code: null } } : p;
    case "lagged":
      return { ...p, catching: true };
    case "resubscribed":
      // Watched again, whatever was wrong before. It may have ended while it was away.
      return { ...p, catching: false, offline: false, gone: null, exited: p.exited ?? (k.session.exited ? { code: k.session.exit_code ?? null } : null) };
    case "node_state":
      return { ...p, offline: !k.online };
    case "input_refused":
      return k.reason.includes(REMOTE_OFF) ? { ...p, refusedOff: true } : p;
    case "gone":
      return { ...p, gone: p.gone ?? k.reason };
    default:
      return p;
  }
}

/** How an ended one is said: its signal, its exit code, or Closed. `clean`: it ended well, or was closed. */
export function exitOf(x: NonNullable<Pane["exited"]>): { word: string; icon: string; clean: boolean } {
  if (x.signal) return { word: `Signal ${x.signal}`, icon: "i-fault", clean: false };
  if (x.code === null) return { word: "Closed", icon: "i-term", clean: true };
  return { word: `Exited ${x.code}`, icon: x.code === 0 ? "i-check" : "i-fault", clean: x.code === 0 };
}

/** `p` after its first subscribe was refused: over for the three reasons that are, else a matter of time. */
export function paneRefused(p: Pane, reason: string): Pane {
  if (isGone(reason)) return { ...p, gone: p.gone ?? reason };
  if (reason.includes(REMOTE_OFF)) return { ...p, refusedOff: true };
  return { ...p, offline: true };
}

/** A pane's own watch of its terminal, from its first subscribe to its leaving: which late word still counts. */
export class Watch {
  /** Watched: its first subscribe answered, or watched again since. */
  on = false;
  private done = false;
  private readonly gone: (reason: string) => void;

  /** `gone` is told why it can't be watched here any more: once at most, and never of a pane already taken away. */
  constructor(gone: (reason: string) => void) {
    this.gone = gone;
  }

  /** `p` after its first subscribe was refused. Watched again since, one that only passes is old news (it timed out). */
  refused(p: Pane, reason: string): Pane {
    return this.on && !isGone(reason) ? p : paneRefused(p, reason);
  }

  over(reason: string): void {
    if (this.done) return;
    this.done = true;
    this.gone(reason);
  }

  /** The pane is taken away. */
  leave(): void {
    this.done = true;
  }
}
