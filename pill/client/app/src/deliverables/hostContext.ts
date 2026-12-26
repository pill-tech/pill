// What the surface lends the adapter mounted in it, beyond its props: where its tools go (the chrome's center slot,
// or a phone's bottom bar), and, when the host can store bytes, how a save hands them over. Optional for an
// adapter: one that ignores it draws its tools in its own body and stays read-only.

import { createContext, useContext } from "solid-js";
import type { DeliverableRevisionId } from "./types";
import type { DeliverableImageNotes } from "./noteSinkBridge";

export interface DeliverableSaveInfo {
  name: string;
  mediaType: string;
  /**
   * The revision the edits were made on: the host sends it as `expect_head`, so a commit that landed meanwhile (an
   * agent's, another tab's) is refused, never overwritten (`#10613` P2-9). Null when the file had no revision yet.
   */
  expectHead: DeliverableRevisionId | null;
  /** The sha256 of the bytes the edits were made on, when known (for a node file's compare-and-swap). */
  expectSha256: string | null;
  /**
   * The sha256 (lowercase hex) of the bytes being saved, when the caller has it already: the sink commits with it
   * rather than hashing them again (a large file on a phone hashes once per save, not twice).
   */
  sha256?: string;
  /** The revision's summary; left out, "Edited in Pill" ("Uploaded revised file" for More's upload). */
  summary?: string;
  /** How far the save has gone, 0 to 1 (a large upload says so as it goes). */
  onProgress?: (done: number) => void;
  /**
   * Said once the hub has committed the save, before anything is read again (a host that reads the file's revisions
   * after a save calls it first): the surface knows the revision for its own before the head it moved arrives.
   */
  onCommitted?: (saved: DeliverableSaved) => void;
}

/** A save refused because the file moved on: the surface says Conflict, not Unsaved. */
export class DeliverableSaveConflict extends Error {
  readonly conflict = true;
  constructor(message = "The file changed since you opened it") {
    super(message);
    this.name = "DeliverableSaveConflict";
  }
}

/** Whether a save failure is a conflict: a `DeliverableSaveConflict`, or any error carrying `conflict: true`. */
export function isSaveConflict(e: unknown): boolean {
  return typeof e === "object" && e !== null && (e as { conflict?: unknown }).conflict === true;
}

/** What a save resolves with: the revision the hub made (null when it said none) and the sha256 of the bytes stored. */
export interface DeliverableSaved {
  version: string | null;
  sha256?: string | null;
}

export interface DeliverableSaveSink {
  /**
   * Stores the edited file as a new revision; resolves with the version the hub gave it. Rejects with a
   * `DeliverableSaveConflict` (or an error with `conflict: true`) when `expectHead`/`expectSha256` no longer hold.
   */
  save: (bytes: Blob, info: DeliverableSaveInfo) => Promise<DeliverableSaved>;
}

/**
 * An adapter's own Find (an Office editor's Find and replace bar): the surface's Find in file opens it in place of its
 * own field, so one Find bar stands at a time. `isOpen` is read as a signal: the bar's Find button follows it.
 */
export interface DeliverableFindHandler {
  open: () => void;
  close: () => void;
  isOpen: () => boolean;
}

/** Asked before a change would drop unsaved edits (a revision switch, Discard edits): true to go on. */
export type ConfirmDiscard = (message: string) => boolean | Promise<boolean>;

