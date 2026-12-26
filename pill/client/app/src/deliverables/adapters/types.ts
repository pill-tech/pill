// The locked structural contract every deliverable adapter meets (DL-2B2, `#10188`), shared with DL-2B1's
// `DeliverableSurface` registry by shape alone: TypeScript's structural typing makes an adapter here drop-in for the
// surface without either side importing the other. Selectors mirror DL-1C's `DeliverableSelector`
// (`crates/proto/src/deliverable.rs`) field for field: snake_case, tagged by `kind`, 0-based `page_index` and
// `slide_index`, microsecond `start_us`/`end_us` (integers at most 2^53 - 1), normalized `[0, 1]` regions, 1-based
// inclusive code lines, and a text range whose UTF-16 length is its `exact` text's.

import type { Component } from "solid-js";

/** Where a deliverable is shown: one surface, five placements. */
export type DeliverablePlacement = "inline" | "panel" | "fullpage" | "compare" | "mobile";

/** The save state, as a word in the top bar. */
export type SaveState = "saved" | "saving" | "unsaved" | "conflict" | "readonly" | "proposed";

/** Which adapter family draws a deliverable. */
export type DeliverableAdapterKind = "office" | "pdf" | "image" | "audio" | "video" | "model3d" | "data" | "code" | "markdown" | "diff" | "html";

/**
 * A rectangle in a page's, slide's or frame's own coordinates, each in `[0, 1]`, inside it (`x + w`, `y + h` <= 1).
 * On a PDF page it is of the page as shown, with the page's own `/Rotate` applied (no view rotation is offered).
 */
export interface NormalizedRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Where in a deliverable a note (or a change) is: DL-1C's `DeliverableSelector`, tagged by `kind`. */
export type DeliverableSelector =
  | { kind: "cells"; sheet_id?: string; sheet_name: string; range: string; value_quote?: string }
  | { kind: "text"; block_id?: string; exact: string; prefix?: string; suffix?: string; utf16_start?: number; utf16_end?: number }
  | { kind: "slide"; slide_id?: string; slide_index: number; shape_id?: string; rect?: NormalizedRect }
  | { kind: "page"; page_index: number; rect?: NormalizedRect; text_quote?: string }
  | { kind: "time"; start_us: number; end_us?: number; track_id?: string; frame_index?: number }
  | { kind: "geometry"; x: number; y: number; w: number; h: number; label?: string }
  | { kind: "model"; mesh_path?: string; world_pos: [number, number, number]; normal?: [number, number, number]; camera?: [number, number, number, number, number, number] }
  | { kind: "dom"; css_selector: string; xpath?: string; text_quote?: string }
  | { kind: "code"; path?: string; start_line: number; end_line: number; snippet_hash?: string }
  | { kind: "record"; table: string; primary_key: string; column?: string }
  | { kind: "whole" };

export type SelectorKind = DeliverableSelector["kind"];

/** One selector variant, by its kind. */
export type SelectorOf<K extends SelectorKind> = Extract<DeliverableSelector, { kind: K }>;

/** Where a deliverable's bytes live (DL-1C `DeliverableSource`). */
export type DeliverableSource =
  | { kind: "node"; node: string; place?: string | null; path: string }
  | { kind: "artifact"; attachment: string }
  | { kind: "provider"; provider: string; external_id: string; url?: string | null };

/**
 * The deliverable an adapter draws, as much of DL-1C's `Deliverable` as an adapter reads. `mtime_ns` is opaque
 * metadata only (a string or bigint as the wire has it): never compared numerically as a JS `number`, which loses
 * nanoseconds past 2^53.
 */
export interface DeliverableInfo {
  id: string;
  name: string;
  media_type: string;
  source?: DeliverableSource;
  project?: string | null;
  thread?: string | null;
  head_revision?: string | null;
  external_version?: string | null;
  /** How many revisions it has; a hub page's (`page:<id>`) is its version, which names its interactive view's state. */
  revision_count?: number;
  mtime_ns?: string | bigint | null;
}

