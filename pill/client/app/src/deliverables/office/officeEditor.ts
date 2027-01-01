// The contract between `OfficeView` (the one built-in Office surface) and its three editors: the session they draw and
// stage on, whether editing is on, and the shared words. Each editor draws its own contextual tool row in its body;
// Undo, Redo, Save and the capability disclosure are `OfficeView`'s: a document's and a workbook's strip takes them
// (`strip`), a deck's stay in the surface's bar.

import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { DeliverableAdapterProps } from "../adapterContract";
import type { OfficeEditSession, SessionView } from "./editSession";
import type { CellWrite } from "./officeOps";
import type { OfficePatch } from "./officeTypes";
import type { Stamp } from "./redlineModel";

export interface OfficeEditorApi {
  session: OfficeEditSession;
  /** The document as the staged edits make it: redraw from it whenever it changes. */
  view: Accessor<SessionView>;
  /** Editing is on: not read-only, a host that stores bytes, an OOXML file the engine can write, not saving. */
  canEdit: Accessor<boolean>;
  /**
   * The file may be edited here at all (Iter 1.5 P2-1): `canEdit` but for what passes (a save on its way, a conflict,
   * held edits). Which chrome is drawn (the edit strip or the View-only one) keys off this, so a save never flashes
   * View only; whether a tool is pressable still keys off `canEdit`.
   */
  mayEdit: Accessor<boolean>;
  /** An edit or a save is in flight. */
  busy: Accessor<boolean>;
  /**
   * Stages one edit (one undo step) and redraws from the result. False when the engine refused it: the reason is
   * already said in the surface's notice line, and nothing changed. `at`: when its words were finished (`asked`), for
   * words that wait on something before they are staged. `cell`: a table cell's words written in place, which `ops` are
   * or, the cell written whole, what is staged instead where that is refused.
   */
  stage: (label: string, ops: OfficePatch[], at?: number, cell?: CellWrite | null) => Promise<boolean>;
  /**
   * Undoes this editor's own newest edits at once (`steps`: each one's `ops` as handed to `stage`, oldest first): an open
   * box's pause-saves, as Escape drops its words. False, nothing changed or said, when they are not the newest ones done.
   */
  takeBack: (steps: readonly (readonly OfficePatch[])[]) => Promise<boolean>;
  /**
   * Undo (`redo` false) or Redo, the same one wherever it is asked (the bar, a menu, a key): an open box's words are
   * staged first, and are what Undo undoes; refused, nothing is undone. Resolves once it has run, never rejects.
   */
  history: (redo: boolean) => Promise<void>;
  /**
   * Marks an edit asked for now (a cell left, Enter, a tool pressed) that waits on something before it is staged: handed
   * on to `stage` or `refused`, so Undo tells an edit asked before it from one asked after, whichever is answered first.
   * One that comes to nothing (no words changed, a tool with nothing to do) leaves it unused: nothing waits for it.
   */
  asked?: () => number;
  /**
   * Words this editor refused itself, before they reached `stage` (a cell's list rule, a picture no longer there): said
   * as `stage` says its own refusals to Undo, so words refused last are never taken for an earlier edit's landing.
   * `at`: when they were finished (`asked`); left out, now.
   */
  refused?: (at?: number) => void;
  /** Targets the capability map says are kept but not editable here (`block:3`, `slide:0/shape:4`, `sheet:Sales`). */
  locked: Accessor<ReadonlySet<string>>;
  /** Says one calm line in the surface's notice. */
  say: (text: string) => void;
  /**
   * A Word file's tracked changes and margin comments are reviewed here (`docx_track_changes_ui`): the hub offers it.
   * `stage` then writes every edit as a tracked one while Track is on.
   */
  redline?: Accessor<boolean>;
  /** Who a comment or a tracked change made here is by (the member's own name), and the time now. */
  stamp?: () => Stamp;
  /**
   * Registers what commits this editor's open draft (a cell, a paragraph or a shape's text being typed, speaker notes):
   * Save, Cmd/Ctrl+S and the close guard run it, then wait for every edit in flight, before deciding what is unsaved.
   * It resolves once the draft is staged (or there was none). Returns the remover.
   */
  onFlush: (fn: () => Promise<unknown> | unknown) => () => void;
  /**
   * Instant auto-save (#43660): an open box holds words not yet staged (`true`), or no longer does (`false`). Leaving
   * the page asks first meanwhile, and a hidden page commits the box; the pause stages it by itself (`idleStage`).
   */
  draft?: (open: boolean) => void;
  /**
   * Registers what stages this editor's open box now without closing it (Step 4b P2-B): a page hidden (another app,
   * another tab) saves what was typed and comes back to the box still open. Returns the remover.
   */
  onStageOpen?: (fn: () => Promise<unknown>) => () => void;
}

export interface OfficeEditorProps extends DeliverableAdapterProps {
  api: OfficeEditorApi;
  /** A card (`inline`) or the read-only side of Compare: drawn compact, no tool row. */
  compact: boolean;
  /**
   * `OfficeView`'s own tools, for an editor that draws one strip of tools (Iter 1.5): `lead` (Undo, Redo and Save, while
   * there is something to walk or save) starts it, `trail` (the capability disclosure) ends its tools (a document's
   * Edit | Pages switch alone comes after it, and ends the strip). Left out, the surface's bar holds them.
   */
  strip?: { lead: () => JSX.Element; trail: () => JSX.Element; viewOnlyWhy?: () => boolean };
}
