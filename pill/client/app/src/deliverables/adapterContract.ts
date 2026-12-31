// The locked contract between `DeliverableSurface` and every adapter that draws a deliverable inside it: DL-2B1's
// Office adapter and DL-2B2's PDF, media, 3D, data and code adapters. Structural only (types and constant words), so
// both waves build against it in parallel and DL-2C plugs either in with one `registerDeliverableAdapters` call.
//
// Changing a name or a field here is a contract change: both waves and DL-2C move together.

import type { Component } from "solid-js";
import { closed } from "./around";
import type { CompareChange } from "./notes/notesModel";
import type { DeliverableNoteId, DeliverableNoteRecord, DeliverableRecord, DeliverableRevisionRecord, DeliverableSelector, SelectorKind } from "./types";
import "../i18n/catalogs/en/deliverables";
import { t } from "../i18n/t";

/** Where a deliverable is shown. `compare` is a mode of the full page; `mobile` is a phone's full screen. */
export type DeliverablePlacement = "inline" | "panel" | "fullpage" | "compare" | "mobile";
export const DELIVERABLE_PLACEMENTS: readonly DeliverablePlacement[] = ["inline", "panel", "fullpage", "compare", "mobile"];

/**
 * The save state an adapter reports. Every editable file saves itself (`AUTOSAVE_MS` after the last edit): the chrome
 * says nothing while edits wait or a save lands, only Read-only, Conflict, or Save failed (`SaveStateDetail.failed`).
 */
export type SaveState = "saved" | "saving" | "unsaved" | "conflict" | "readonly" | "proposed";

/** The one word per save state. */
export const SAVE_STATE_WORDS: Readonly<Record<SaveState, string>> = {
  get saved() { return t("deliverables.state.saved"); },
  get saving() { return t("deliverables.state.saving"); },
  get unsaved() { return t("deliverables.state.unsaved"); },
  get conflict() { return t("deliverables.state.conflict"); },
  get readonly() { return t("deliverables.state.readOnly"); },
  get proposed() { return t("deliverables.rev.isProposed"); },
};

/**
 * How long after the last edit every editable file saves itself (Office, PDF, text, code, CSV): one save in flight at a
 * time, edits made meanwhile saved by one follow-up save once it lands.
 */
export const AUTOSAVE_MS = 700;

/** What a failed save's notice adds, as a conflict's does: nothing typed is lost. */
const editsKept = (): string => t("deliverables.state.kept");

/** A failed save's words with the reassurance after them (once): `Couldn't upload pricing.ts. Your edits are kept here.` */
export function keptWords(message: string): string {
  const m = message.trim();
  if (!m) return editsKept();
  if (m.includes(editsKept())) return m;
  return t("deliverables.list.then", { a: closed(m), b: editsKept() });
}

export type DeliverableAdapterKind = "office" | "pdf" | "image" | "audio" | "video" | "model3d" | "data" | "code" | "markdown" | "diff" | "html" | "archive";

/** The app's chrome theme. Documents keep true paper unless `dimPaper`. */
export type DeliverableTheme = "dark" | "light";

/**
 * What an adapter can do with one file type, asked before it is mounted. The same shape as DL-2B2's
 * `adapters/types.ts` (Hive ruling, `#10613` P1-2), so either wave's adapters register here with no cast.
 */
export interface DeliverableCapabilities {
  /** It draws the file. */
  view: boolean;
  /** Its selections anchor notes. */
  annotate: boolean;
  /** It can change the file (still subject to `readOnly`). */
  edit: boolean;
  /** It can search the file's text. */
  search: boolean;
  /** It reports a navigator (sheet tabs, outline, filmstrip…) through `onOutlineChange`. */
  outline: boolean;
  /** It can show two revisions side by side in `compare`. */
  compare: boolean;
  /** The selector kinds its selections make. */
  selectors: readonly SelectorKind[];
  /** A higher-fidelity tier exists for this file (a hub-derived asset: a table view). */
  tierUpgrade?: boolean;
}

/** A note as the surface hands it to an adapter: the record plus its marker number (1-based), as the rail shows it. */
export type DeliverableSurfaceNote = DeliverableNoteRecord & { number: number };

/** One navigator entry: a sheet, a heading, a slide, a chapter. */
export interface OutlineItem {
  id: string;
  title: string;
  /** 0 for top level. */
  depth: number;
  active?: boolean;
  /** Selecting it moves there: the anchor it stands for. */
  selector?: DeliverableSelector;
  children?: OutlineItem[];
}

/** Extra words an adapter sends with a save state (a version on save, why a save failed). */
export interface SaveStateDetail {
  version?: string | null;
  /**
   * With `saved`: the sha256 of the bytes that save stored, when known. The surface takes the revision that save made as
   * its own (by `version`, else by these bytes when the hub said no version) and keeps the mount: no remount, so focus,
   * caret, scroll, mode and undo stay as they are.
   */
  sha256?: string | null;
  message?: string;
  /**
   * With `unsaved`: the last save failed for a reason other than a conflict (`message` says why). The bar says
   * "Save failed"; nothing is retried by itself until the next edit, Retry or Cmd/Ctrl+S.
   */
  failed?: boolean;
  /**
   * Redactions are staged and not yet applied (a PDF's): they are never saved by themselves, so leaving the page asks
   * first while they wait.
   */
  stagedRedactions?: boolean;
  /**
   * An editor's open box holds words not yet staged (a paragraph, a cell, a text box being typed): they stage
   * themselves a pause after the last key, and leaving the page meanwhile asks first. A form value the PDF engine refused
   * counts too, for as long as its field keeps it, and so does a PDF edit its engine is still staging.
   */
  openDraft?: boolean;
  /** Edits not yet saved, when the adapter counts them (`Unsaved` stays a word; the tray may show the count). */
  pendingEdits?: number;
  /**
   * Nothing is pending any more without a save (unsaved edits were dropped with the person's yes, or the view
   * unmounted): the surface goes back to the word it opened with. Never a claim that anything was saved.
   */
  reset?: boolean;
}