/** The revision an adapter shows (DL-1C `DeliverableRevision`, the parts an adapter reads). */
export interface DeliverableRevisionInfo {
  id: string;
  seq: number;
  state?: "committed" | "proposed" | "rejected" | "superseded";
  sha256?: string;
  byte_size?: number;
}

/** A note pinned on the deliverable (DL-1C `DeliverableNote`, the parts an adapter draws). */
export interface DeliverableNoteInfo {
  id: string;
  selector: DeliverableSelector;
  body: string;
  status: "open" | "resolved";
  batch_state?: "draft" | "sent";
  /** The revision it was written on; on any other, `remap_state` says whether its place is there. */
  revision?: string;
  remap_state?: "exact" | "mapped" | "ambiguous" | "orphaned";
  /** Where the hub found its place again, and on which revision (`noteSelectorFor`). */
  remapped_revision?: string;
  remapped_selector?: DeliverableSelector;
  /** Its number on the canvas (1-based), as the notes rail numbers it. */
  number?: number;
}

/** One entry of a navigator outline (a PDF's bookmarks, a document's headings, a dataset's columns). */
export interface OutlineItem {
  id: string;
  title: string;
  depth: number;
  /** Where choosing it goes. */
  selector?: DeliverableSelector;
  children?: OutlineItem[];
}

/** What an adapter can do with a given file. */
export interface DeliverableCapabilities {
  view: boolean;
  annotate: boolean;
  edit: boolean;
  search: boolean;
  outline: boolean;
  compare: boolean;
  /** The selector kinds it makes. */
  selectors: readonly SelectorKind[];
  /** Whether a higher-fidelity tier exists for this file (a hub-derived asset). */
  tierUpgrade?: boolean;
}

export interface DeliverableAdapterProps {
  deliverable: DeliverableInfo;
  revision: DeliverableRevisionInfo | null;
  /** The authenticated, HTTP-Range-capable stream address (`/files/stream/<ticket>`) of the revision's bytes. */
  fileUrl: string;
  placement: DeliverablePlacement;
  theme: "dark" | "light";
  /** Opt-in dim paper; documents are never CSS-inverted. */
  dimPaper: boolean;
  readOnly: boolean;
  notes: readonly DeliverableNoteInfo[];
  selectedNoteId: string | null;
  activeSelection: DeliverableSelector | null;
  /** The surface's Notes drawer is open: with `!readOnly`, the canvas annotates directly (`adapterContract.ts`). */
  notesOpen?: boolean;
  onSelectAnchor: (selector: DeliverableSelector) => void;
  onNoteSelect: (noteId: string) => void;
  /** The save state; with `detail`, a version saved, why a save failed, edits waiting, or a return to the opening word. */
  onSaveStateChange: (
    state: SaveState,
    detail?: { version?: string | null; sha256?: string | null; message?: string; failed?: boolean; stagedRedactions?: boolean; openDraft?: boolean; pendingEdits?: number; reset?: boolean },
  ) => void;
  onOutlineChange?: (outline: OutlineItem[]) => void;
  /** In Compare, on the main side only: the other revision and its bytes' address (`adapterContract.ts`). */
  compareWith?: { revision: DeliverableRevisionInfo; fileUrl: string } | null;
  /** In Compare: beside each other, or one over the other under a divider, for a kind that can (a picture). */
  compareView?: "side" | "slider";
  /** The other revision could not be drawn over this one. */
  onCompareViewLost?: () => void;
}

export interface DeliverableAdapter {
  id: string;
  kind: DeliverableAdapterKind;
  /** Whether this adapter draws a file of this MIME type and extension (lowercase, no dot; either may be empty). */
  canHandle: (mime: string, ext: string) => boolean;
  capabilities: (mime: string, ext: string) => DeliverableCapabilities;
  Component: Component<DeliverableAdapterProps>;
}