export interface DeliverableHost {
  /**
   * The element the adapter's tools are drawn into, once mounted. `inBar`: for a tool the file keeps in the bar at any
   * width (`ChromeTools`' `kept`: a PDF's Edit), never the row under a narrow bar; a phone's bottom bar stays its place.
   */
  toolsMount: (inBar?: boolean) => HTMLElement | null;
  /**
   * The tools fill their bar from its start here (a phone's bottom bar, or its one bar on its side), so a kept tool
   * stands first, not last: the start is the end that never moves. It is then never over the tray's Send updates, which
   * arrives at the foot's end.
   */
  keptFirst?: () => boolean;
  /**
   * This mount draws no tools of the surface's bar (`ChromeTools` draws nothing): Compare's other side, whose bar is
   * the one the side in view already fills. A view's own tool row in its body (a PDF's pages, a picture's zoom) is its
   * own and stays.
   */
  noTools?: boolean;
  /**
   * A phone's top bar keeps a place of its own for a file's history (Undo and Redo, while there is a step to walk),
   * beside Notes and More, as a native editor's navigation bar does: its formatting strip stands at the foot. Null
   * anywhere else, and while it is not mounted.
   */
  navMount?: () => HTMLElement | null;
  /**
   * The file's tools would take the row under a narrow bar (under 880px of surface, never a phone): a file that draws
   * its own strip (an Office editor's, a PDF editor's) folds them into it instead, so no second row stacks over it.
   */
  toolsInRow?: () => boolean;
  /** The surface's own bar shows Download now (Expanded, with the room for it): a view beside it offers no second one. */
  downloadInBar?: () => boolean;
  saveSink: DeliverableSaveSink | null;
  /** The member's own display name, for what a file records an author for (a Word file's changes and comments); null until known. */
  memberName?: () => string | null;
  /** Asks the person before unsaved edits are dropped; without one, the browser's own confirm is used. */
  confirmDiscard?: ConfirmDiscard;
  /**
   * Adds a step the surface runs before it closes (Close, Back, a placement that unmounts the file): it resolves true to
   * go on, false to stay. Unsaved Office edits are saved here first (DL-2A R-5). Returns the remover.
   */
  guardClose?: (step: () => Promise<boolean>) => () => void;
  /**
   * Adds a step "Send updates to thread" runs before it reads the member's edits (`#19158` P1-1): it saves what the
   * adapter has staged now and resolves null once nothing is left unsaved, else its own words for why not (a conflict,
   * a save that failed), and nothing is sent. Returns the remover.
   */
  flushEdits?: (step: () => Promise<string | null>) => () => void;
  /**
   * A fresh address for the file in view, when the one it was given ran out (a stream ticket lives 120s after its last
   * use and 15 minutes at most): media and PDFs ask again once when a read is refused. Null when there is none.
   */
  remintFileUrl?: () => Promise<string | null>;
  /** The hub's line count, one more each time a line opens (`sync.ts` `link`): a read that broke off is made again then. */
  line?: () => number;
  /**
   * Saves the whole file in view as the host's own Download does (a fresh address that says "attachment", or the bytes
   * held here), never a link that leaves the app: a text shown a window at a time offers it for the rest. Absent where
   * the surface offers no Download (More has none: no host Download and no safe address) or the host has none for this
   * side (Compare's other side).
   */
  download?: () => Promise<void> | void;
  /** A Download of this view's is reading the file over the line: another press does nothing, and its button says so. */
  downloading?: () => boolean;
  /**
   * Whether More offers "Upload revised file" here (the current version of a live file of the hub's): an adapter that
   * tells the person to upload one says so only then. Read when used: it follows the placement and the revision.
   */
  offersUpload?: () => boolean;
  /**
   * The adapter finds in the file itself: Find in file (the bar's Find, More's, Cmd/Ctrl+F) opens the adapter's own bar
   * instead of the surface's field. Absent on Compare's other side, whose Find stays the surface's. Returns the remover.
   */
  registerFind?: (handler: DeliverableFindHandler) => () => void;
  /**
   * A phone held upright (the surface's mobile placement, 600px of it or under), or a short, wide surface (a phone on
   * its side, a low split: `isShortWide`): the top bar's own place for an adapter's Find, which takes the whole bar
   * while anything is in it, as a phone's Docs does. Null anywhere else (a tablet, a desktop, Compare), and while it is
   * not mounted.
   */
  findBarMount?: () => HTMLElement | null;
  /**
   * With `findBarMount`, the bottom bar's own place for the Find's Replace row: while anything is in it, it stands in
   * place of the file's tools, over the keys. Null wherever `findBarMount` is, and on a short, wide surface, whose one
   * bar holds the Replace too.
   */
  findFootMount?: () => HTMLElement | null;
  /**
   * A Markdown deliverable's notes, lent to the pictures inside it while notes can be written there: a picture opened
   * from the document takes notes on the deliverable itself, on that picture (`noteSinkBridge` `deliverable`). Null where
   * notes cannot be written (read only, an archived file, an older revision) or the file is no deliverable of the hub's.
   */
  imageNotes?: DeliverableImageNotes | null;
  /**
   * Opens the file big, as the bar's Expand does (Expanded; Full screen on a phone, where the host maps it): a click on a
   * picture's canvas in the panel. Absent wherever the bar offers no Expand (Expanded itself, Compare, a phone's
   * surface, a card) or the host cannot move the surface. Read when used: it follows the placement.
   */
  expand?: () => void;
}

/** Runs every close step in turn; the first that says stay stops the close. */
export async function runCloseGuards(steps: Iterable<() => Promise<boolean>>): Promise<boolean> {
  for (const step of [...steps]) {
    try {
      if (!(await step())) return false;
    } catch {
      return false;
    }
  }
  return true;
}

/** `run`, one at a time: a call made while one is on its way gets that one's answer, so a question is never asked twice. */
export function oneAtATime<T>(run: () => Promise<T>): () => Promise<T> {
  let now: Promise<T> | null = null;
  return () =>
    (now ??= run().finally(() => {
      now = null;
    }));
}

export const DeliverableHostContext = createContext<DeliverableHost | null>(null);

export function useDeliverableHost(): DeliverableHost | null {
  return useContext(DeliverableHostContext);
}

/** Asks through the host, else the browser; a page with neither (a server render) keeps the edits. */
export async function confirmDiscard(host: DeliverableHost | null, message: string): Promise<boolean> {
  if (host?.confirmDiscard) return host.confirmDiscard(message);
  if (typeof window !== "undefined" && typeof window.confirm === "function") return window.confirm(message);
  return false;
}