/** How Compare lays two revisions out: beside each other, or one over the other under a divider. */
export type CompareLayout = "side" | "slider";

export interface DeliverableAdapterProps {
  deliverable: DeliverableRecord;
  revision: DeliverableRevisionRecord | null;
  /** The bytes, as the hub streams them (`/files/stream/<ticket>`). */
  fileUrl: string;
  placement: DeliverablePlacement;
  theme: DeliverableTheme;
  /** False (true white paper) unless the person turned on Dim paper. */
  dimPaper: boolean;
  readOnly: boolean;
  /** The notes to draw markers for, already filtered by the surface, each with the rail's number. */
  notes: readonly DeliverableSurfaceNote[];
  selectedNoteId: DeliverableNoteId | null;
  /** The current anchor, a bare selector (the surface words it with `describeSelector`). */
  activeSelection: DeliverableSelector | null;
  /**
   * The surface's one Notes drawer is open (`#19158` 1): with `!readOnly`, the canvas annotates directly (a picture or a
   * PDF page takes a click as a pin and a drag as a box; media anchors its playhead, a drag on its timeline a range),
   * with no mode button of its own. Closed (or left out), the canvas reads; selections still anchor passively.
   */
  notesOpen?: boolean;
  onSelectAnchor: (selector: DeliverableSelector | null) => void;
  onNoteSelect: (id: DeliverableNoteId | null) => void;
  onSaveStateChange: (state: SaveState, detail?: SaveStateDetail) => void;
  onOutlineChange?: (items: readonly OutlineItem[]) => void;
  /**
   * In Compare, on the main side only: the other revision and its bytes' address, for an adapter that can say what
   * changed between them (Office's semantic summary).
   */
  compareWith?: { revision: DeliverableRevisionRecord; fileUrl: string } | null;
  /**
   * In Compare, on the main side only, for a kind that can lay one revision over the other (a picture): `slider`, both
   * in one frame under a divider; `side`, each on its own side. Left out where the slider is not offered.
   */
  compareView?: CompareLayout;
  /** The other revision could not be drawn over this one (its address ran out, a format the browser has no reader for). */
  onCompareViewLost?: () => void;
  /**
   * In Compare, on the main side only: what the adapter found changed between `compareWith` and this revision, for the
   * stepper to walk (so it never says "No differences" beside the adapter's own summary); null when it has none to say.
   */
  onCompareChanges?: (changes: readonly CompareChange[] | null) => void;
}

/**
 * One of an adapter's own tools (DELIVERABLES_UNIFIED_SPEC 5.5, 17.3): in the bar's middle slot from 880px of surface,
 * else in the tool row; a kind with one or two puts them in More instead.
 */
export interface AdapterTool {
  id: string;
  label: string;
  /** The sprite's symbol to draw it as (`design/sprite.svg`); `label` is then its name and its tip. Left out, its word. */
  icon?: string;
  /** A two-way tool (Wrap lines, Preview and Source): pressed or not. */
  pressed?: boolean;
  disabled?: boolean;
  run: () => void;
}

/** One entry of More from the adapter (Fit, Actual size, Preview, Source, Wireframe, Wrap lines). */
export interface AdapterMenuItem {
  id: string;
  label: string;
  /** A checked entry (Wrap lines on). */
  checked?: boolean;
  disabled?: boolean;
  run: () => void;
}

/** What the surface asks an adapter for when it draws its chrome: the adapter's own tools, More, row and navigator. */
export interface AdapterChromeContext {
  deliverable: DeliverableRecord;
  revision: DeliverableRevisionRecord | null;
  placement: DeliverablePlacement;
  readOnly: boolean;
}

/** Where a kind's navigator stands: at the body's start (an outline, a filmstrip) or at the foot (sheets, pages). */
export interface AdapterNav {
  at: "start" | "foot";
}

export interface DeliverableAdapter {
  id: string;
  kind: DeliverableAdapterKind;
  /** `ext` is lower case, without the dot (`xlsx`), or "" when the name has none. */
  canHandle: (mime: string, ext: string) => boolean;
  capabilities: (mime: string, ext: string) => DeliverableCapabilities;
  Component: Component<DeliverableAdapterProps>;
  /**
   * The tools for the bar's middle slot (17.3). Optional: an adapter that leaves it out draws its tools into the
   * slot itself through the host (`ChromeTools`), as DL-2B's adapters do.
   */
  tools?: (ctx: AdapterChromeContext) => readonly AdapterTool[];
  /** Its own entries of More, the first group there (5.6). */
  menu?: (ctx: AdapterChromeContext) => readonly AdapterMenuItem[];
  /** Its own row under the bar (a spreadsheet's formula line). */
  row?: Component<AdapterChromeContext>;
  /** Where its navigator stands, when it has one (`onOutlineChange`). */
  nav?: (ctx: AdapterChromeContext) => AdapterNav | null;
}
