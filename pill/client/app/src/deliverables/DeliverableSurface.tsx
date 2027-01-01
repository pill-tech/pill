// One surface for every deliverable, in five placements (a thread's card, the Side Panel, Expanded, Compare, a phone's
// Full screen), drawn as six regions placed by name (DELIVERABLES_UNIFIED_SPEC 3.1): bar, row, banner, body, nav and
// foot. A region that is not rendered leaves its own track at nothing, so the body always takes the one track that
// stretches. The bar has three slots: start, what it is (title, revision, the state word); middle, the file's own tools;
// end, where it is shown and what is said about it (Notes, Expand, More, Close), in the order of 5.6. The adapter draws
// the file; the surface keeps the session (selection, selected note, save state, Notes open, replies that wait) across
// placements, and owns Notes, the foot's one send, the proposal banner, Compare's stepper and Find in file.
//
// Notes is the one way a note is made on every kind of file (`#19158` 1): no adapter draws a Mark or Note button. The
// adapter is told whether Notes is open (`notesOpen`): open, its canvas annotates directly; closed, a selection still
// anchors passively and the Notes toggle stands a tone up, so pressing it opens the field already on that place. The foot's
// one send ("Send updates to thread") carries the member's edits not yet returned (`edits`) with their drafts and
// replies, in one batch the hub tells the thread of in one wake.

import { For, Loading, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import { Portal, type JSX } from "@solidjs/web";
import { Menu, MenuCheckboxItem, MenuContent, MenuItem, MenuItemIndicator, MenuRadioGroup, MenuRadioItem, MenuSeparator, MenuTrigger } from "@ui-sdk/solid/menu";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Toggle } from "@ui-sdk/solid/toggle";
import { BACK_MS, sheetDrag } from "../kit/sheetDrag";
import type { CompareLayout, DeliverableAdapter, DeliverablePlacement, DeliverableTheme, OutlineItem, SaveState, SaveStateDetail } from "./adapterContract";
import { IconTool } from "./ChromeTools";
import { useNativeFileDrag } from "../files/desktopNative";
import type { DragOut } from "../files/desktopNative";
import { hasFeature } from "../features";
import { imagePlan } from "./adapters/safety";
import { textUnsent } from "./holdCompat";
import { CompareDecision, CompareLayoutPick, CompareSideHead, CompareStepper } from "./CompareView";
import { clearFind, findCount, paintFind, stepMatch } from "./findInFile";
import { isPlatformFindKey, ownsFindKey } from "../kit/findInDoc";
import { localRangeOf } from "./localBytes";
import type { DeliverableImageNotes } from "./noteSinkBridge";
import { DeliverableHostContext, oneAtATime, runCloseGuards, type ConfirmDiscard, type DeliverableFindHandler, type DeliverableHost, type DeliverableSaveSink } from "./hostContext";
import { queueReply as queueReplyFor, queuedAttached, queuedReplies, renameQueuedReply, reopenReplies, spokenReplies, takeBatchReplies, type ReplyAttached, type ReservedReplies } from "./replyQueue";
import { fadesWhenCut, watchCut } from "./inlineClip";
import { NotesOverlay } from "./notes/NotesOverlay";
import {
  compareChanges,
  editNounFor,
  cardLabels,
  markerNumbers,
  partitionNotes,
  planDiscard,
  planDraftEdit,
  planKeepMine,
  planResolveProposal,
  proposalBanner,
  reconcileCompareChanges,
  supersederOf,
  traySummary,
  visibleNotes,
  liveNotes,
  withNumbers,
  anchorWords,
  notesHint,
  notesHintKind,
  planSendUpdates,
  sendUpdatesWord,
  updatesSummary,
  carriedArgs,
  applyNoteOps,
  createdNoteId,
  isOptimisticNote,
  noteUnnamed,
  optimisticDraft,
  optimisticReply,
  pendingNoteOps,
  renameNoteOps,
  replyCountOf,
  shownCarried,
  statusPatch,
  supersedeNoteOps,
  NOTE_OPS_KEEP_MS,
  OPTIMISTIC_NOTE,
  type CommandPlan,
  type NoteCarried,
  type NoteOp,
  type NotePatch,
  type NoteShown,
  type CompareChange,
  type NotesFilter,
  type QueuedReplies,
  type UnreturnedEditsSummary,
} from "./notes/notesModel";
import { PendingTray } from "./notes/PendingTray";
import { ProposalBanner } from "./notes/ProposalBanner";
import { officeKindOf, deliverableExt } from "./office/officeFormats";
import { resolveDeliverableAdapter } from "./registry";
// A release (NI-P2) and a pull request (NI-W2) are read alike here: each is the hub's own snapshot of a provider's object
// (`hubSnapshot.ts`), never a provider's document, never downloaded, uploaded over or dragged out raw.
import { isHubSnapshotDeliverable as isReleaseDeliverable } from "./hubSnapshot";
import { Ic, ago } from "../ui";
import { morph, type FilePlace } from "../shell/morph";
import { popoutMenu } from "../shell/popoutDesktop";
import { WorkingAssetBanner, WorkingAssetsStrip, useDeliverableName, useMediaRenders, useWorkingAssets } from "./WorkingAssets";
import { saveDirectUrl } from "../files/download";
import { sameRevisionRecord } from "./viewGuards";
import {
  barModel,
  trayEdits,
  effectiveReadOnly,
  eventStamp,
  initialSaveState,
  isDirty,
  isPostDragPress,
  isShortWide,
  mountKey,
  mountStep,
  nameParts,
  NOTES_RAIL_MIN,
  PLACEMENT_ACTIONS,
  placementCloses,
  revisionChip,
  revisionLabel,
  revisionPlain,
  revisionMenuOffered,
  revisionRows,
  revisionWhat,
  ownSaveMatches,
  saveFailed,
  shapeHeight,
  sheetStops,
  stateClass,
  stateWord,
  type OwnSave,
  defaultNotesOpen,
  PHONE_FIND_MAX,
  TOOLS_IN_BAR_MIN,
  COMPARE_SIDE_BY_SIDE_MIN,
  compareLayout,
  type DragLiftClock,
} from "./surfaceModel";
import { FileClose, FileLead, FileCount, focusStep, placeAmong, stepsDrawn, useStepKeys, type FileSiblings, type StepBy, type StepDir } from "./FileSteps";
import {
  DELIVERABLE_COMMANDS,
  aboutPlace,
  isSafeFileUrl,
  isSafeProviderUrl,
  validateSelector,
  type Actor,
  type DeliverableSelector,
  type DeliverableCommandName,
  type DeliverableId,
  type DeliverableNoteRecord,
  type DeliverablePinRecord,
  type DeliverableRecord,
  type DeliverableRevisionId,
  type DeliverableRevisionRecord,
  type ProposalDecision,
  type ThreadId,
} from "./types";
import { lessMotion } from "../appearance/motion";
import "../i18n/catalogs/en/deliverables";
import { localeNow } from "../i18n/current";
import { t } from "../i18n/t";

/** Where the surface is shown from: what its Back says, what More offers and what its one send does. */
export type SurfaceContext = "thread" | "files" | "ask" | "notice" | "page";

/**
 * A file's save state as a host reads it. Called, it answers at once and saves nothing: null when the save is done, else
 * the words for why not (unsaved, in conflict, still saving). `settle`, where the surface offers it, first saves what is
 * staged and waits for a save under way to land, never longer than `SETTLE_SAVES_MS`, then answers the same way.
 * `savedVersion`, where offered: while the file is in its saved state, the revision the last save made, or null when
 * the saved state names none (a save that did not say its id, or a file opened and not yet edited, whose
 * adapter starts it as saved). Undefined while the file is not saved (still saving, unsaved, in conflict) and while
 * no save state has been reported yet or it was reset (another file or revision shown, the edits dropped, an upload
 * that failed).
 */
export type DeliverableSaveCheck = (() => string | null) & {
  settle?: () => Promise<string | null>;
  savedVersion?: () => string | null | undefined;
};

/**
 * What waits to be sent on a file, for a host that asks before it is left (Notice Focus's Dismiss). `waiting`: whether
 * the tray holds anything, live (reactive where it is read), so the host never says otherwise than the tray. `settled`:
 * resolves true once nothing sent, edited or discarded here is still on its way, `waiting` then saying what came of it;
 * false when that takes longer than `SETTLE_SAVES_MS`. It never rejects.
 */
export interface DeliverablePending {
  waiting: () => boolean;
  settled: () => Promise<boolean>;
}

/** How Start thread goes: `withEdits: false` while a save is not done (`#22245` n3), so the held edits stay in the tray. */
export interface StartThreadOptions {
  withEdits?: boolean;
}

export interface DeliverableSurfaceProps {
  deliverable: DeliverableRecord;
  revision: DeliverableRevisionRecord | null;
  fileUrl: string;
  placement: DeliverablePlacement;
  onPlacementChange?: (placement: DeliverablePlacement) => void;
  theme: DeliverableTheme;
  /** Dim paper, when the host keeps it (per person); left out, the surface keeps it, off. */
  dimPaper?: boolean;
  onDimPaperChange?: (on: boolean) => void;
  readOnly?: boolean;
  /** Who is looking: whose drafts are theirs, whose edits moved the head. */
  me: Actor | null;
  notes: readonly DeliverableNoteRecord[];
  /** The head revision's number, for `Viewing rev 12, latest is 15`, "Keep rev 14" and Ask again. */
  latestSeq?: number;
  proposedCount?: number;
  pin?: DeliverablePinRecord | null;
  /** Where sent notes go: the deliverable's thread unless named. */
  thread?: ThreadId;
  /** Sends a hub command (`deliverable.*`); rejects with the hub's words. Without it, notes are read-only. */
  sendCommand?: (name: DeliverableCommandName, args: unknown) => Promise<unknown>;
  /**
   * Whose replies queue a reply written here waits in (`replyQueue.ts`): left out, this file's own. A picture whose
   * notes are a Markdown deliverable's (`noteSinkBridge` `deliverable`) names that deliverable, so a reply goes out
   * with its Send and is never left waiting on a picture no Send reaches.
   */
  replyKey?: string;
  /** Opens another deliverable (a working asset's parent, one of a Deliverable's working assets); left out, its page. */
  onOpenDeliverable?: (id: DeliverableId) => void;
  /** The other side of Compare. */
  compare?: { revision: DeliverableRevisionRecord; fileUrl: string } | null;
  /**
   * The file has something to compare (a proposal waits, or two revisions at least): Compare is offered in the bar,
   * the phone's More and the proposal's banner wherever the file is shown, not only once comparing.
   */
  canCompare?: boolean;
  /** Closes the surface: run once every close step (Office saves first, R-5) said go on. */
  onClose?: () => void;
  /**
   * Close leaves the file mounted as it is (an ask's pin, from Expanded back to its column): nothing closes, so no close
   * step runs, and its scroll, zoom and edits stay.
   */
  closeKeeps?: boolean;
  /**
   * Sends words to the file's thread, about the part picked: Ask again's line (a proposal's banner, Compare's decision).
   * Resolves when the thread took it. Without it, a send carries only what waits.
   */
  onSteer?: (text: string, selection: DeliverableSelector | null) => Promise<unknown> | void;
  /** Opens the file's thread: "Open thread" in the More menu (the foot draws no line of the thread's). */
  onOpenThread?: () => void;
  onReviewProposals?: () => void;
  /** The revision a proposal is superseded by (the person's own), when there is one: "Keep mine" sends `supersede`. */
  supersedeWith?: DeliverableRevisionId;
  /** A fresh address for the file in view when its own ran out (a stream ticket's life): media and PDFs ask once. */
  remintFileUrl?: () => Promise<string | null>;
  /** Download (More): the host's own, which never navigates the app away; else a link to `fileUrl`. */
  onDownload?: () => Promise<void> | void;
  /** The host's Download is reading the file over the line now. */
  downloading?: boolean;
  /** The hub's line count (`sync.ts` `link`). */
  line?: number;
  /**
   * Hands the host this surface's close steps (Office saves first, R-5) so a host closing or replacing the file from
   * outside (Escape, the lineage, another file) runs them first; resolves true to go on. Null once the surface is gone.
   */
  closeCheck?: (check: (() => Promise<boolean>) | null) => void;
  /**
   * Hands the host this file's save state, for a send of the host's own (Notice Focus's foot Start thread, Ask Focus's
   * answer). Called, it reads the state at once and saves nothing, so a host may read it at the press before awaiting
   * anything. Its `settle` saves what is staged first and waits a bounded while for a save under way to land, for a host
   * that would rather send the edits than leave them behind (an ask's answer). Null when clean, else the words for why
   * not (unsaved, in conflict, still saving). Null once the surface is gone.
   */
  saveCheck?: (check: DeliverableSaveCheck | null) => void;
  /** Hands the host what waits to be sent here, live (`DeliverablePending`). Null once the surface is gone. */
  pendingCheck?: (pending: DeliverablePending | null) => void;
  saveSink?: DeliverableSaveSink | null;
  /** The member's own display name: who a Word file's changes and comments made here are by. */
  memberName?: string | null;
  /** Asks before unsaved edits are dropped (a revision switch, Discard edits); the browser's confirm otherwise. */
  confirmDiscard?: ConfirmDiscard;
  /** Who wrote a note or reply, in words, for the Notes rail. */
  authorName?: (actor: Actor) => string;
  /** An adapter to use instead of the registry's choice. */
  adapter?: DeliverableAdapter;
  /** Notes open at first (default: open on a full page, closed elsewhere). */
  notesOpen?: boolean;
  /**
   * Files and references may go on the notes and replies written here: a deliverable the hub keeps (left out, any
   * `del_…`); never a file bridged to an ask's answer or a thread's draft (`noteSinkBridge.ts`).
   */
  attachmentsEnabled?: boolean;
  /** A note to open Notes at (`?note=`): picked, its place in view. */
  note?: string | null;

  // ------------------------------------------------------------------------- where it is shown (11, 2.2)
  context?: SurfaceContext;
  /** The bar's Close: "Close file" in Files. */
  closeLabel?: string;
  /** What `i-beside` puts it beside, when that is not its thread: "Show beside the list" in Files. */
  besideLabel?: string;
  /** Opened from an ask, the revision in view is the pinned one: the state word says Pinned. */
  pinned?: boolean;
  /** Opened from a notice, the revision in view is the delivered one: the state word says Delivered. */
  delivered?: boolean;
  /** The file belongs to no thread yet: the foot's send reads Start thread (Files, a notice). */
  standalone?: boolean;
  /**
   * Start thread about this file, with the words typed and the part picked. A host that makes the thread at once
   * resolves with it, and what waits is sent there; one that opens a new thread's composer to press Start in (as every
   * host does now) gives null or nothing, and nothing is sent from here.
   */
  onStartThread?: (text: string, about: DeliverableSelector | null, opts?: StartThreadOptions) => Promise<ThreadId | null> | void;
  /** Replaces the foot: an ask's one-line answer bar, a notice's two actions (11.4, 11.5). `false`: no foot at all, the tray neither. */
  foot?: JSX.Element;
  /**
   * Where the host keeps its own foot for the file in its column (a phone's Notice Focus, under the file): the tray's
   * one send is drawn there, beside the host's actions and in view at once, and not in the surface's own foot. Only
   * where the tray sends back (`sendsBack`); left out, the tray stays the surface's.
   */
  trayMount?: HTMLElement | null;
  /** A line over the file when there is something to say: an ask's or a notice's cue. */
  cue?: JSX.Element;
  /**
   * Where the file's signature stands (NI-W6): a DocuSign envelope's state pill (`DeliverableSignatureBadge`), drawn
   * in the bar right after `Rev N`. Left out for a file no envelope carries.
   */
  signature?: JSX.Element;
  /** More's ways out, each drawn only when given and not hidden by the context (5.6). */
  onOpenInFiles?: () => void;
  /**
   * Notice Focus with several files: Open in Files on this file's own More in the column too, as the notice's head names
   * no one file (`NoticeView`). Open thread stays the head's.
   */
  filesInBar?: boolean;
  onCopyPath?: () => void;
  onCopyLink?: () => void;
  /** Show in Finder / Explorer / Files (Files Wave 3b): a file on a machine that shows files, beside Download. */
  onReveal?: () => void;
  /** Its words, by the machine's system ("Show in Finder"). */
  revealLabel?: string;
  /** Open in default app (Wave N4): a file on this computer in the desktop app; in More right after Show in…. */
  onOpenDefault?: () => void;
  /**
   * What the bar's drag handle drags out into Finder, Mail or the desktop (the desktop app, a mouse): the file where it
   * is on this computer, else staged from the hub first. None: no handle.
   */
  dragOut?: DragOut | null;
  /** The revisions for the bar's `Rev N` switcher (Version history), newest first; choosing one shows it (`?rev=`). */
  revisions?: readonly DeliverableRevisionRecord[];
  /** `latest`: the head was chosen (Back to latest, or its own row): the host shows the file as it is, no `?rev=`. */
  onPickRevision?: (revision: DeliverableRevisionRecord, opts?: { latest?: boolean }) => void;
  /** `i-beside` (Show beside the thread, or `besideLabel`) is offered only where the host has room for it. */
  canShowBeside?: boolean;
  /** Toasts what a send or a decision did ("Rev 13 accepted", "Sent to Q4 board pack"). */
  onSaid?: (words: string) => void;

  // ------------------------------------------------------------------------- the Views seam (S4)
  /** Whether the file is pinned to the sidebar, as a View: More offers Pin to sidebar or Unpin from sidebar. */
  sidebarPin?: { pinned: boolean; disabled?: boolean } | null;
  /** The files this one stands among (a thread's, an ask's, a folder's, a gallery's), and the way to the one before or after it. */
  siblings?: FileSiblings | null;
  /**
   * Expanded only (`expandedFocus.ts`; never a phone, the Side Panel or a pinned View): the app's sidebar, held folded
   * for focus while the file is Expanded, and its one-press toggle at the bar's start (as Cmd/Ctrl+\ and the edge strip).
   */
  appSidebar?: { open: boolean; onToggle: () => void } | null;
  onToggleSidebarPin?: (pinned: boolean) => void;
  /** Restore an archived file; left out, `deliverable.archive { archived: false }` through `sendCommand`. */
  onRestore?: () => void;
  /** Unpin an archived file from the sidebar. */
  onUnpinSidebar?: () => void;
  /** A pinned Deliverable opened from the sidebar: its pin's own actions in More (Rename, Move to…), after Unpin. */
  sidebarActions?: ReadonlyArray<{ value: string; label: string }> | null;
  onSidebarAction?: (value: string) => void;

  // ------------------------------------------------------------------------- returning edits (`#19158` 2)
  /** The member's committed edits the file's thread has not been sent yet: they go with the foot's one send. */
  edits?: UnreturnedEditsSummary | null;
  /** The edits up to this revision went to a thread, or were dismissed: the host stops offering them. */
  onEditsReturned?: (revision: DeliverableRevisionId, seq?: number) => void;
  /** More's "Upload revised file": the file chosen is committed as the member's next revision (held for the send). */
  onUploadRevision?: (file: File, onProgress?: (done: number) => void) => Promise<void>;

  // ------------------------------------------------------------------------- a cloud provider's document (DL-4)
  /** The provider's product beside the name (`Google Docs`) in the bar; a card says it in its own head instead. */
  providerBadge?: string | null;
  /** Draws the provider's row in the tool row (Synced copy or Live view, Pull latest, Open in Google): called once. */
  providerBar?: () => JSX.Element;
}

/** Whether the person points with a finger (the Notes hint says Tap then). */
const coarsePointer = () => typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;

/** The playhead's moment (a time anchor with no span): the one anchor that outlives a note added on it. */
export function isMoment(sel: DeliverableSelector | null | undefined): boolean {
  return sel?.kind === "time" && (sel.end_us === undefined || sel.end_us === sel.start_us);
}

/**
 * How long the one send waits for a save under way (Saving, Unsaved) to land before it sends what is committed; and
 * the most a host's `settle` waits for the save, whatever it waits on.
 */
export const SETTLE_SAVES_MS = 8_000;

/** What a bounded wait says when its time ran out first. */
const LATE = Symbol("late");

/**
 * How long a yes to the close steps (`closeApproved`) stands for the move it was asked for: that move runs at once, or
 * within a step through the history; a yes never keeps unsaved edits from being asked about later.
 */
const CLOSE_APPROVED_MS = 2_000;

/** Why "Send updates to thread" stops when a save would not land and the file said nothing of its own. */
const UNSAVED_WORDS: Readonly<Record<"saving" | "unsaved" | "conflict", string>> = {
  get saving() { return t("deliverables.send.saving"); },
  get unsaved() { return t("deliverables.send.unsaved"); },
  get conflict() { return t("deliverables.send.conflict"); },
};

/** What "Upload revised file" offers to pick: the deliverable's own extension and type. */
export function uploadAccept(d: Pick<DeliverableRecord, "name" | "media_type"> & { source?: DeliverableRecord["source"] }): string {
  const ext = deliverableExt(d);
  // A file picker reads a file's last ending alone.
  const ends = ext === "tar.gz" ? ".tar.gz,.tgz,.gz" : ext ? `.${ext}` : "";
  return [ends, d.media_type.split(";")[0]!.trim()].filter(Boolean).join(",");
}

/** An extension as `resolveDeliverableAdapter` takes one on its own (`.xlsx`); "" stays "". */
const dotExt = (ext: string) => (ext ? `.${ext}` : "");

/** `Omit` over each member of a union. */
type DistributiveOmit<T, K extends PropertyKey> = T extends unknown ? Omit<T, K> : never;

const run = async <A,>(plan: CommandPlan<A>, send: DeliverableSurfaceProps["sendCommand"]) => {
  if (!plan.ok) throw new Error(plan.error);
  if (!send) throw new Error(t("deliverables.note.readOnly"));
  return send(plan.command as DeliverableCommandName, plan.args);
};

/** A revision's row in words (5.4), the switcher row's label: "Proposed rev 13", "Rev 12, latest", "Rev 11, gave way to rev 14". */
export function revisionRowWords(r: DeliverableRevisionRecord, head?: string, revisions: readonly DeliverableRevisionRecord[] = []): string {
  if (r.state === "proposed") return t("deliverables.rev.proposed", { n: String(r.seq) });
  if (r.id === head) return t("deliverables.rev.latest", { n: String(r.seq) });
  if (r.state === "rejected") return t("deliverables.rev.rejected", { n: String(r.seq) });
  if (r.state === "superseded") {
    const by = r.superseded_by ? revisions.find((x) => x.id === r.superseded_by) : undefined;
    return by ? t("deliverables.rev.gaveWayTo", { n: String(r.seq), by: String(by.seq) }) : t("deliverables.rev.gaveWay", { n: String(r.seq) });
  }
  return t("deliverables.rev.is", { n: String(r.seq) });
}

/** A deliverable the hub keeps, by its id (a file that is none is `file:`, `att:`, `local:` or `page:`). */
const HUB_DELIVERABLE = /^del_[0-9A-HJKMNP-TV-Z]{26}$/;

/** The places a file is carried between as one move (`shell/morph.ts`): a phone's Full screen slides, a card is no place. */
const carried = (p: DeliverablePlacement): p is FilePlace => p === "panel" || p === "fullpage" || p === "compare";

export function DeliverableSurface(props: DeliverableSurfaceProps) {
  const [selection, setSelection] = createSignal<DeliverableSelector | null>(null, { ownedWrite: true });
  const [selectedNote, setSelectedNote] = createSignal<string | null>(untrack(() => props.note ?? null), { ownedWrite: true });
  const [save, setSave] = createSignal<{ state: SaveState; detail?: SaveStateDetail } | null>(null, { ownedWrite: true });
  const [notesOpen, setNotesOpen] = createSignal(untrack(() => props.notesOpen ?? (!!props.note || props.placement === "fullpage")), { ownedWrite: true });
  /**
   * Notes opened by Expanded's own default (no host said, no note asked for): a rail beside the file, never a sheet. Under
   * `NOTES_RAIL_MIN` of surface (a tablet's Notice Focus or ask pin Expanded) it would cover the file's foot (a long
   * text's Load more and Download), and under `NOTES_EMPTY_RAIL_MIN` an empty rail would take the file's room for
   * nothing (`defaultNotesOpen`): every measure decides again, until the member opens or closes Notes themselves (R1-M2).
   */
  let notesByDefault = untrack(() => props.notesOpen === undefined && !props.note && props.placement === "fullpage");
  /** The surface's last measured width (0 before the first measure). */
  let surfaceW = 0;
  let surfaceH = 0;
  /** Whether Notes was opened or closed by hand on this mount: no default moves it from then on. */
  let notesTouched = false;
  /** Notes opened or closed by the member's own hand: from then on the surface's width never moves it. */
  const setNotesBy = (on: boolean) => {
    notesByDefault = false;
    notesTouched = true;
    setNotesOpen(on);
  };
  // The playhead's anchor is made only while Notes annotates: Notes closing by any way (the member's hand, or Expanded's
  // own default folding it away at a narrow width) lets it go, so no dot speaks for a place nobody picked. A place picked
  // by hand (a cell, words, a box) stays.
  createEffect(
    notesOpen,
    (open) => {
      if (!open && untrack(selection)?.kind === "time") setSelection(null);
    },
    { defer: true },
  );
  /** Notes is open beside the file: the canvas annotates (`notesOpen` to the adapter). Never in a card or Compare. */
  // Armed only where Notes is drawn and a note can be written: a read-only surface never takes a pin with no rail.
  const annotating = () => notesShown() && notesCanWrite();
  /** A place is picked while Notes is closed: the Notes toggle shows a dot. */
  const anchoredAway = () => !!selection() && selection()!.kind !== "whole" && !notesOpen() && notesCanWrite() && props.placement !== "inline";
  /**
   * A note action taken in Notes (add, edit, discard, resolve or reopen, reply) is the member's own hand too. Sending
   * is not: the tray and Compare's Ask again send from outside Notes, and never pin it (R2-P2-1).
   */
  const byHand = () => void ((notesByDefault = false), (notesTouched = true));
  const [filter, setFilter] = createSignal<NotesFilter>("open", { ownedWrite: true });
  const [ownDim, setOwnDim] = createSignal(false, { ownedWrite: true });
  /** Drafts discarded here: `note_discard` deletes them, so they never come back. */
  const [gone, setGone] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  /** Drafts sent here: hidden only until a read shows them sent (`#10801` P1-5). */
  const [sent, setSent] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  /**
   * Note changes drawn at once, ahead of the hub (Wave E2, `notesModel.ts::NoteOp`): a draft added, edited, sent; a note
   * resolved or reopened; replies sent. Each is taken back if the hub refuses it, and drawn until a read shows it.
   */
  const [ops, setOps] = createSignal<readonly NoteOp[]>([], { ownedWrite: true });
  // What was last written, read back at once (a signal read right after its write may still give the one before).
  let opsNow: readonly NoteOp[] = [];
  const putOps = (next: readonly NoteOp[]) => {
    opsNow = next;
    setOps(() => next);
  };
  let opKeys = 0;
  /** Draws a change now; a patch takes the same fields off the earlier ones on its note (the newest press wins). */
  const drawOp = (op: DistributiveOmit<NoteOp, "key">): number => {
    const key = ++opKeys;
    const base = op.kind === "patch" ? supersedeNoteOps(opsNow, op.note, op.fields) : opsNow;
    putOps([...base, { ...op, key } as NoteOp]);
    return key;
  };
  /** The hub refused it: drawn no more. */
  const dropOp = (key: number) => putOps(opsNow.filter((o) => o.key !== key));
  /** The hub took it: drawn until a read shows it. */
  const settleOp = (key: number, at = Date.now()) => putOps(opsNow.map((o) => (o.key === key ? { ...o, settled: at } : o)));
  // A change the hub took goes once a read shows it; one no read comes to show, `NOTE_OPS_KEEP_MS` after (a wake then).
  const [opClock, setOpClock] = createSignal(0, { ownedWrite: true });
  let opTimer: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    () => [props.notes, ops(), opClock()] as const,
    ([notes]) => {
      const now = Date.now();
      // What was last written, not the signal's value: a change drawn since (synchronously, before this ran) is kept.
      const list = opsNow;
      const left = list.length ? pendingNoteOps(notes, list, now) : list;
      if (left.length !== list.length) putOps(left);
      clearTimeout(opTimer);
      const due = left.reduce((m, o) => (o.settled === undefined ? m : Math.min(m, o.settled + NOTE_OPS_KEEP_MS)), Infinity);
      if (Number.isFinite(due)) opTimer = setTimeout(() => setOpClock((n) => n + 1), Math.max(0, due - now) + 5);
    },
  );
  onCleanup(() => clearTimeout(opTimer));
  /**
   * Drafts added here, by their `opt:dnt:` id: their own id once the hub took them, null if it refused (the draft is
   * gone, and said so), or a rejection in plain words (`noteUnnamed()`) if it took one but named none.
   */
  const adding = new Map<string, Promise<string | null>>();
  /** Drafts added here, `opt:dnt:` id to the hub's own. */
  const named = new Map<string, string>();
  const [renamed, setRenamed] = createSignal<ReadonlyMap<string, string>>(new Map(), { ownedWrite: true });
  /**
   * A note's id as the hub knows it: a draft added here waits for its name (null: it was refused). Never an `opt:dnt:`
   * id: a draft the hub took unnamed, or one this surface never added, rejects instead of reaching the hub by it.
   */
  const landedId = (id: string): Promise<string | null> => {
    const real = named.get(id);
    if (real) return Promise.resolve(real);
    if (!isOptimisticNote(id)) return Promise.resolve(id);
    return adding.get(id) ?? Promise.reject(new Error(noteUnnamed()));
  };
  /** Edits and discards on their way: Send waits for them, so the batch carries the newest words and no discarded draft. */
  const writing = new Set<Promise<unknown>>();
  const writingNow = <T,>(p: Promise<T>): Promise<T> => {
    writing.add(p);
    const done = () => void writing.delete(p);
    p.then(done, done);
    return p;
  };
  /**
   * Each draft's newest edit, by its id: whether it is still on its way, and whether the hub took it. A Send pressed
   * meanwhile leaves out a draft whose edit was refused: its old words never go in place of the ones just written.
   */
  const rewrites = new Map<string, { going: boolean; saved: Promise<boolean> }>();
  const rewriting = () => [...rewrites].filter(([, e]) => e.going).map(([id]) => id);
  /** A draft whose edit was refused under a Send still on its way: in Ready to send again, so its edit can open on it. */
  const unsend = (id: string) => {
    const note = named.get(id) ?? id;
    putOps(opsNow.filter((o) => !(o.kind === "patch" && o.settled === undefined && o.note === note && o.fields.batch_state === "sent")));
  };
  /** Replies on their way in a batch (note to the words sent): Waiting to send no longer lists them. */
  const [replying, setReplying] = createSignal<ReadonlyMap<string, string>>(new Map(), { ownedWrite: true });
  /** Replies the member wrote that wait for Send (8.3): kept per deliverable (`replyQueue.ts`), so a move keeps them. */
  const replyKey = () => props.replyKey ?? props.deliverable.id;
  /** A picture whose replies wait with the Markdown deliverable it is in: its tray only shows them, the deliverable sends. */
  const delegatedReplies = () => replyKey() !== props.deliverable.id;
  /** Which of them were spoken: sent with `voice`, marked Dictated while they wait. */
  const spoken = () => spokenReplies(replyKey());
  /** What they carry besides their words (files, references). */
  const replyAttached = () => queuedAttached(replyKey());
  const [outline, setOutline] = createSignal<readonly OutlineItem[]>([], { ownedWrite: true });
  const [compareShow, setCompareShow] = createSignal<"before" | "after">("after", { ownedWrite: true });
  /** The layout picked for two pictures in Compare; null until one is: the slider where one side shows at a time. */
  const [layoutPicked, setLayoutPicked] = createSignal<CompareLayout | null>(null, { ownedWrite: true });
  const [step, setStep] = createSignal(0, { ownedWrite: true });
  const [detent, setDetent] = createSignal<"half" | "full">("half", { ownedWrite: true });
  const [deciding, setDeciding] = createSignal(false, { ownedWrite: true });
  const [askedAgain, setAskedAgain] = createSignal(false, { ownedWrite: true });
  /** The hub's (or the frame's) refusal of the last action, in its words (`#10613` P2-4). */
  const [refusal, setRefusal] = createSignal<string | null>(null, { ownedWrite: true });
  const [centerEl, setCenterEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const [bottomEl, setBottomEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  /** A phone's bar's own place for a file's Undo and Redo (`host.navMount`). */
  const [navEl, setNavEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  /** A phone's top and bottom bars' own places for an adapter's Find (`host.findBarMount`, `host.findFootMount`). */
  const [findBarEl, setFindBarEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const [findFootEl, setFindFootEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const [finding, setFinding] = createSignal(false, { ownedWrite: true });
  /** The adapter's own Find (an Office editor's bar), when it registered one: Find in file opens it in place of the field. */
  const [adapterFind, setAdapterFind] = createSignal<DeliverableFindHandler | null>(null, { ownedWrite: true });
  const [query, setQuery] = createSignal("", { ownedWrite: true });
  const [found, setFound] = createSignal({ at: 0, total: 0 }, { ownedWrite: true });
  /** The surface's own width is under 880px. */
  const [underBar, setNarrow] = createSignal(false, { ownedWrite: true });
  const [toolRowEl, setToolRowEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  /** The surface's measured width, and the height its shape is judged by (`shapeHeight`). */
  const [surfaceWidth, setSurfaceWidth] = createSignal(0, { ownedWrite: true });
  const [surfaceHeight, setSurfaceHeight] = createSignal(0, { ownedWrite: true });
  /** A phone on its side, a low split (`isShortWide`): one bar holds a phone's tools and any Find. A card is never one. */
  const shortWide = createMemo(() => props.placement !== "inline" && isShortWide(surfaceWidth(), surfaceHeight()));
  /** This surface's own name for its Find matches, so two surfaces never clear each other's. */
  const findKey = `dlv-${Math.random().toString(36).slice(2, 10)}`;
  const [sectionEl, setSectionEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  let mainCanvasEl: HTMLDivElement | undefined;
  let findInput: HTMLInputElement | undefined;

  const chrome = createMemo(() => barModel(props.placement, shortWide()));
  /**
   * Under 880px of surface the tools, Find and Compare's stepper take the row under the bar (5.5); never on a phone on
   * its side, whose tools stand in the bar at any width and scroll there.
   */
  const narrow = () => underBar() && !(props.placement === "mobile" && shortWide());
  const context = () => props.context ?? "thread";
  /**
   * Over the page, the second row's foot in the window, on the page's root (`--u-dlv-tools-foot`): a toast that stays
   * stands under it, never on its tools (unified.css). Taken off with the row, and as the surface goes.
   */
  createEffect(
    () => (props.placement === "fullpage" || props.placement === "compare" ? { row: toolRowEl(), on: sectionEl() } : null),
    (at) => {
      if (!at?.row || typeof ResizeObserver === "undefined") return;
      const { row, on } = at;
      const root = document.documentElement;
      let mine = "";
      const say = () => {
        // Where it is laid out, not where a move under way draws it.
        let foot = row.offsetHeight;
        if (foot > 0) for (let e: HTMLElement | null = row; e; e = e.offsetParent as HTMLElement | null) foot += e.offsetTop;
        const next = foot > 0 ? `${Math.ceil(foot)}px` : "";
        if (next === mine) return;
        if (next) root.style.setProperty("--u-dlv-tools-foot", next);
        else if (root.style.getPropertyValue("--u-dlv-tools-foot") === mine) root.style.removeProperty("--u-dlv-tools-foot");
        mine = next;
      };
      const ro = new ResizeObserver(say);
      ro.observe(row);
      if (on) ro.observe(on);
      return () => {
        ro.disconnect();
        if (mine && root.style.getPropertyValue("--u-dlv-tools-foot") === mine) root.style.removeProperty("--u-dlv-tools-foot");
      };
    },
  );
  /** What "Send updates to thread" saves first (`#19158` P1-1): each adapter's own flush of what it staged. */
  const flushers = new Set<() => Promise<string | null>>();
  /** Steps the surface runs before it closes (Office saves first, R-5). */
  const guards = new Set<() => Promise<boolean>>();
  /** What adapters borrow; read through getters, so a sink or confirm the host supplies later still arrives (`#10801` minor 9). */
  const host = {
    toolsMount: (inBar?: boolean) => toolsMount(inBar),
    keptFirst: () => props.placement === "mobile",
    navMount: () => (props.placement === "mobile" ? navEl() : null),
    toolsInRow: () => chrome().center !== "bottom" && narrow(),
    downloadInBar: () => downloadInBar(),
    get saveSink() {
      return ownSink();
    },
    memberName: () => props.memberName ?? null,
    get confirmDiscard() {
      return props.confirmDiscard;
    },
    guardClose: (stepFn: () => Promise<boolean>) => {
      guards.add(stepFn);
      return () => void guards.delete(stepFn);
    },
    flushEdits: (step: () => Promise<string | null>) => {
      flushers.add(step);
      return () => void flushers.delete(step);
    },
    remintFileUrl: () => (props.remintFileUrl ? props.remintFileUrl() : Promise.resolve(null)),
    line: () => props.line ?? 0,
    downloading: () => !!props.downloading,
    /** Only where the surface offers Download itself (More's Download): an adapter's Download full file is the same one. */
    get download() {
      return offersDownload() ? downloadFile : undefined;
    },
    offersUpload: () => offersUpload(),
    findBarMount: () => (phoneFind() || barFind() ? findBarEl() : null),
    findFootMount: () => (phoneFind() ? findFootEl() : null),
    registerFind: (handler: DeliverableFindHandler) => {
      // The surface's field open already (Find pressed while the file was still opening): it gives way, never two bars.
      if (untrack(finding)) closeFind();
      setAdapterFind(() => handler);
      return () => setAdapterFind((cur) => (cur === handler ? null : cur));
    },
    get imageNotes() {
      return imageNotes();
    },
    /** The bar's Expand, for a click on a picture's canvas: only where the bar offers Expand (the panel). */
    get expand() {
      return chrome().right.includes("expand") && !!props.onPlacementChange ? () => void movePlacement("fullpage") : undefined;
    },
  };
  /** A phone held upright: an adapter's Find takes the top bar (and its Replace the bottom one), as a phone's Docs does. */
  const phoneFind = () => props.placement === "mobile" && surfaceWidth() > 0 && surfaceWidth() <= PHONE_FIND_MAX;
  /**
   * A short, wide surface: any Find, an adapter's or the surface's own, takes the bar whole, its Replace in it, so it
   * never lies over the file nor takes a row from it. Compare keeps its own (its bar has the room, or its row).
   */
  const barFind = () => shortWide() && props.placement !== "compare";
  /** Closes once every close step said go on: unsaved Office edits are saved first (R-5). */
  const requestClose = async () => {
    if (!props.closeKeeps && !(await closeSteps())) return;
    props.onClose?.();
  };
  /**
   * A yes to the close steps over unsaved edits, for the move it was asked for: that move (Close's Back, Start thread's
   * new draft, Files' next file) then asks the route's leave guard (`beforeLeave`), which runs these steps again and
   * would ask a second time. Let go once new unsaved edits arrive, the surface goes, or `CLOSE_APPROVED_MS` passed.
   */
  let closeApproved = false;
  let approvedTimer: ReturnType<typeof setTimeout> | undefined;
  const forgetApproval = () => {
    closeApproved = false;
    clearTimeout(approvedTimer);
  };
  // Asked again while they run (Escape's save question up as the browser's Back is pressed): the one answer, for both.
  const closeSteps = oneAtATime(async (): Promise<boolean> => {
    if (closeApproved) return true;
    const dirty = guards.size > 0 && unsavedNow() !== null;
    const ok = await runCloseGuards(guards);
    if (ok && dirty) {
      closeApproved = true;
      clearTimeout(approvedTimer);
      approvedTimer = setTimeout(forgetApproval, CLOSE_APPROVED_MS);
    }
    return ok;
  });
  props.closeCheck?.(closeSteps);
  onCleanup(() => {
    forgetApproval();
    props.closeCheck?.(null);
  });
  /** The file before or after this one, once this one's own close steps are done (its edits saved); none where it stays mounted. */
  const stepFile = async (dir: StepDir, by: StepBy) => {
    const among = props.siblings;
    if (!among?.keeps && !(await closeSteps())) return;
    props.siblings?.onStep(dir, by);
  };
  /** `×` and the steps at the bar's start: never folded into More, at any width. */
  const steps = () => (chrome().left.includes("steps") && stepsDrawn(props.siblings) ? props.siblings : null);
  // Reached by a step: the focus is put in its bar, once that is measured.
  createEffect(
    () => ({ bar: sectionEl(), ready: !!props.siblings && surfaceWidth() > 0 }),
    ({ bar, ready }) => {
      const step = ready ? untrack(() => props.siblings?.heldStep?.(true)) : null;
      if (step) focusStep(bar, step, untrack(() => props.siblings));
    },
  );
  // Over what it was opened from, the arrows step too; beside it they are the screen's.
  useStepKeys(sectionEl, () => (props.placement === "panel" || props.placement === "inline" ? null : props.siblings), (dir, by) => void stepFile(dir, by));
  /**
   * A placement that unmounts the file here runs the same steps first (`#13256` P2-7): never Expand and back, nor
   * Expanded and Compare turned into each other, which keep the same mount (`placementCloses`).
   */
  const movePlacement = async (p: DeliverablePlacement) => {
    if (p === props.placement) return;
    if (placementCloses(props.placement, p) && !(await closeSteps())) return;
    const from = props.placement;
    const go = () => props.onPlacementChange?.(p);
    // Between the Side Panel, Expanded and Compare the file is carried there (`shell/morph.ts`); a phone's slides.
    if (carried(from) && carried(p)) morph(from, p, go, sectionEl());
    else go();
  };
  /**
   * Where the adapter's tools go: the center slot, the tool row under 880px of surface, or a phone's bottom bar. A tool
   * the file keeps in the bar (`inBar`: ChromeTools' `kept`, a PDF's Edit) stays in the center slot under 880px too: a
   * row is never drawn for one icon, and a tool pressed in the bar is still there to be pressed again.
   */
  const toolsMount = (inBar = false) => (chrome().center === "bottom" ? bottomEl() : narrow() && !inBar ? toolRowEl() : centerEl());
  /**
   * A coarse pointer: Notes' default (`defaultNotesOpen`) reads it with the surface's own width. Made before the width
   * is first measured (`sized`, run as the surface is placed), which reads it.
   */
  const [coarse, setCoarse] = createSignal(typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches, { ownedWrite: true });
  if (typeof matchMedia === "function") {
    const mq = matchMedia("(pointer: coarse)");
    const on = () => setCoarse(mq.matches);
    mq.addEventListener?.("change", on);
    onCleanup(() => mq.removeEventListener?.("change", on));
  }
  // The surface's own width decides (2.4), never the window's.
  if (typeof ResizeObserver !== "undefined") {
    /** The surface's content width now decides its row, its sheet and Notes' default. */
    const sized = (w: number, h: number) => {
      if (!(w > 0)) return;
      setNarrow(w < TOOLS_IN_BAR_MIN);
      surfaceH = shapeHeight({ width: surfaceW, height: surfaceH }, { width: w, height: h }, document.documentElement.hasAttribute("data-u-kb"));
      surfaceW = w;
      setSurfaceWidth(w);
      setSurfaceHeight(surfaceH);
      // A rail has no height of the sheet's: made a sheet again (a tablet turned upright), Notes rises at half.
      if (w >= NOTES_RAIL_MIN) setDetent("half");
      // A surface that offers no Notes (read only, none kept) never opens it by default.
      if (notesByDefault && !untrack(() => props.note) && untrack(offersNotes)) setNotesOpen(defaultNotesOpen(w, untrack(listedOpenNotes), untrack(coarse)));
    };
    /** The surface measured now, before a paint: an observer's word comes a frame later. */
    const measure = (el: HTMLElement) => {
      const cs = getComputedStyle(el);
      const pad = (...sides: string[]) => sides.reduce((n, v) => n + (parseFloat(v) || 0), 0);
      sized(el.clientWidth - pad(cs.paddingLeft, cs.paddingRight), el.clientHeight - pad(cs.paddingTop, cs.paddingBottom));
    };
    const ro = new ResizeObserver((entries) => sized(entries[0]?.contentRect.width ?? 0, entries[0]?.contentRect.height ?? 0));
    // Expanded in place (the same mount): Notes by Expanded's own default, as a file mounted there has it, and put away
    // again back in the panel. Never where the host says, for a note asked for, or once moved by hand.
    createEffect(
      () => props.placement,
      (now, was) => {
        if (was === undefined || now === was || untrack(() => props.notesOpen !== undefined || !!props.note)) return;
        if (now === "fullpage" && was === "panel" && !notesTouched) {
          notesByDefault = true;
          const el = untrack(sectionEl);
          if (el?.isConnected) measure(el);
        } else if (now === "panel" && notesByDefault) {
          notesByDefault = false;
          setNotesOpen(false);
        }
      },
    );
    createEffect(
      () => sectionEl(),
      (el) => {
        ro.disconnect();
        if (!el) return;
        // Measured once as it is placed, before its first paint: the observer's first word comes a frame later, and a
        // file read by then (a CSV beside the thread) was drawn with its tools in the bar, then pushed down by the
        // tool row under 880px, so a press aimed at one row landed on the row above.
        if (el.isConnected) measure(el);
        ro.observe(el);
      },
    );
    onCleanup(() => ro.disconnect());
  }
  const dim = () => props.dimPaper ?? ownDim();
  const setDim = (on: boolean) => (props.onDimPaperChange ? props.onDimPaperChange(on) : setOwnDim(on));
  /** The revisions saves on this mount made (`noteOwnSave`, below): read by `readOnly` and the mount. */
  const [ownSaves, setOwnSaves] = createSignal<readonly OwnSave[]>([], { ownedWrite: true });
  /**
   * Edits wait on this mount. A memo, never `save()` read in `readOnly` itself: an adapter says its word again each time
   * its `readOnly` is worked out, and the word sets `save` anew, so an older revision in view would go round for ever.
   */
  const editsWait = createMemo(() => isDirty(save()?.state ?? "saved"));
  /**
   * Whether the person may edit here. The one exception to an older revision in view being read only: the head moved by
   * this mount's own save (named by its id, or while that save is still landing), which the hub's read brings a beat
   * before the revision record catches up. Without it the editor would turn read only and back on every auto-save (its
   * menus and tools torn down and drawn again under the person's hands).
   *
   * Nor while edits wait on this mount: someone else's revision moves the head at once and is read a beat later, and an
   * editor turned read only between the two drops what is typed. The edits were made on the head of their time, so the
   * next save says the conflict (`expect_head`), never the keyboard.
   */
  const readOnly = () => {
    if (!effectiveReadOnly(!!props.readOnly, props.revision, props.deliverable)) return false;
    const r = props.revision;
    if (props.readOnly || props.deliverable.archived || !r || r.state !== "committed") return true;
    const head = props.deliverable.head_revision;
    if (head === undefined || head === r.id) return true;
    if (editsWait()) return false;
    return !ownSaves().some((o) => o.version === head);
  };
  const saveState = () => save()?.state ?? initialSaveState(readOnly(), props.revision);
  const adapter = createMemo(() => props.adapter ?? resolveDeliverableAdapter(props.deliverable.media_type, dotExt(deliverableExt(props.deliverable))));
  /** An Office file's own kind (`document`, `spreadsheet`, `presentation`) by its name or type; null for any other. */
  const officeKind = createMemo(() => officeKindOf(props.deliverable.media_type, deliverableExt(props.deliverable)));
  /**
   * A card's crop cut at its foot fades over its last line, so words never end cut through a line (inlineClip.ts). Only
   * while something runs on below, and never on a picture, a player or a frame: an audio or video card's own marks at
   * its foot stay whole (`#22912` P2-1).
   */
  const [canvasEl, setCanvasEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const [cutAtFoot, setCutAtFoot] = createSignal(false, { ownedWrite: true });
  createEffect(
    () => (props.placement === "inline" && fadesWhenCut(adapter().kind) ? canvasEl() : null),
    (el) => {
      setCutAtFoot(false);
      return el ? watchCut(el, setCutAtFoot) : undefined;
    },
  );
  const canFind = createMemo(() => {
    const a = adapter();
    try {
      return a.capabilities(props.deliverable.media_type, deliverableExt(props.deliverable)).search || ["code", "markdown", "diff", "data", "office"].includes(a.kind);
    } catch {
      return false;
    }
  });

  /**
   * Find in file as an icon of the bar's own: for a file that is words to read (a document, Markdown, code, a diff, a
   * page). A kind that keeps a find in its own tool row (a PDF's pages, a sheet's cells, a table's filter) shows no
   * second one beside it; every kind that can be searched still has Find in file in More and under Cmd/Ctrl+F.
   */
  const findInBar = createMemo(() => {
    if (!canFind()) return false;
    const kind = adapter().kind;
    if (kind === "office") return officeKind() === "document";
    return kind === "markdown" || kind === "code" || kind === "diff" || kind === "html";
  });

  /** The name as the bar draws it: its stem, which gives way, and its extension, which never does. */
  const title = createMemo(() => nameParts(props.deliverable.name));

  // The read as it is, or with every change still drawn ahead of the hub over it (a draft drawn as sent is no draft, so
  // `sent` never hides it).
  const live = createMemo(() => (ops().length ? liveNotes(applyNoteOps(props.notes, ops()), gone(), sent()) : liveNotes(props.notes, gone(), sent())));
  /**
   * The replies this surface counts, lists and sends. A picture's shared queue (`replyKey`) also holds the replies on the
   * Markdown deliverable's own notes and its other pictures': only those on this picture's notes are its own here. One
   * on a note that is gone is never counted: it has no card to remove it from, and the hub refuses a batch that names it.
   */
  const replies = createMemo<QueuedReplies>(() => {
    const q = queuedReplies(replyKey());
    const going = replying();
    let all = q;
    if (going.size) {
      const left = new Map(q);
      // One written again since it went is the member's new words: it waits again.
      for (const [note, body] of going) if (left.get(note) === body) left.delete(note);
      all = left;
    }
    if (all.size === 0) return all;
    const here = new Set(live().map((n) => n.id));
    // Not named by the hub yet is not gone: its add may still be on its way from a surface closed since.
    const unnamed = (id: string) => !delegatedReplies() && isOptimisticNote(id) && !gone().has(id);
    return new Map([...all].filter(([id]) => here.has(id) || unnamed(id)));
  });
  const parts = createMemo(() => partitionNotes(live(), props.me));
  /** The notes the Notes toggle counts: the open ones and the member's drafts. */
  const notesCount = () => parts().open.length + parts().drafts.length;
  /** Whether Notes would list anything on its default Open filter (the toggle's own count): resolved notes and others' drafts aside. */
  const listedOpenNotes = () => notesCount() > 0;
  // Notes the rail would list, arriving after the first measure (an upright tablet's rail), open Expanded's own default.
  // Only ever opens: the last note resolved or gone, by the member or anyone else, never folds the rail away mid-read.
  createEffect(
    listedOpenNotes,
    (has) => {
      if (has && notesByDefault && surfaceW > 0 && !untrack(() => props.note) && untrack(offersNotes)) setNotesOpen(defaultNotesOpen(surfaceW, true, untrack(coarse)));
    },
    { defer: true },
  );
  const numbers = createMemo(() => markerNumbers(parts()));
  /** The rail's card labels: a place's number, lettered where several notes share it (`1a`, `1b`; #36396 m11). */
  const labels = createMemo(() => cardLabels(parts(), numbers()));
  const shown = createMemo(() => visibleNotes(parts(), filter()));
  /** What adapters are handed: the shown notes with the rail's numbers, never renumbered (`#10613` P1-2, P2-1). */
  const surfaceNotes = createMemo(() => withNumbers(shown(), numbers()));

  /**
   * The revisions saves on this mount made (each by its id once the save's answer came back, by its bytes' sha256 while
   * it is still landing): when the hub's next read opens one of them, the mount takes it in place (`adoptOwn`), never
   * mounted again, so focus, caret, scroll, mode and undo stay. Cleared on every remount. (The signal is `ownSaves`,
   * declared before `readOnly`, which reads it.)
   */
  const noteOwnSave = (version: string | null | undefined, sha256: string | null | undefined) => {
    if (!version && !sha256) return;
    const prev = untrack(ownSaves);
    const at = sha256 ? prev.findIndex((o) => !o.version && o.sha256 === sha256) : -1;
    const entry: OwnSave = { version: version ?? null, sha256: sha256 ?? null };
    const next = at >= 0 ? prev.map((o, i) => (i === at ? entry : o)) : [...prev, entry];
    // A few at most: one save in flight at a time, and the hub reads the newest within a beat.
    setOwnSaves(next.slice(-8));
  };
  /**
   * The sink the adapters save through: the host's, each save's revision noted as this mount's own the moment the hub
   * has committed it (`onCommitted`, before the host reads the head it moved), and again once it resolves.
   */
  const ownSink = createMemo((): DeliverableSaveSink | null => {
    const sink = props.saveSink;
    if (!sink) return null;
    return {
      async save(bytes, info) {
        const out = await sink.save(bytes, {
          ...info,
          onCommitted: (saved) => {
            noteOwnSave(saved.version, saved.sha256);
            info.onCommitted?.(saved);
          },
        });
        noteOwnSave(out.version, out.sha256);
        return out;
      },
    };
  });
  /** What the file in view says of its edits and saves: as its adapter reports it. */
  const takeSave = (state: SaveState, detail?: SaveStateDetail) => {
    // New unsaved edits after a yes to the close steps: they are asked about again.
    if (!detail?.reset && isDirty(state)) forgetApproval();
    if (!detail?.reset) noteOwnSave(detail?.version, detail?.sha256);
    setSave(detail?.reset ? null : { state, detail });
  };
  const failed = () => {
    const s = save();
    return !!s && saveFailed(s.state, s.detail);
  };
  const word = () =>
    stateWord({
      state: saveState(),
      failed: failed(),
      pinned: !!props.pinned && !!props.pin && props.revision?.id === (props.pin.revision ?? props.revision?.id),
      delivered: !!props.delivered,
      edited: (save()?.detail?.pendingEdits ?? 0) > 0,
    });
  // Leaving the page while a save is out, failed or stands in conflict asks first; a file that saved itself never does,
  // and edits still waiting their pause are saved as the page is hidden or left (each adapter's own flush). Never on a
  // server's render (no page to leave).
  // Staged PDF redactions are never saved by themselves (they wait for Apply redactions): leaving drops them, so it
  // asks too. The listener is there only while one of these holds: a clean file (a thread's card) adds none.
  const mayLose = createMemo(() => {
    const st = saveState();
    const d = save()?.detail;
    return st === "saving" || st === "conflict" || failed() || !!d?.stagedRedactions || !!d?.openDraft;
  });
  if (typeof window !== "undefined" && typeof window.addEventListener === "function" && typeof window.removeEventListener === "function") {
    const beforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = "";
    };
    createEffect(mayLose, (on) => {
      if (!on) return;
      window.addEventListener("beforeunload", beforeUnload);
      return () => window.removeEventListener("beforeunload", beforeUnload);
    });
  }

  // ------------------------------------------------------------------------------------------- the main mount

  // The main canvas is mounted once per adapter, deliverable and revision (`#10613` P1-4), never per file address,
  // placement or Compare. A new revision while edits are unsaved is held: the edits stay until they are saved or
  // the person drops them.
  // `key` is what the canvas is mounted for (it never changes without a remount); `at` is the revision it shows now,
  // which moves without a remount when the mount takes a revision its own save made (`adoptOwn`).
  type Mounted = { key: string; at: string; adapter: DeliverableAdapter; revision: DeliverableRevisionRecord | null; fileUrl: string };
  const desired = createMemo<Mounted>(() => {
    const a = adapter();
    const key = mountKey(a.id, props.deliverable.id, props.revision?.id);
    return { key, at: key, adapter: a, revision: props.revision, fileUrl: props.fileUrl };
  });
  const [mounted, setMounted] = createSignal<Mounted>(untrack(desired), { ownedWrite: true });
  const [held, setHeld] = createSignal<Mounted | null>(null, { ownedWrite: true });
  /**
   * Every remount draws a fresh canvas: its render key carries a generation of its own. A mount that took its own
   * save's revision in place keeps the key it opened with (`adoptOwn`), so picking that first revision again in Version
   * history would otherwise give the same key, and the edited bytes would stay drawn under the older revision.
   */
  let generation = 0;
  const remount = (next: Mounted) => {
    setHeld(null);
    setSave(null);
    setSelection(null);
    setOwnSaves([]);
    setMounted({ ...next, key: `${next.at}#${++generation}` });
  };
  /** Whether `next` is a revision a save on the current mount made: the same adapter and file, now the head. */
  const isOwn = (cur: Mounted, next: Mounted) =>
    next.adapter.id === cur.adapter.id &&
    ownSaveMatches(untrack(ownSaves), next.revision, cur.revision, untrack(() => props.deliverable)) &&
    mountKey(next.adapter.id, untrack(() => props.deliverable.id), next.revision?.id) === next.key;
  /**
   * The mount takes its own save's revision in place: the adapter is handed the new revision and address (it advances
   * what its next save expects, and reads nothing again), and stays mounted.
   */
  const adoptOwn = (cur: Mounted, next: Mounted) => {
    setHeld(null);
    setMounted({ ...cur, at: next.key, revision: next.revision, fileUrl: next.fileUrl });
  };
  createEffect(
    () => desired(),
    (next) => {
      const cur = untrack(mounted);
      const stepNow = mountStep(cur.at, next.key, untrack(saveState));
      if (stepNow !== "keep" && isOwn(cur, next)) adoptOwn(cur, next);
      else if (stepNow === "keep") {
        setHeld(null);
        // Same revision: a re-minted address or a refreshed record reaches the adapter without tearing it down. A record
        // read again with every field the same is not refreshed (`#38144`): nothing reaches the adapter.
        if (!sameRevisionRecord(next.revision, cur.revision) || next.fileUrl !== cur.fileUrl) setMounted({ ...cur, revision: next.revision, fileUrl: next.fileUrl });
      } else if (stepNow === "hold") setHeld(next);
      else remount(next);
    },
    { defer: true },
  );
  // A held revision that turns out to be this mount's own save (its answer came back after the hub's read) is taken in
  // place; else, once the held-back edits are saved, the waiting revision opens.
  createEffect(
    () => [held(), saveState(), ownSaves()] as const,
    ([h, state]) => {
      if (!h) return;
      const cur = untrack(mounted);
      if (isOwn(cur, h)) adoptOwn(cur, h);
      else if (!isDirty(state)) remount(h);
    },
    { defer: true },
  );
  // A note named by the address (`?note=`): picked, with Notes open at it.
  createEffect(
    () => props.note ?? null,
    (id) => {
      if (!id) return;
      setSelectedNote(id);
      setNotesBy(true);
    },
    { defer: true },
  );
  const editNoun = () => editNounFor(officeKind() ?? "other");
  /** The composer's edit count and selection chip: none while the file's own notice speaks of a conflict (`#20494`). */
  const pendingEdits = () => trayEdits(saveState(), save()?.detail?.pendingEdits ?? 0, failed());
  /** The replies Send takes: one on a note still a draft here stays until that note has gone (`repliesToSend`, `sendAllNow`). */
  const repliesGoing = () => {
    const drafts = new Set(parts().drafts.map((n) => n.id));
    return [...replies().keys()].filter((note) => !drafts.has(note)).length;
  };
  /** What waits, as tokens: the edits not yet returned first, then the drafts, replies and unsaved edits. */
  const summary = () => updatesSummary(offeredEdits(), traySummary(parts().drafts.length, pendingEdits(), editNoun(), repliesGoing()));
  // Ask again is offered again once the revision in view changes: its id, a memo, never a record read again.
  const revisionId = createMemo(() => props.revision?.id ?? "");
  createEffect(
    revisionId,
    () => {
      setAskedAgain(false);
    },
    { defer: true },
  );
  /** The member's own merge of the proposal in view, when there is one: Keep mine supersedes by it. */
  const superseder = () => props.supersedeWith ?? supersederOf(banner().revision, props.revisions ?? []);
  const banner = createMemo(() =>
    proposalBanner({ viewing: props.revision, headRevision: props.deliverable.head_revision, headSeq: props.latestSeq, proposedCount: props.proposedCount ?? 0, pin: props.pin ?? null, me: props.me }),
  );
  /** Whether this is a release (NI-P2, an app build): its card's own links (Install, Copy share link) are its ways out. */
  const release = () => isReleaseDeliverable(props.deliverable);
  /** A provider's document to open there; never a release's (its card links to it, and its provider's id is no name). */
  const provider = () => (props.deliverable.source.kind === "provider" && !release() && isSafeProviderUrl(props.deliverable.source.url) ? props.deliverable.source : null);
  const notesWritable = () => !!props.sendCommand && !props.deliverable.archived;
  /** Notes may be written here now: the file takes notes, and the revision shown is the one being worked on (or a proposal). */
  const notesCanWrite = () => notesWritable() && (!readOnly() || props.revision?.state === "proposed");
  /**
   * Whether Notes is offered at all: where notes can be written, or where there are some to read (open, resolved or a
   * draft). A read-only file with none (an answered ask's picture, a wiki diagram) has no Notes button and no empty
   * rail: the file has the whole surface.
   */
  const offersNotes = () => notesCanWrite() || live().length > 0;
  /**
   * The notes lent to the pictures inside this file (`DeliverableHost.imageNotes`): a deliverable of the hub's (`del_…`)
   * where notes can be written now, its notes read as the rail reads them and written with its own commands.
   */
  const imageNotes = createMemo((): DeliverableImageNotes | null => {
    const send = props.sendCommand;
    if (!send || !notesCanWrite() || !HUB_DELIVERABLE.test(props.deliverable.id)) return null;
    return { kind: "deliverable", deliverable: props.deliverable.id, revision: props.revision?.id ?? null, notes: live, send };
  });
  // Never left open where Notes is not offered (its default for Expanded included): it opens again by its own default, or
  // by hand, once notes can be written or there are some to read.
  createEffect(
    offersNotes,
    (offers) => {
      if (!offers && untrack(notesOpen)) setNotesOpen(false);
    },
  );
  /** Files and references go on its notes: a deliverable the hub keeps, never a bridged file. */
  const attachable = () => notesWritable() && (props.attachmentsEnabled ?? props.deliverable.id.startsWith("del_"));
  const targetThread = () => props.thread ?? props.deliverable.thread;
  /** Where words spoken into Notes are spoken from: the file's thread and project (Open point 12). */
  const spokenFrom = () => ({ thread: targetThread(), project: props.deliverable.project });

  // ------------------------------------------------------------------------------------------------- commands

  const refuse = (e: unknown) => setRefusal(e instanceof Error ? e.message : String(e));

  // ------------------------------------------------------------------------------- working assets (NI-W7)
  const framed = () => props.placement !== "inline" && props.placement !== "compare";
  /** Whether the hub shows renders and their working assets (`feat:media_renders`): without it, no banner and no strip. */
  const showsRenders = useMediaRenders();
  /** This file is a working asset: the banner says so, with its parent (the agent promotes it, `deliverable_promote`). */
  const workingAsset = () => showsRenders() && framed() && props.deliverable.role === "working_asset";
  const parentName = useDeliverableName(() => (workingAsset() ? props.deliverable.parent_deliverable : null));
  /** A Deliverable's own working assets, in a folded strip under its bar. */
  const assets = useWorkingAssets(() => (framed() && props.deliverable.role !== "working_asset" ? props.deliverable.id : null));
  // Left to the router when the host says nothing: loaded on the press, so a surface drawn with no page (a server's
  // render, a test) never reads the address bar.
  const openOther = (id: DeliverableId) => {
    if (props.onOpenDeliverable) return props.onOpenDeliverable(id);
    void import("../route").then(({ go, place }) => go({ project: place().project, screen: { kind: "deliverable", id } }));
  };
  /** Whether this surface offers Download: the host's own, or a safe `fileUrl` to link to. */
  const offersDownload = () => !release() && (!!props.onDownload || isSafeFileUrl(props.fileUrl));
  /** Whether the bar itself shows Download: only where it has the room (More keeps it everywhere). */
  const downloadInBar = () => chrome().right.includes("download") && offersDownload() && !narrow();
  /** Download (More, and an adapter's own Download full file): the host's, which never navigates the app away; else a link to `fileUrl`. */
  const downloadFile = async (): Promise<void> => {
    if (props.onDownload) {
      setRefusal(null);
      return Promise.resolve(props.onDownload()).then(
        () => undefined,
        (e: unknown) => void refuse(e),
      );
    }
    if (!isSafeFileUrl(props.fileUrl)) return;
    await saveDirectUrl(props.fileUrl, props.deliverable.name, { mime: props.deliverable.media_type });
  };
  /**
   * A note change the hub refused: Notes says it where it was made (each command rejects with why). Closed since (the
   * change was drawn at once, so nothing held the member there), the file's banner says it, and what did not happen.
   */
  const refusedAway = (what: string, e: unknown) => {
    if (!untrack(notesShown)) refuse(new Error(`${what}. ${e instanceof Error ? e.message : String(e)}`));
  };
  let optMade = 0;
  /**
   * Add note (Wave E2): the draft is drawn at once in Ready to send (its count, the tray, its marker on the canvas), its
   * Dictated mark and what it carries with it, before the hub answers; refused, it is taken back and the promise
   * rejects with why. Resolves once the hub took it.
   */
  const addNote = (body: string, voice = false, carried?: NoteCarried, shown?: NoteShown): Promise<unknown> => {
    byHand();
    const picked = selection();
    const sel: DeliverableSelector = picked ?? { kind: "whole" };
    const checked = validateSelector(sel);
    if (!checked.ok) return Promise.reject(new Error(checked.error));
    if (!props.sendCommand) return Promise.reject(new Error(t("deliverables.note.readOnly")));
    const args: Record<string, unknown> = { deliverable: props.deliverable.id, selector: checked.selector, body };
    // Spoken words go marked, never signed: the hub tells the thread "(dictated)" and the rail draws the mark.
    if (voice) args.voice = true;
    // Files and references only when it carries some: an older hub never sees them empty.
    Object.assign(args, carriedArgs(carried));
    if (props.revision) args.revision = props.revision.id;
    const at = Date.now();
    const temp = `${OPTIMISTIC_NOTE}${at.toString(36)}-${++optMade}`;
    const me = props.me ?? { kind: "member" as const, member: "" };
    // Where its replies wait, read now: the hub may answer once this surface is gone.
    const queue = untrack(replyKey);
    const key = drawOp({
      kind: "add",
      note: optimisticDraft({ id: temp, deliverable: props.deliverable.id, revision: props.revision?.id ?? props.deliverable.head_revision ?? "", selector: checked.selector, body, author: me as Actor, voice, carried, shown, at }),
    });
    // A place picked by hand is let go once noted, a range marked on the timeline too (`#22245` n4: the player drops its
    // marks and follows the playhead again). The playhead's moment is not: it keeps following the film, so a second
    // note during playback lands where the film is then (`#19158` P2-3); only its chip's × lets go of it.
    if (!isMoment(untrack(selection))) setSelection(null);
    const going = run({ ok: true, command: DELIVERABLE_COMMANDS.noteAdd, args }, props.sendCommand).then(
      (out) => {
        const real = createdNoteId(out);
        if (real) {
          // Named: every change drawn on it, its selection, a discard made meanwhile and the reply waiting on it follow
          // it to its own id.
          named.set(temp, real);
          const edit = rewrites.get(temp);
          if (edit && !rewrites.has(real)) rewrites.set(real, edit);
          renameQueuedReply(queue, temp, real);
          setRenamed((m) => new Map([...m, [temp, real]]));
          putOps(renameNoteOps(opsNow, temp, real));
          if (untrack(selectedNote) === temp) setSelectedNote(real);
          if (untrack(gone).has(temp)) setGone((g) => new Set([...g, real]));
        } else queueReplyFor(queue, temp, null); // Unnamed, it never can be replied to by this id.
        settleOp(key);
        return out;
      },
      (e: unknown) => {
        // Refused: the draft and every change drawn on it go; a place let go of comes back if none was picked since.
        putOps(opsNow.filter((o) => o.key !== key && (o.kind === "add" || o.note !== temp)));
        // A reply waiting on it goes with it.
        queueReplyFor(queue, temp, null);
        if (untrack(selectedNote) === temp) setSelectedNote(null);
        if (picked && !isMoment(picked) && !untrack(selection)) setSelection(picked);
        refusedAway(t("deliverables.note.notAdded"), e);
        throw e;
      },
    );
    // Kept after it lands: a change made later on the `opt:dnt:` draft still reads how its add ended.
    const landed = going.then(
      () => named.get(temp) ?? Promise.reject(new Error(noteUnnamed())),
      () => null,
    );
    landed.catch(() => undefined);
    adding.set(temp, landed);
    return going;
  };
  /**
   * A draft's edit, drawn at once (its words, its mark, what it carries); refused, the draft is as it was and the
   * promise rejects with why. A draft still being added is edited once the hub named it.
   */
  const editDraft = (n: DeliverableNoteRecord, body: string, voice = false, carried?: NoteCarried, shown?: NoteShown): Promise<unknown> => {
    byHand();
    const plan = planDraftEdit(n, body, props.me, voice, carried);
    if (!plan.ok) return Promise.reject(new Error(plan.error));
    if (!props.sendCommand) return Promise.reject(new Error(t("deliverables.note.readOnly")));
    const fields: NotePatch = { body, voice: voice ? true : undefined };
    const change = { ...("files" in plan.args ? { files: plan.args.files } : {}), ...("refs" in plan.args ? { refs: plan.args.refs } : {}) };
    Object.assign(fields, shownCarried(change, shown, n));
    const key = drawOp({ kind: "patch", note: n.id, fields });
    const send = props.sendCommand;
    const going = writingNow(
      landedId(n.id).then(
        (id) => {
          // Its add was refused: the draft is gone already, and said so; its edit is drawn no more.
          if (!id) return void dropOp(key);
          return run({ ...plan, args: { ...plan.args, note: id } }, send).then(
            (r) => (settleOp(key), r),
            (e: unknown) => {
              dropOp(key);
              unsend(n.id);
              refusedAway(t("deliverables.note.editNotSaved"), e);
              throw e;
            },
          );
        },
        // Taken but not named yet: nothing is sent by its `opt:dnt:` id, and the words typed are kept.
        (e: unknown) => {
          dropOp(key);
          unsend(n.id);
          refusedAway(t("deliverables.note.editNotSaved"), e);
          throw e;
        },
      ),
    );
    const edit = { going: true, saved: going.then(() => true, () => false) };
    void edit.saved.then(() => (edit.going = false));
    rewrites.set(named.get(n.id) ?? n.id, edit);
    return going;
  };
  /**
   * Discard: the draft goes at once, said once the hub took it, and a reply waiting on it (its Send was refused) goes
   * with it; refused, both are back and the promise rejects with why.
   */
  const discard = (n: DeliverableNoteRecord): Promise<unknown> => {
    byHand();
    const plan = planDiscard(n, props.me);
    if (!plan.ok) return Promise.reject(new Error(plan.error));
    if (!props.sendCommand) return Promise.reject(new Error(t("deliverables.note.readOnly")));
    const send = props.sendCommand;
    // Where its replies wait, read now: the hub may answer once this surface is gone.
    const queue = untrack(replyKey);
    const hide = (ids: readonly string[]) => setGone((s) => new Set([...s, ...ids]));
    const unhide = (ids: readonly string[]) => setGone((s) => new Set([...s].filter((x) => !ids.includes(x))));
    hide([n.id]);
    if (untrack(selectedNote) === n.id) setSelectedNote(null);
    return writingNow(
      landedId(n.id).then(
        (id) => {
          // Its add was refused: the draft is gone already, and said so; nothing is left hidden for it.
          if (!id) return void unhide([n.id]);
          if (id !== n.id) hide([id]);
          return run({ ...plan, args: { ...plan.args, note: id } }, send).then(
            (r) => {
              for (const x of new Set([n.id, id])) queueReplyFor(queue, x, null);
              // Said once it is so: the draft is out of sight already, and "Note discarded" over one come back is a lie.
              props.onSaid?.(t("deliverables.note.discarded"));
              return r;
            },
            (e: unknown) => {
              unhide([n.id, id]);
              refusedAway(t("deliverables.note.notDiscarded"), e);
              throw e;
            },
          );
        },
        // Taken but not named yet: it is back, and nothing is sent by its `opt:dnt:` id.
        (e: unknown) => {
          unhide([n.id]);
          refusedAway(t("deliverables.note.notDiscarded"), e);
          throw e;
        },
      ),
    );
  };
  const queueReply = (n: DeliverableNoteRecord, body: string | null, voice = false, reopen = false, attached?: ReplyAttached) => (byHand(), queueReplyFor(replyKey(), n.id, body, voice, reopen, attached));
  /**
   * The one send (7.3): every reply that waits, every draft, then the words typed, to the file's thread; a file with no
   * thread starts one first (`onStartThread`) and what waits goes to it. A file with nothing the hub keeps (a file in
   * Files, a page) has nothing to send but the words: Start thread carries them (`#13256` P1-5).
   */
  let sending: Promise<unknown> = Promise.resolve();
  /** The one send, queued: resolves `false` only when Start thread's close steps were answered no (nothing sent). */
  const sendQueued = (text: string, about: DeliverableSelector | null): Promise<boolean | void> => {
    // One send at a time (`#14990` P2-N7): a send pressed while another is still going (Ask again, then Send) waits for
    // it, and then finds the replies and drafts it took already gone, so nothing is posted twice.
    // An edit still on its way as Send is pressed: refused before the send's turn comes, its old words stay back too.
    const pressed = rewriting();
    const run = sending.then(() => sendAllNow(text, about, pressed));
    sending = run.catch(() => undefined);
    return run;
  };
  const sendAll = (text: string, about: DeliverableSelector | null): Promise<void> => {
    return sendQueued(text, about).then(() => undefined);
  };
  const sendAllNow = async (text: string, about: DeliverableSelector | null, pressed: readonly string[] = []): Promise<boolean | void> => {
    const send = props.sendCommand;
    let to = targetThread();
    const starting = props.standalone || !to;
    // What the file has staged is saved first, before any thread is started or anything is read (`#19158` P1-1), so
    // the edits returned are the newest. A save that is not done (unsaved, in conflict, still saving) keeps the edits
    // back, never the rest (`#22245` n3): the words, Ask again, Start thread, replies and drafts still go, and the
    // edits wait in the tray. With nothing else to send, the save's own words stop it.
    let keepEdits = false;
    if (send) {
      const unsaved = await flushEdits();
      if (unsaved) {
        const more = !!text.trim() || starting || replies().size > 0 || parts().drafts.length > 0;
        if (!more) throw new Error(unsaved);
        keepEdits = true;
      }
    }
    // Start thread may go with no words (the host opens a draft about the file); a send to a thread needs something.
    if (!send && !text.trim() && !starting) throw new Error(t("deliverables.send.nothing"));
    if (starting) {
      if (!props.onStartThread) throw new Error(t("deliverables.send.noThread"));
      // Start thread leaves this file for a new draft: unsaved edits are asked about first, and a no keeps the file,
      // its edits and the words typed, with no draft seeded and nothing opened.
      if ((keepEdits || unsavedNow() !== null) && !(await closeSteps())) return false;
      const made = await props.onStartThread(text, about, { withEdits: !keepEdits });
      if (!made) return;
      to = made;
      text = "";
    }
    let sentAny = false;
    if (send) {
      // The replies queued on sent notes go IN the batch below (`replies`, reply-only too): one event, one wake. They are
      // taken for this send (`takeBatchReplies`): a second send meanwhile (an ask's answer, a new thread's carry) never
      // carries them too. Each leaves the queue once the batch is taken, unless written again meanwhile; one an older hub
      // took on its own first (`holdCompat.ts::sendRepliesAware`) leaves at once. They are let go in a `finally`
      // (#36396 m-B): a throw anywhere after the take (the plan, the send) never leaves them on their way for ever.
      // A picture whose replies wait with the Markdown deliverable it is in (`replyKey`) never takes them into its own
      // batch, which keeps them where they are (`noteSinkBridge`): the deliverable's own Send carries them.
      const queued: ReservedReplies = replyKey() === props.deliverable.id ? takeBatchReplies(replyKey()) : { deliverable: replyKey(), replies: [], written: () => {}, done: () => {} };
      const waiting = parts().drafts;
      // A reply on a note that is a draft again (its Send was refused) waits until the note has gone: the hub reads a
      // batch's replies before its drafts, and refuses the whole of it for one on a draft.
      for (const d of waiting) queued.keep?.(d.id);
      // One on a note that is gone (discarded here or elsewhere) stays back too: the hub refuses the whole batch for it.
      const here = new Set(untrack(live).map((n) => n.id));
      for (const r of [...queued.replies]) if (!here.has(r.note)) queued.keep?.(r.note);
      const edits = keepEdits ? null : (untrack(offeredEdits) ?? null);
      let out: { deliverable?: { edits_to?: unknown } } | null = null;
      let batch: ReturnType<typeof planSendUpdates> | null = null;
      let drafts: DeliverableNoteRecord[] = [];
      let unnamed: ReadonlySet<number> = new Set();
      // What this send draws ahead of the hub (Wave E2), taken back in the `finally` below unless the hub took the batch.
      const keys: number[] = [];
      const going = new Map(queued.replies.map((r) => [r.note, r.body] as const));
      const letGo = () => {
        if (going.size) setReplying((m) => new Map([...m].filter(([note, body]) => going.get(note) !== body)));
      };
      const editsWere = untrack(sentEditsTo);
      const rollback = () => {
        for (const k of keys) dropOp(k);
        letGo();
        if (edits) setSentEditsTo(editsWere);
      };
      let taken = false;
      try {
        // The drafts, the edits and the words typed in ONE batch: the hub tells the thread of all of them in one wake,
        // never one per part (7.3). The words as a steer says them: about the part picked, when one is.
        const words = text.trim() && props.onSteer ? (about ? aboutPlace(about, text.trim()) : text.trim()) : "";
        const sendable = planSendUpdates(props.deliverable.id, waiting, props.me, to, edits, words, queued.replies);
        if (sendable.ok) {
          // Drawn at once (Wave E2): the drafts are sent notes in Open, each reply is in its note's thread (a resolved
          // note it reopens is open again), the edits are no longer offered, and the tray folds away.
          const at = Date.now();
          const me = (props.me ?? { kind: "member", member: "" }) as Actor;
          for (const d of waiting) keys.push(drawOp({ kind: "patch", note: d.id, fields: { batch_state: "sent", sent_at: at } }));
          const notesNow = untrack(live);
          const attachedNow = untrack(replyAttached);
          for (const r of queued.replies) {
            const n = notesNow.find((x) => x.id === r.note);
            if (!n) continue;
            const a = attachedNow.get(r.note);
            keys.push(drawOp({ kind: "replies", note: r.note, had: replyCountOf(n), replies: [optimisticReply(r, me, at, a ? { stored: a.stored, refs: a.refs.filter((x) => r.refs?.some((y) => y.kind === x.kind && y.id === x.id)) } : null)] }));
            if (r.reopen && n.status === "resolved") keys.push(drawOp({ kind: "patch", note: r.note, fields: statusPatch("open", me, at) }));
          }
          if (going.size) setReplying((m) => new Map([...m, ...going]));
          if (edits) setSentEditsTo(edits.toRevision);
          // A draft still being added goes by the hub's name for it (one refused is gone already); an edit or a discard
          // still on its way lands first, so the batch carries the newest words and never a discarded draft.
          // One the hub took but named none stays in Ready to send, said so below: never sent by its `opt:dnt:` id.
          const edited = new Set([...pressed, ...rewriting()]);
          const landed = await Promise.allSettled(waiting.map((d) => landedId(d.id)));
          await Promise.allSettled([...writing]);
          const hidden = untrack(gone);
          // Its newest edit refused (said where it was made): the draft stays in Ready to send, its edit open on the
          // words written, and its old words never go.
          const unsaved = new Set<string>();
          for (const was of edited) {
            const id = named.get(was) ?? was;
            if (!(await (rewrites.get(id) ?? rewrites.get(was))!.saved)) unsaved.add(id);
          }
          // The drafts' own patches are the first `waiting.length` keys, in order.
          const stay = new Set(waiting.flatMap((_, i) => (landed[i]!.status === "rejected" ? [keys[i]!] : [])));
          unnamed = stay;
          for (const k of stay) dropOp(k);
          waiting.forEach((d, i) => void (unsaved.has(named.get(d.id) ?? d.id) && dropOp(keys[i]!)));
          drafts = waiting.flatMap((d, i) => {
            const l = landed[i]!;
            const id = l.status === "fulfilled" ? l.value : null;
            return id && !hidden.has(d.id) && !hidden.has(id) && !unsaved.has(id) ? [{ ...d, id }] : [];
          });
          // A reply on a note still being added goes by the hub's name for it; one whose note was refused waits.
          const answers = queued.replies.flatMap((r) => {
            const id = r.note.startsWith(OPTIMISTIC_NOTE) ? named.get(r.note) : r.note;
            return id ? [{ ...r, note: id }] : [];
          });
          batch = planSendUpdates(props.deliverable.id, drafts, props.me, to, edits, words, answers);
          if (batch.ok) {
            out = (await send(batch.command as DeliverableCommandName, batch.args)) as { deliverable?: { edits_to?: unknown } } | null;
            taken = true;
          } else if (stay.size) {
            // Nothing else to send: said, never a send that silently did nothing.
            throw new Error(noteUnnamed());
          }
        }
      } finally {
        // Not taken (refused, nothing to send, or a throw on the way): every reply waits again, unless written again
        // meanwhile, and what was drawn is taken back.
        queued.done(taken);
        if (!taken) rollback();
      }
      // Only a reply on a note the hub has not named yet: said, never a send that silently did nothing.
      if (!batch && !starting && !text.trim() && [...queuedReplies(replyKey()).keys()].some(isOptimisticNote)) throw new Error(noteUnnamed());
      if (taken && batch?.ok) {
        letGo();
        for (const k of keys) settleOp(k);
        // Sent: they leave the tray now, before the host's next read, so they can't be sent twice. The hub keeps what
        // was returned; until its next read says so, the range it returned (its own `edits_to`, `#19158` m1) is hidden.
        setSent((s) => new Set([...s, ...drafts.map((d) => d.id)]));
        // The rest went: the draft still being saved waits in Ready to send, and why is said.
        if (unnamed.size) refuse(new Error(t("deliverables.send.notAll", { why: noteUnnamed() })));
        if (edits) setSentEditsTo(typeof out?.deliverable?.edits_to === "string" ? out.deliverable.edits_to : edits.toRevision);
        sentAny = true;
        // The words went with the batch: never a second message. A hub that predates `text` took the batch without
        // them (`TEXT_UNSENT`): they go on their own below, never lost.
        if (batch.args.text && !textUnsent(out)) text = "";
      }
    }
    if (text && props.onSteer) await props.onSteer(text, about);
    if (sentAny && props.context === "files") props.onSaid?.(t("deliverables.send.sentTo", { name: props.deliverable.name }));
    if (sentAny && props.context === "notice") props.onSaid?.(t("deliverables.send.sentToThread"));
  };
  /**
   * Saves what the file has staged now (`#19158` P1-1): every adapter's own flush (`flushEdits`), then a save still
   * landing is waited for (a bounded while). Null once nothing is left unsaved; else the words for why not, the
   * adapter's own when it gave some.
   */
  const flushEdits = async (): Promise<string | null> => {
    for (const step of [...flushers]) {
      let why: string | null;
      try {
        why = await step();
      } catch (e) {
        why = e instanceof Error ? e.message : String(e);
      }
      if (why) return why;
    }
    const until = Date.now() + SETTLE_SAVES_MS;
    while (Date.now() < until && untrack(saveState) === "saving") await new Promise((done) => setTimeout(done, 100));
    return unsavedNow();
  };
  /** Null when the save is done; else the words for why not (unsaved, in conflict, still saving), the adapter's own first. */
  const unsavedNow = (): string | null => {
    const st = untrack(saveState);
    if (st === "saving" || st === "unsaved" || st === "conflict") return untrack(save)?.detail?.message || UNSAVED_WORDS[st];
    return null;
  };
  /**
   * `flushEdits` for a host that will not wait on a line: a save that has not landed in `SETTLE_SAVES_MS` (its upload
   * or commit waits on a line that dropped) answers "still saving" then, and goes on by itself. Send updates to thread
   * calls `flushEdits` itself, as before.
   */
  const settleSaves = async (): Promise<string | null> => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<typeof LATE>((done) => (timer = setTimeout(() => done(LATE), SETTLE_SAVES_MS)));
    try {
      const why = await Promise.race([flushEdits(), late]);
      return why === LATE ? (unsavedNow() ?? UNSAVED_WORDS.saving) : why;
    } finally {
      clearTimeout(timer);
    }
  };
  /** The revision the last save made, while the file is in its saved state (see `DeliverableSaveCheck`). */
  const savedVersion = (): string | null | undefined => {
    const s = untrack(save);
    return s?.state === "saved" ? (s.detail?.version ?? null) : undefined;
  };
  props.saveCheck?.(Object.assign(unsavedNow, { settle: settleSaves, savedVersion }));
  onCleanup(() => props.saveCheck?.(null));
  /**
   * `DeliverablePending.settled`: every send under way or queued, and every edit and discard on its way (one refused
   * brings its draft back). Apart from the close steps, which a send runs itself (Start thread): those waiting for the
   * send would wait for each other, and Back and Escape would wait on the line.
   */
  const sendSettled = async (): Promise<boolean> => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<false>((done) => (timer = setTimeout(() => done(false), SETTLE_SAVES_MS)));
    const landed = async () => {
      for (let seen: Promise<unknown> | null = null; seen !== sending || writing.size > 0; ) {
        seen = sending;
        await Promise.allSettled([seen, ...writing]);
      }
      return true;
    };
    try {
      return await Promise.race([landed(), late]);
    } finally {
      clearTimeout(timer);
      // What a refusal took back is in `waiting` for whoever reads it next.
      flush();
    }
  };
  /**
   * Dismiss: the member edited for themselves; the run offered now is marked seen on this device. Until a newer save, a
   * send from this file never carries it; a newer save that extends the same run offers it whole again, the dismissed
   * part too (`heldEditsSummary`), and the next send carries all of it. A commit by someone else in between ends the
   * run there (`held_edits`): a save after it offers only its own new run. An ask's answer asks per ask
   * (`return_edits`), so one whose other pinned file still offers edits returns these too (`#22245` m1).
   */
  const dismissEdits = () => {
    const e = offeredEdits();
    if (e) props.onEditsReturned?.(e.toRevision, e.toSeq);
  };
  /** The held edits the hub was just sent up to: hidden until its next read stops offering them. */
  const [sentEditsTo, setSentEditsTo] = createSignal<string | null>(null, { ownedWrite: true });
  /** The held edits the tray offers: the host's, less a range just sent. */
  const offeredEdits = () => {
    const e = props.edits;
    return e && e.toRevision !== sentEditsTo() ? e : null;
  };
  props.pendingCheck?.({ waiting: () => !!summary(), settled: sendSettled });
  onCleanup(() => props.pendingCheck?.(null));
  /** More's "Upload revised file": the file picked is committed as the member's next revision, Saving meanwhile. */
  let uploadInput: HTMLInputElement | undefined;
  const offersUpload = () => !!props.onUploadRevision && !release() && !readOnly() && props.placement !== "inline" && props.placement !== "compare" && !props.deliverable.archived;
  /** How far an upload has gone (0 to 1), said in the bar while it runs (`#19158` P2-6); null when none runs. */
  const [uploading, setUploading] = createSignal<number | null>(null, { ownedWrite: true });
  const uploadRevision = async (file: File) => {
    if (!props.onUploadRevision) return;
    setRefusal(null);
    setSave({ state: "saving" });
    setUploading(0);
    try {
      await props.onUploadRevision(file, (done) => setUploading(Math.max(0, Math.min(1, done))));
      setUploading(null);
      setSave({ state: "saved", detail: { version: null } });
      props.onSaid?.(t("deliverables.rev.uploaded"));
    } catch (e) {
      setUploading(null);
      setSave(null);
      refuse(e);
    }
  };
  /**
   * Resolve or Reopen, drawn at once (its tab, the counts, its token, its marker); refused, it is back as it was and the
   * promise rejects with why.
   */
  const setStatus = (n: DeliverableNoteRecord, status: "open" | "resolved"): Promise<unknown> => {
    byHand();
    setRefusal(null);
    const send = props.sendCommand;
    if (!send) return Promise.reject(new Error(t("deliverables.note.readOnly")));
    const key = drawOp({ kind: "patch", note: n.id, fields: statusPatch(status, props.me, Date.now()) });
    return landedId(n.id)
      .then((id) => (id ? run({ ok: true, command: DELIVERABLE_COMMANDS.noteUpdate, args: { note: id, status } }, send).then(() => true) : false))
      .then(
        // Its add was refused: the draft is gone, and said so; its patch is drawn no more.
        (took) => (took ? settleOp(key) : dropOp(key)),
        (e: unknown) => {
          dropOp(key);
          refusedAway(status === "resolved" ? t("deliverables.note.notResolved") : t("deliverables.note.notReopened"), e);
          throw e;
        },
      );
  };
  const decide = async (d: ProposalDecision) => {
    const rev = banner().revision;
    if (!rev) return;
    setDeciding(true);
    setRefusal(null);
    try {
      await run(planResolveProposal(rev, d), props.sendCommand);
      props.onSaid?.(d === "accept" ? t("deliverables.rev.accepted", { n: String(rev.seq) }) : t("deliverables.rev.rejectedNow", { n: String(rev.seq) }));
      if (props.placement === "compare") void movePlacement("fullpage");
    } catch (e) {
      refuse(e);
    } finally {
      setDeciding(false);
    }
  };
  const keepMine = async () => {
    const rev = banner().revision;
    if (!rev) return;
    setDeciding(true);
    setRefusal(null);
    try {
      const by = superseder();
      await run(planKeepMine(rev, by), props.sendCommand);
      props.onSaid?.(by ? t("deliverables.rev.gaveWayNow", { n: String(rev.seq) }) : t("deliverables.rev.keptYours"));
      if (props.placement === "compare") void movePlacement("fullpage");
    } catch (e) {
      refuse(e);
    } finally {
      setDeciding(false);
    }
  };
  /** Ask again (9.3): one line to the thread with what waits, then back to Expanded on the head; not again meanwhile. */
  const askAgain = async (line: string) => {
    // One at a time, as Accept and Reject: a second press (or a send meanwhile) never sends what waits twice (`#14990` P2-N7).
    if (untrack(deciding) || untrack(askedAgain)) return;
    setDeciding(true);
    setRefusal(null);
    try {
      // A no to Start thread's close steps sent nothing: Ask again stays offered, and Compare stays.
      if ((await sendQueued(line, null)) === false) return;
      setAskedAgain(true);
      if (props.placement === "compare") void movePlacement("fullpage");
    } catch (e) {
      refuse(e);
    } finally {
      setDeciding(false);
    }
  };
  const restore = () => {
    if (props.onRestore) return props.onRestore();
    if (!props.sendCommand) return;
    setRefusal(null);
    void props.sendCommand("deliverable.archive" as DeliverableCommandName, { deliverable: props.deliverable.id, archived: false }).catch(refuse);
  };

  // ---------------------------------------------------------------------------------------------- find in file

  /** What had the focus before Find took it: it has it back as Find closes. */
  let findOpener: HTMLElement | null = null;
  /** Whether this surface takes ⌘F (Ctrl+F off a Mac) now: one that can be searched, never a card inline in a thread. */
  const findable = () => canFind() && props.placement !== "inline";
  /** The adapter's Find that answers Find in file now: never Compare's, whose Find stays the surface's. */
  const activeFindHandler = () => (props.placement === "compare" ? null : adapterFind());
  /** Whether a Find is open here, the adapter's or the surface's: the bar's Find button says so. */
  const findActive = () => {
    const h = activeFindHandler();
    return h ? h.isOpen() : finding();
  };
  const openFind = () => {
    if (!canFind()) return;
    const h = untrack(activeFindHandler);
    if (h) {
      if (untrack(finding)) closeFind();
      h.open();
      return;
    }
    const was = typeof document !== "undefined" ? document.activeElement : null;
    if (was instanceof HTMLElement && was !== document.body && !was.closest(".dlv-find")) findOpener = was;
    setFinding(true);
    // Open already: the words in the field are chosen to type over, as a second ⌘F does in any Find.
    queueMicrotask(() => {
      findInput?.focus();
      findInput?.select();
    });
  };
  const closeFind = () => {
    // The focus anywhere in the form (the field, Previous, Next, ✕) goes back as it closes, never to the body.
    const hadFocus = !!findInput?.closest(".dlv-find")?.contains(findInput.ownerDocument.activeElement);
    setFinding(false);
    setQuery("");
    setFound({ at: 0, total: 0 });
    clearFind(findKey);
    // The field goes from under the focus: back to what had it, else the bar's Find, else (a phone, from More) the name.
    if (hadFocus) {
      const back = findOpener;
      const el = sectionEl();
      queueMicrotask(() => ((back?.isConnected ? back : (el?.querySelector<HTMLElement>(".dlv-find-btn") ?? null)) ?? el?.querySelector<HTMLElement>(".dlv-title"))?.focus({ preventScroll: true }));
    }
    findOpener = null;
  };
  /** The bar's Find button: opens Find, or puts it away when it is open (the adapter's own bar, or the field). */
  const toggleFind = () => {
    const h = untrack(activeFindHandler);
    if (h) {
      if (untrack(finding)) closeFind();
      if (untrack(() => h.isOpen())) h.close();
      else h.open();
      return;
    }
    if (untrack(finding)) closeFind();
    else openFind();
  };
  /** `q`: the words just typed, given as they are (a signal read right after its write is still the last one). */
  const paint = (at: number, q: string = query()) => {
    if (!mainCanvasEl) return;
    const total = paintFind(mainCanvasEl, q, at, findKey);
    setFound({ at: total ? Math.min(at, total - 1) : 0, total });
  };
  const findStep = (dir: 1 | -1) => paint(stepMatch(found().at, found().total, dir));
  onCleanup(() => clearFind(findKey));
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && finding()) {
      e.preventDefault();
      closeFind();
    }
  };
  // ⌘F (Ctrl+F off a Mac) from anywhere this surface is the screen that finds (kit/findInDoc.ts): the focus in it, or
  // nowhere with it Expanded or over the rest. The press is always taken from the browser then, and a Mac's Ctrl+F is
  // left to the field it is pressed in.
  const onDocKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented || !isPlatformFindKey(e)) return;
    if (!ownsFindKey(sectionEl(), e.target, findable())) return;
    e.preventDefault();
    openFind();
  };
  if (typeof document !== "undefined") {
    document.addEventListener("keydown", onDocKey);
    onCleanup(() => document.removeEventListener("keydown", onDocKey));
  }

  // The bar's drag out (Wave N4): one per surface, let go with it.
  const fileDrag = useNativeFileDrag();
  const dragStaging = () => {
    const d = props.dragOut;
    return !!d && d.kind === "stage" && fileDrag.staging() === d.key;
  };
  const onMenu = (value: string) => {
    if (value === "close") void requestClose();
    else if (value === "notes") setNotesBy(!notesOpen());
    else if (value === "compare") void movePlacement("compare");
    else if (value === "panel" || value === "fullpage") void movePlacement(value);
    else if (value === "find") openFind();
    else if (value === "files") props.onOpenInFiles?.();
    else if (value === "thread") props.onOpenThread?.();
    else if (value === "start-thread") void sendAll("", null).catch(refuse);
    else if (value === "popout") popoutMenu.openDeliverable(props.deliverable.id, props.deliverable.project ?? null, props.deliverable.name);
    else if (value === "copy-path") props.onCopyPath?.();
    else if (value === "copy-link") props.onCopyLink?.();
    else if (value === "reveal") props.onReveal?.();
    else if (value === "open-default") props.onOpenDefault?.();
    else if (value === "pin-sidebar") props.onToggleSidebarPin?.(!props.sidebarPin?.pinned);
    else if (value.startsWith("sidebar:")) props.onSidebarAction?.(value.slice(8));
    else if (value === "upload") uploadInput?.click();
    else if (value === "latest") pickRevision(props.deliverable.head_revision);
    else if (value.startsWith("adapter:")) {
      const item = adapterMenu().find((x) => x.id === value.slice(8));
      item?.run();
    } else if (value === "download") {
      void downloadFile();
    } else if (value === "provider") {
      const p = provider();
      if (p?.url) window.open(p.url, "_blank", "noopener,noreferrer");
    }
  };
  const chromeCtx = () => ({ deliverable: props.deliverable, revision: props.revision, placement: props.placement, readOnly: readOnly() });
  const adapterMenu = createMemo(() => {
    try {
      return adapter().menu?.(chromeCtx()) ?? [];
    } catch {
      return [];
    }
  });
  /** The kind's own row under the bar (a spreadsheet's formula line), when its adapter has one. */
  const adapterRow = createMemo(() => adapter().row ?? null);
  /** Where the kind keeps its navigator (an outline at the body's start, sheets or pages at the foot). */
  const adapterNav = createMemo(() => {
    try {
      return adapter().nav?.(chromeCtx()) ?? null;
    } catch {
      return null;
    }
  });
  const adapterTools = createMemo(() => {
    try {
      return adapter().tools?.(chromeCtx()) ?? [];
    } catch {
      return [];
    }
  });
  // More's ways out (5.6): Open in Files not from Files; Open thread not from a thread; neither on Notice Focus's own
  // screen, whose head says each once, but both once the notice's file is Expanded, compared or full screen (11.5).
  const inNoticeHead = () => context() === "notice" && (props.placement === "panel" || props.placement === "inline");
  const offersFiles = () => !!props.onOpenInFiles && context() !== "files" && (!inNoticeHead() || !!props.filesInBar);
  const offersThread = () => !!props.onOpenThread && context() !== "thread" && !inNoticeHead();
  /**
   * Start thread in More: a file of no thread, outside an ask, a notice's head or a host's own foot (whose actions say
   * it), that is not archived. It sends what waits with it, as the tray's Start thread does (`sendAll`).
   */
  const offersStartThread = () => !offersThread() && !props.foot && props.foot !== false && (props.standalone || !targetThread()) && !!props.onStartThread && !props.deliverable.archived && context() !== "ask" && !inNoticeHead();
  /** Compare is offered: the file has something to compare, and a host that can show it. */
  const offersCompare = () => !!(props.canCompare || props.compare) && !!props.onPlacementChange;
  /** Compare in More: on a phone, whose bar has no button for it. */
  const offersCompareRow = () => props.placement === "mobile" && offersCompare();
  /** Dim paper in More: a web page (and a release's card) keeps its own ground, so nothing in its view dims. */
  const offersDim = () => props.theme === "dark" && adapter().kind !== "html";
  const besideWords = () => props.besideLabel ?? PLACEMENT_ACTIONS.panel;
  /** The name over `Rev N ▾`, which then takes a press anywhere on the two: its tip is the name, cut or not. */
  const overName = () => !!steps() && surfaceWidth() > 0 && surfaceWidth() < PHONE_FIND_MAX;
  /** Show beside in More: where the bar is too narrow for its icon. */
  const offersBesideRow = () => narrow() && chrome().right.includes("placement") && !!props.onPlacementChange && !!props.canShowBeside;
  /**
   * Open in new window (Wave N3): never on a phone, nor in its own pop-out, nor for a file the hub keeps no deliverable
   * of (a machine's file, an old page): a window has only the id to open it by.
   */
  const offersPopoutRow = () => HUB_DELIVERABLE.test(props.deliverable.id) && popoutMenu.offers(`deliverable:${props.deliverable.id}`);
  /** Notes in More, on every phone: its button gives way in the bar to Undo and Redo (deliverables.css). */
  const offersNotesRow = () => props.placement === "mobile" && offersNotes();
  const offersPinRow = () => !!props.sidebarPin && !!props.onToggleSidebarPin;
  const sidebarRows = () => (props.onSidebarAction ? (props.sidebarActions ?? []) : []);
  const offersCopyPath = () => !!props.onCopyPath && context() === "files";
  // More's three groups, each the very conditions its rows are drawn by: a rule stands only between two that have rows,
  // and with none at all there is no More (a row added to the menu is added here too: deliverables-uux-hosts.test.mjs).
  const moreHasKind = () => adapterMenu().length > 0;
  const moreHasFile = () =>
    offersNotesRow() ||
    offersDim() ||
    offersCompareRow() ||
    offersBesideRow() ||
    canFind() ||
    offersFiles() ||
    offersThread() ||
    offersStartThread() ||
    offersPopoutRow() ||
    offersUpload() ||
    offersPinRow() ||
    sidebarRows().length > 0;
  const moreHasOut = () => offersCopyPath() || !!props.onCopyLink || offersDownload() || !!props.onReveal || !!props.onOpenDefault || !!provider();
  const offersMore = () => chrome().right.includes("overflow") && (moreHasKind() || moreHasFile() || moreHasOut());

  // The bar's revision switcher (Version history): `Rev N ▾` opens every revision, the one in view checked, with a
  // way back to the latest from an older one and Compare at its foot. Its one list: More keeps none.
  // Compare keeps the pill as words: its sides are chosen in Compare itself, as More never offered revisions there.
  const revMenu = () => props.placement !== "compare" && revisionMenuOffered(props.revisions?.length ?? 0, !!props.onPickRevision);
  const revRows = createMemo(() => revisionRows(props.revisions ?? [], props.revision?.id, props.deliverable.head_revision));
  const headRecord = () => props.revisions?.find((r) => r.id === props.deliverable.head_revision);
  /** Viewing anything but the head, with the head in the list: Back to latest is offered. */
  const offBehind = () => !!headRecord() && !!props.revision && props.revision.id !== props.deliverable.head_revision;
  /** A row's whole words for its tip ("Rev 11, gave way to rev 14"). */
  const rowWords = (id: string) => {
    const r = props.revisions?.find((x) => x.id === id);
    return r ? revisionRowWords(r, props.deliverable.head_revision, props.revisions ?? []) : "";
  };
  function pickRevision(id: string | undefined) {
    const r = id ? props.revisions?.find((x) => x.id === id) : undefined;
    if (!r || r.id === props.revision?.id || r.state === "rejected" || r.state === "superseded") return;
    // The head, by its own row or Back to latest: the host drops `?rev=`, so the address is the file's own again.
    props.onPickRevision?.(r, r.id === props.deliverable.head_revision ? { latest: true } : undefined);
  }

  // One press from a proposal or an older revision to the editable head (Iter 1.6): `Edit Rev 3`, or `Latest, Rev 3`
  // where the head is only read here. Offered while the head's record is listed and a host can switch revisions.
  const headEditable = () => !props.readOnly && !props.deliverable.archived;
  const headWords = () => {
    const h = headRecord();
    if (!h) return "";
    return headEditable() ? t("deliverables.rev.edit", { n: String(h.seq) }) : t("deliverables.rev.toLatest", { n: String(h.seq) });
  };
  const offersHead = () => offBehind() && !!props.onPickRevision && props.placement !== "compare" && props.placement !== "inline";
  const toHead = () => pickRevision(props.deliverable.head_revision);
  /** A proposal is in view: its one compact strip under the bar decides it (Compare, Reject, Accept, Edit Rev H). */
  const proposalStrip = () => banner().show && !!banner().revision;
  /** Proposals wait while the head or an older committed revision is in view: an inline pill beside `Rev N ▾`, never a banner. */
  const waitingPill = () => banner().show && !banner().revision && props.placement !== "compare" && props.placement !== "inline";
  const pillCount = () => Math.max(1, props.proposedCount ?? 0);
  /** The newest proposal still waiting, when the list has it: the pill opens it directly. */
  const newestProposal = () => {
    let best: DeliverableRevisionRecord | undefined;
    for (const r of props.revisions ?? []) if (r.state === "proposed" && (!best || r.seq > best.seq)) best = r;
    return best;
  };
  /** Version history lists what waits: only then may a narrow phone's bar put the pill away (deliverables.css `[data-listed]`). */
  const pillListed = () => !!newestProposal() && revMenu();
  /** The bar's state word needs the member, or says how far an upload has come: it has the room before the pill (deliverables.css). */
  const wordFirst = () => uploading() !== null || saveState() === "conflict" || failed();
  /**
   * Where the pill may be folded into `Rev N ▾` (deliverables.css): a phone's bar, any with steps under 600px of surface,
   * and from there to 699px one whose state word has the room first.
   */
  const pillFolds = () => props.placement === "mobile" || (surfaceWidth() > 0 && (surfaceWidth() < 600 ? !!steps() : surfaceWidth() < 700 && wordFirst()));
  /** What `Rev N ▾` adds to its name there. */
  const waitingWords = () => (pillFolds() && waitingPill() && newestProposal() ? `${t("deliverables.list.join")}${pillCount() === 1 ? t("deliverables.rev.waitingOne") : t("deliverables.rev.waitingMany", { n: String(pillCount()) })}` : "");
  /**
   * What `Rev N ▾` says in place of its revision where the pill is folded into it: that a proposal waits, while the head is
   * in view (an older revision says which it is). Conflict, Save failed and an upload have the room first (deliverables.css).
   */
  const chipWaits = () => waitingPill() && pillListed() && !offBehind();
  const proposalWords = () => (pillCount() === 1 ? t("deliverables.rev.proposal") : t("deliverables.rev.proposals", { n: String(pillCount()) }));
  /** What the pill does: the newest proposal opened in place; else Compare, else the host's own review. */
  const pillAction = (): (() => void) | null => {
    const p = newestProposal();
    if (p && props.onPickRevision) return () => props.onPickRevision!(p);
    if (offersCompare()) return () => void movePlacement("compare");
    if (props.onReviewProposals) return () => props.onReviewProposals!();
    return null;
  };

  // ---------------------------------------------------------------------------------------------------- views

  const opening = () => (
    <div class="dlv-state" role="status" aria-label={t("deliverables.pr.opening")}>
      <span class="dlv-skel" />
      <span class="dlv-skel" />
      <span class="dlv-skel" />
      <span class="dlv-skel" />
      <span class="dlv-skel" />
    </div>
  );

  /** The live canvas: mounted once per `mounted().key`, whatever the placement or Compare does around it. */
  const mainCanvas = () => (
    <Loading fallback={opening()}>
      <For each={[mounted().key]}>
        {(key: string) => {
          const View = untrack(mounted).adapter.Component;
          // A mount that has been replaced (a held revision opened, a drop) never sets the new mount's word.
          const current = () => untrack(mounted).key === key;
          // The address as a memo: a refreshed revision for the same address (`mounted()` set anew) never wakes the
          // adapter's effects keyed on `props.fileUrl` (`#38144`, `engineering/solid-2-ui-hazards` §1).
          const mountedFileUrl = createMemo(() => mounted().fileUrl);
          return (
            <View
              deliverable={props.deliverable}
              revision={mounted().revision}
              fileUrl={mountedFileUrl()}
              placement={props.placement}
              theme={props.theme}
              dimPaper={dim()}
              readOnly={readOnly()}
              notes={surfaceNotes()}
              selectedNoteId={selectedNote()}
              activeSelection={compareMark() ?? selection()}
              notesOpen={annotating()}
              onSelectAnchor={(s: DeliverableSelector | null) => setSelection(s)}
              onNoteSelect={(id: string | null) => {
                setSelectedNote(id);
                if (id) setNotesBy(true);
              }}
              onSaveStateChange={(state: SaveState, detail?: SaveStateDetail) => {
                if (!current()) return;
                takeSave(state, detail);
              }}
              onOutlineChange={(items: readonly OutlineItem[]) => setOutline(items)}
              compareWith={comparing()}
              compareView={offersSlider() ? compareView() : undefined}
              onCompareViewLost={() => setSliderLost(untrack(comparing)?.fileUrl ?? null)}
              onCompareChanges={(c: readonly CompareChange[] | null) => {
                if (current()) setAdapterChanges(c);
              }}
            />
          );
        }}
      </For>
    </Loading>
  );

  /**
   * What Compare's other side borrows: the surface's host, but never its re-mint or its Download, which mint the
   * revision in view and not this one (`#15123` P2-R1). An address of this side that ran out shows its notice. Nor the
   * bar: the one bar holds the tools of the side in view (`noTools`), never a second copy of them for the side beside
   * it (a second "what can be edited" disclosure stood there, squeezing the name).
   */
  const beforeHost = Object.create(host, { remintFileUrl: { value: undefined, enumerable: true }, download: { value: undefined, enumerable: true }, noTools: { value: true, enumerable: true }, registerFind: { value: undefined, enumerable: true }, findBarMount: { value: undefined, enumerable: true }, findFootMount: { value: undefined, enumerable: true }, expand: { value: undefined, enumerable: true } }) as DeliverableHost;
  /**
   * The other side of Compare: read-only, no notes, no editing; mounted only while comparing. Given as an accessor and
   * keyed, as the main side is, on its revision's id: a record read again (a fresh `compare` object, the same revision)
   * keeps the mounted view, another revision mounts anew, and a new address for the same one flows into the view.
   * The view's props below compile to getters that read `before`, `<Show>`'s accessor, each time they are read: read
   * them synchronously, never after a timer or an await, as the accessor throws once its `<Show>` has unmounted.
   */
  const beforeCanvas = (before: () => { revision: DeliverableRevisionRecord; fileUrl: string }) => (
    <Loading fallback={opening()}>
      <For each={[mountKey(adapter().id, props.deliverable.id, before().revision.id)]}>
        {() => {
          const View = untrack(adapter).Component;
          // As the main side's: a fresh `compare` object with the same address never wakes the view's address effects.
          const beforeFileUrl = createMemo(() => before().fileUrl);
          return (
            <DeliverableHostContext value={beforeHost}>
              <View
                deliverable={props.deliverable}
                revision={before().revision}
                fileUrl={beforeFileUrl()}
                placement={props.placement}
                theme={props.theme}
                dimPaper={dim()}
                readOnly={true}
                notes={[]}
                selectedNoteId={null}
                // A sheet's changed cells stand at the same place on both sides: marked here too, so the old figure and
                // the new are read across. Anything else may not be on this side at all.
                activeSelection={compareMark()?.kind === "cells" ? compareMark() : null}
                notesOpen={false}
                onSelectAnchor={() => {}}
                onNoteSelect={() => {}}
                onSaveStateChange={() => {}}
              />
            </DeliverableHostContext>
          );
        }}
      </For>
    </Loading>
  );

  const comparing = () => (props.placement === "compare" ? (props.compare ?? null) : null);
  /** The other side's address that could not be drawn over this one: side by side until it has another. */
  const [sliderLost, setSliderLost] = createSignal<string | null>(null, { ownedWrite: true });
  /**
   * Two pictures the browser draws from their own addresses lie over each other in one frame. Never an SVG, which is
   * drawn from its bytes, nor a picture held as a range read (`localRangeOf`), which has no address an `<img>` loads.
   */
  const offersSlider = () => {
    const other = comparing();
    if (!other || !hasFeature("deliverable_image_compare_slider") || adapter().id !== "builtin.image") return false;
    if (imagePlan(deliverableExt(props.deliverable), props.deliverable.media_type).via !== "url") return false;
    return other.fileUrl !== sliderLost() && !localRangeOf(other.fileUrl) && !localRangeOf(props.fileUrl);
  };
  const compareView = (): CompareLayout => (offersSlider() ? (layoutPicked() ?? (compareLayout(surfaceWidth() || COMPARE_SIDE_BY_SIDE_MIN) === "side" ? "side" : "slider")) : "side");
  /**
   * The main side's own diff against the other (Office's "What changed"), let go whenever either side changes, and the
   * stepper back at the first change.
   */
  const [adapterChanges, setAdapterChanges] = createSignal<readonly CompareChange[] | null>(null, { ownedWrite: true });
  // Both sides as words: a memo, so a record read again (a new `compare` object, the same revisions) never lets go of
  // the changes or moves the stepper back.
  const comparedViews = createMemo(() => `${mounted().key}|${comparing()?.revision.id ?? ""}`);
  createEffect(
    comparedViews,
    () => {
      setAdapterChanges(null);
      setStep(0);
    },
    { defer: true },
  );
  const changes = createMemo(() => reconcileCompareChanges(compareChanges(props.revision), adapterChanges(), comparing()?.revision ?? null, props.revision));
  const author = (a: Actor) => props.authorName?.(a) ?? "";

  /**
   * The Notes sheet under a finger, by the kit's own drag (`kit/sheetDrag.ts`), as every sheet from the foot is: it
   * follows the finger and, let go past the kit's threshold, goes from whole to half and from half away; pulled up by
   * its grab it grows to whole, and held by its grab it goes both ways under the one finger. Only as a sheet over the
   * foot (under 720px of surface): a rail beside the file is never dragged. A press on the grab still steps it between
   * half and whole, which is the keyboard's way and a mouse's too (the kit's drag is a finger's).
   */
  const [sheetEl, setSheetEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  /** Notes drawn as its panel (a rail beside the file, or a sheet over its foot): never in a thread's card, never in Compare. */
  const notesShown = () => notesOpen() && offersNotes() && props.placement !== "inline" && props.placement !== "compare";
  /** The two heights the sheet may stand at, as its CSS has them (`--dlv-sheet-half`, `--dlv-sheet-top`). */
  const sheetHeights = (el: HTMLElement) => {
    const all = (el.offsetParent ?? el.parentElement)?.getBoundingClientRect().height ?? 0;
    const css = getComputedStyle(el);
    const part = Number.parseFloat(css.getPropertyValue("--dlv-sheet-half"));
    const top = Number.parseFloat(css.getPropertyValue("--dlv-sheet-top"));
    return { half: (all * (Number.isFinite(part) ? part : 56)) / 100, whole: all - (Number.isFinite(top) ? top : 8) };
  };
  /**
   * A phone's sheet held whole by the keys while a note of its own is written, whatever height it was stepped to
   * (deliverables.css, `html[data-u-kb] .dlv[data-placement=mobile] .dlv-notes:focus-within`).
   */
  const heldWhole = (el: HTMLElement) => props.placement === "mobile" && document.documentElement.hasAttribute("data-u-kb") && el.matches(":focus-within");
  /**
   * When a finger last let go of the sheet it had dragged (`stepSheet`: the press that may follow that touch), on both
   * clocks (`isPostDragPress`): as the browser stamped the lift, and as the page got to it. Never dragged: never.
   */
  let draggedAt: DragLiftClock = { stamp: Number.NEGATIVE_INFINITY, seen: Number.NEGATIVE_INFINITY };
  // The panel drawn, a memo: an effect runs again whenever what it reads was read again, the same panel or not, and a
  // record read again mid-drag (a note come in, a new address) took the sheet from under the finger that held it.
  const drawnSheet = createMemo(() => (notesShown() ? sheetEl() : null));
  createEffect(
    drawnSheet,
    (el) => {
      if (!el) {
        // Put away (Hide, its button, pulled away, the width's own default) or not drawn (Compare): nothing is kept of
        // the panel that was, and it comes back at half, as a sheet from the foot does. Whole is where a pull or a
        // press takes it. (Drawn again whole, it would rise with the file already cut for a sheet not yet there.)
        setSheetEl(null);
        setDetent("half");
        return;
      }
      const letGo = (e: Event) => {
        if (!el.hasAttribute("data-settled")) return;
        const seen = performance.now();
        draggedAt = { stamp: eventStamp(e, seen), seen };
      };
      el.addEventListener("touchend", letGo, { passive: true });
      el.addEventListener("touchcancel", letGo, { passive: true });
      const isSheet = () => getComputedStyle(el).position === "absolute";
      const stop = sheetDrag(el, {
        onDismiss: () => setNotesBy(false),
        canDismiss: isSheet,
        standing: isSheet,
        scrim: () => null,
        // Its room from where it rests, never from its height now (surfaceModel.ts `sheetStops`): taken while a press
        // eases it or a short lift springs back, it is measured mid-way, and the drag then ends that motion.
        stops: () => {
          const h = sheetHeights(el);
          return sheetStops(untrack(detent) === "full" || heldWhole(el) ? "whole" : "half", h.half, h.whole);
        },
        onStop: (to) => {
          // Held whole by the keys alone (a phone's note being written): its field lets go of them, and it is at half.
          // A sheet whole by its own height (a tablet's, keys or none) keeps its field: it is half without that.
          const at = document.activeElement;
          if (to === "shorter" && heldWhole(el) && at instanceof HTMLElement) at.blur();
          setDetent(to === "taller" ? "full" : "half");
          // At its new height before the drag lets go of it.
          flush();
        },
      });
      return () => {
        el.removeEventListener("touchend", letGo);
        el.removeEventListener("touchcancel", letGo);
        stop();
      };
    },
  );
  /**
   * The sheet on its way to whole by a press on its grab. The file under it is cut for the gap a whole sheet leaves
   * (deliverables.css) only once the sheet is there, never while its top edge is still on its way over the file's tools.
   */
  const [rising, setRising] = createSignal(false, { ownedWrite: true });
  let rise = 0;
  const stepSheet = (e: MouseEvent) => {
    const el = sheetEl();
    // The press that ends a drag is the drag's own: the sheet is still the finger's then (`data-settled`). With less
    // motion asked for the drag lets go of it at once, before a browser's press is sent: there the press is the drag's
    // for as long as the kit holds a sheet where motion is welcome (`BACK_MS`). Never longer, and nowhere else: a
    // press of its own right after a drag steps the sheet. Within it on either clock (`isPostDragPress`): as the browser
    // stamped the lift and the press (Chrome stamps that press with the touch's own time, so a page held up after the
    // lift changes nothing), or as the page got to each (WebKit stamps it with the time it makes it, so a page held up
    // before it got to the lift pushes the press's stamp out, never the time between the two as they were handled).
    const now = performance.now();
    const still = lessMotion();
    if (el?.hasAttribute("data-settled") || (still && isPostDragPress(draggedAt, { stamp: eventStamp(e, now), seen: now }, BACK_MS))) return;
    const whole = detent() === "half";
    const mine = ++rise;
    setRising(whole);
    setDetent(whole ? "full" : "half");
    if (!whole) return;
    // It is there once its own easing has run (or was cut short: a finger took it, Notes was put away), and at once
    // where none runs: less motion asked for, or a note being written (a field of its own in focus). With the keys up and
    // the focus outside Notes it still eases, over the keys' own --u-move (deliverables.css, the sheet's transitions).
    flush();
    const moves = (el?.getAnimations?.() ?? []).filter((a) => (a as Partial<CSSTransition>).transitionProperty === "height" && a.playState === "running");
    void Promise.allSettled(moves.map((a) => a.finished)).then(() => {
      if (mine !== rise) return;
      setRising(false);
      flush();
    });
  };
  const notesPanel = () => (
    <aside class="dlv-notes" aria-label={t("deliverables.note.notes")} data-detent={detent()} data-rising={rising() ? "" : undefined} ref={(el) => setSheetEl(el)}>
      <button type="button" class="dlv-sheet-handle" aria-label={detent() === "half" ? t("deliverables.bar.expandNotes") : t("deliverables.bar.shrinkNotes")} onClick={stepSheet} />
      <NotesOverlay
        notes={shown()}
        allNotes={live()}
        drafts={parts().drafts}
        replies={replies()}
        spokenReplies={spoken()}
        reopenReplies={reopenReplies(replyKey())}
        revisionSeq={(id) => props.revisions?.find((r) => r.id === id)?.seq ?? (id === props.revision?.id ? props.revision?.seq : undefined)}
        replyAttached={replyAttached()}
        openCount={parts().open.length}
        resolvedCount={parts().resolved.length}
        numbers={numbers()}
        labels={labels()}
        filter={filter()}
        onFilter={setFilter}
        selectedNoteId={selectedNote()}
        onSelect={setSelectedNote}
        onStatus={notesWritable() ? setStatus : undefined}
        onReply={notesWritable() ? queueReply : undefined}
        authorName={props.authorName}
        viewingRevision={mounted().revision?.id}
        viewingSeq={mounted().revision?.seq}
        selection={selection()}
        onClearSelection={() => setSelection(null)}
        hint={notesHint(notesHintKind(adapter().kind, officeKind()), coarsePointer())}
        edits={offeredEdits()}
        onDismissEdits={props.onEditsReturned && notesWritable() ? dismissEdits : undefined}
        compact={props.placement === "mobile"}
        writable={notesCanWrite()}
        onAdd={addNote}
        onEdit={editDraft}
        onDiscard={discard}
        renamed={renamed()}
        onHide={() => setNotesBy(false)}
        spokenFrom={spokenFrom()}
        deliverableId={props.deliverable.id}
        attachmentsEnabled={attachable()}
      />
    </aside>
  );

  /**
   * What waits goes back to the thread the notice came from (Notice Focus with a thread): the tray's one send, beside
   * the notice's own actions wherever its foot is drawn. A notice from no thread keeps Start thread alone.
   */
  const sendsBack = () => context() === "notice" && !!targetThread() && !props.standalone && notesWritable();
  /**
   * A file an ask pins: the ask's own Approve / Request changes decide it, so the proposal banner offers Review alone,
   * never a second Accept / Reject / Keep mine / Ask again beside them.
   */
  const askDecides = () => context() === "ask" && !!props.pinned;
  // Compare's stepper always on a change there is: the list shrank (a change set read again), its last.
  createEffect(
    () => changes().length,
    (n) => {
      if (untrack(step) >= n) setStep(Math.max(0, n - 1));
    },
  );
  /**
   * The change the stepper is on, while comparing: the main side brings it into view and marks it (`compareMark.ts`).
   * Equal by value: a re-read (`REREAD_MS`) that builds the same change anew hands the adapters the same one, so the
   * view is never pulled back to it while the person reads elsewhere (P2-3).
   */
  const compareMark = createMemo(
    (): DeliverableSelector | null => {
      if (props.placement !== "compare") return null;
      const list = changes();
      return list.length ? (list[Math.min(step(), list.length - 1)]?.selector ?? null) : null;
    },
    { equals: (a, b) => a === b || JSON.stringify(a) === JSON.stringify(b) },
  );
  /**
   * Why the tray's last send was refused (Wave E2): kept here, not in the tray, which folds away at once as what it sent
   * is drawn as sent and is drawn anew when a refusal brings it all back. Cleared by the next send, by Dismiss, and once
   * nothing waits any more: what is written after that was never refused.
   */
  const [trayRefusal, setTrayRefusal] = createSignal("", { ownedWrite: true });
  createEffect(
    () => !!summary(),
    (waits) => void (!waits && setTrayRefusal("")),
    { defer: true },
  );
  const sendTray = async () => {
    setTrayRefusal("");
    try {
      await sendAll("", null);
    } catch (e) {
      setTrayRefusal(e instanceof Error ? e.message : String(e));
    }
  };
  /** The tray (7.1): what waits, and its one send where there is one. */
  const tray = () => (
    <PendingTray
      summary={summary()}
      sendWord={sendUpdatesWord(!!props.standalone || !targetThread())}
      // In an ask its answers carry what waits; in a notice from no thread, Start thread (7.1): no Send of its own.
      // A picture's replies go with the Markdown deliverable it is in (`replyKey`): its own Send is there, not here.
      readOnly={!notesWritable() || delegatedReplies() || context() === "ask" || (context() === "notice" && !sendsBack())}
      onSend={sendTray}
      error={trayRefusal()}
      onDismissError={() => setTrayRefusal("")}
      onOpen={() => {
        setFilter("open");
        setNotesBy(true);
      }}
    />
  );

  /**
   * The foot (7): the host's own (an ask's answers, a notice's actions), Compare's decision, or the tray. No field of its
   * own (the owner's call, `#38561`): what the member says about a file is a note, and the tray sends notes and edits in
   * one go; with nothing waiting there is no foot at all, and the canvas has the height. A file with no thread starts one
   * from More (Start thread).
   */
  const footView = () => {
    // Read once: a host's foot may be made fresh on each read (Notice Focus's actions), and one made twice would mount
    // a hidden copy beside the one drawn.
    const foot = props.foot;
    if (foot === false) return null;
    if (foot)
      return (
        <div class={["dlv-foot dlv-host-foot", { "has-tray": sendsBack() && !!summary() }]}>
          {/* A notice's file Expanded: its tray's send beside Dismiss and Start new thread, never hidden by them. */}
          <Show when={sendsBack() && summary()}>{tray()}</Show>
          {foot}
        </div>
      );
    if (props.placement === "inline") return null;
    if (props.placement === "compare")
      return (
        <CompareDecision
          model={banner()}
          busy={deciding()}
          onAccept={props.sendCommand ? () => void decide("accept") : undefined}
          onReject={props.sendCommand ? () => void decide("reject") : undefined}
          onKeepMine={props.sendCommand ? () => void keepMine() : undefined}
          onAskAgain={props.sendCommand ? (l) => void askAgain(l) : undefined}
          askedAgain={askedAgain()}
        />
      );
    // The host's foot holds the send (a phone's Notice Focus): one Send, there, in view at once.
    const mount = props.trayMount;
    if (mount && sendsBack())
      return (
        <Show when={summary()}>
          <Portal mount={mount}>{tray()}</Portal>
        </Show>
      );
    return (
      <Show when={summary()}>
        <div class="dlv-foot">{tray()}</div>
      </Show>
    );
  };

  const findField = () => (
    <input
      ref={(el) => (findInput = el)}
      class="dlv-input dlv-find-input"
      aria-label={t("deliverables.bar.find")}
      placeholder={t("deliverables.bar.find")}
      enterkeyhint="search"
      autocorrect="off"
      spellcheck="false"
      value={query()}
      onInput={(e) => {
        const next = e.currentTarget.value;
        setQuery(next);
        paint(0, next);
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          closeFind();
        } else if (e.key === "Enter" && e.shiftKey) {
          e.preventDefault();
          findStep(-1);
        }
      }}
    />
  );
  const findSaid = () => (
    <span class="dlv-tool-word dlv-readout" role="status" aria-live="polite">
      {findCount(found().at, found().total, query())}
    </span>
  );
  const findSteps = () => (
    <>
      <IconTool icon="i-upc" label={t("deliverables.bar.previousMatch")} disabled={found().total < 1} onClick={() => findStep(-1)} />
      <IconTool icon="i-down" label={t("deliverables.bar.nextMatch")} disabled={found().total < 1} onClick={() => findStep(1)} />
    </>
  );
  const findShut = () => <IconTool icon="i-x" label={t("deliverables.bar.closeFind")} onClick={closeFind} />;
  const onFindSubmit = (e: Event) => {
    e.preventDefault();
    findStep(1);
  };
  /** Find in file's one field (5.8): in the bar's middle slot, or the tool row under 880px of surface. A phone's, and a short surface's, is `findBar`. */
  const findForm = () => (
    <form class="dlv-find" role="search" onSubmit={onFindSubmit}>
      {findField()}
      {findSaid()}
      {findSteps()}
      {findShut()}
    </form>
  );
  /**
   * The same field where it stands in the bar's own element: the whole bar of a short, wide surface, laid out as an Office
   * file's is there (MobileFind.tsx), or a phone's line under its bar (`.dlv-find-row`). One form for both, so a phone
   * turned with Find open keeps the very field the keys are in: only its ✕ moves, first in a bar and last in a row.
   */
  const findBar = () => (
    <form class="dlv-find" role="search" onSubmit={onFindSubmit}>
      <Show when={barFind()}>{findShut()}</Show>
      <label class={barFind() ? "dlv-find-well" : "dlv-find-line"}>
        {findField()}
        {findSaid()}
      </label>
      {findSteps()}
      <Show when={!barFind()}>{findShut()}</Show>
    </form>
  );
  /** The adapter's own tools given as data (17.3). */
  const toolButtons = () => (
    <div class="dlv-tools">
      <For each={adapterTools()}>
        {(t) => (
          <Show
            when={t.icon}
            fallback={
              <button type="button" class="dlv-tool" aria-pressed={t.pressed === undefined ? undefined : t.pressed ? "true" : "false"} disabled={t.disabled} onClick={() => t.run()}>
                {t.label}
              </button>
            }
          >
            {(icon) => <IconTool icon={icon()} label={t.label} pressed={t.pressed} disabled={t.disabled} onClick={() => t.run()} />}
          </Show>
        )}
      </For>
    </div>
  );

  // A phone's sheet covers the window: a turn it is drawn in is let go of its containment meanwhile, or the turn would
  // be the box it is placed in (app.css `[data-whole]`).
  createEffect(
    () => (props.placement === "mobile" ? sectionEl() : null),
    (el) => {
      const turn = el?.closest(".msgs>[data-k]");
      if (!turn) return;
      turn.setAttribute("data-whole", "");
      return () => turn.removeAttribute("data-whole");
    },
  );

  return (
    <DeliverableHostContext value={host}>
      <section
        class="dlv"
        ref={(el) => setSectionEl(el)}
        data-placement={props.placement}
        data-context={context()}
        data-theme={props.theme}
        data-paper={dim() ? "dim" : "white"}
        data-adapter={adapter().id}
        data-notes={notesShown() ? "open" : "closed"}
        data-outline={outline().length}
        data-archived={props.deliverable.archived ? "" : undefined}
        data-nav={adapterNav()?.at}
        data-narrow={narrow() ? "" : undefined}
        data-short-wide={shortWide() ? "true" : undefined}
        data-sheet={notesShown() ? detent() : undefined}
        aria-label={props.deliverable.name}
        data-find-host=""
        data-find-active={findable() ? undefined : "false"}
        onKeyDown={onKey}
      >
        <Show when={chrome().bar}>
          {/* `data-steps`: under 600px of surface the name stands over the revision and the count, where there is either (deliverables.css). */}
          <header class="dlv-bar" data-steps={steps() ? (revisionLabel(props.revision, props.deliverable, props.latestSeq) || placeAmong(steps()) ? "2" : "1") : undefined}>
            <div class="dlv-bar-slot" data-slot="left">
              {/* Expanded only: the app's sidebar, folded for focus while the file is Expanded, one press away. */}
              <Show when={props.appSidebar && props.placement !== "mobile" && props.placement !== "panel" && props.placement !== "inline"}>
                <button
                  type="button"
                  class="dlv-icon-btn dlv-sb-toggle"
                  aria-label={t("deliverables.bar.sidebar")}
                  title={t("deliverables.bar.sidebar")}
                  aria-pressed={props.appSidebar!.open ? "true" : "false"}
                  aria-keyshortcuts={"Meta+\\ Control+\\"}
                  onClick={() => props.appSidebar!.onToggle()}
                >
                  <Ic i="i-sidebar" />
                </button>
              </Show>
              <FileLead
                onClose={chrome().left.includes("close") && props.onClose ? () => void requestClose() : undefined}
                closeLabel={props.closeLabel}
                siblings={steps()}
                onStep={(dir, by) => void stepFile(dir, by)}
              />
              {/* The file itself, dragged out into Finder, Mail or the desktop (the desktop app, a mouse; Wave N4). Not a
                  stop for the keyboard or a reader: Download and Show in… in More say the same. */}
              <Show when={fileDrag.available && props.dragOut && !release() && props.placement !== "inline" && props.placement !== "mobile"}>
                <span
                  class="dlv-drag-handle"
                  aria-hidden="true"
                  title={dragStaging() ? t("deliverables.bar.preparingFile") : t("deliverables.bar.dragFileOut")}
                  data-staging={dragStaging() ? "true" : undefined}
                  ref={(el) => fileDrag.bind(el, () => props.dragOut)}
                >
                  <Ic i="i-grip" />
                </span>
              </Show>
              {/* A name too long for the bar gives up its stem's end, never its kind: the extension stays whole. Its own
                  direction is the name's (`dir="auto"`), so `Storefront.png` reads so in a right-to-left app and an
                  Arabic name keeps its own order: its stem and its extension are laid in the name's direction. */}
              <h2 class="dlv-title" dir="auto" title={props.deliverable.name} tabindex={-1}>
                <span class="dlv-title-stem">{title().stem}</span>
                <Show when={title().ext}>
                  <span class="dlv-title-ext">{title().ext}</span>
                </Show>
              </h2>
              {/* The provider's product, said once: in its row when there is one, else here. */}
              <Show when={props.providerBadge && !props.providerBar}>
                <span class="dlv-prov-badge">{props.providerBadge}</span>
              </Show>
              <Show when={chrome().left.includes("revision") && revisionLabel(props.revision, props.deliverable, props.latestSeq)}>
                {(words) => (
                  // `data-more`: more than `Rev N`, for the narrow bar's rule. Never read from the title, which a hover blanks.
                  <Show when={revMenu()} fallback={<span class="dlv-rev" data-more={revisionPlain(props.revision, props.deliverable) ? undefined : ""} title={words()}>{words()}</span>}>
                    {/* Version history, one press away: every revision, the one in view checked, the latest and Compare at its foot. */}
                    <Menu onAction={(v: string) => onMenu(v)}>
                      <MenuTrigger class="dlv-rev dlv-rev-btn" data-more={revisionPlain(props.revision, props.deliverable) ? undefined : ""} aria-label={t("deliverables.rev.historyOf", { words: words(), waiting: waitingWords() })} title={overName() ? props.deliverable.name : words()} data-waits={chipWaits() ? "" : undefined}>
                        <span class="dlv-rev-word">{revisionChip(props.revision, props.deliverable, props.latestSeq)}</span>
                        {/* Drawn in its place on a narrow bar with steps alone (deliverables.css). */}
                        <Show when={chipWaits()}>
                          <span class="dlv-rev-waits">{proposalWords()}</span>
                        </Show>
                        <Ic i="i-down" />
                      </MenuTrigger>
                      <MenuContent class="pop upop dlv-menu dlv-rev-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.rev.history")}>
                        <MenuRadioGroup value={props.revision?.id ?? ""} onValueChange={(id: string) => pickRevision(id)}>
                          {/* Keyed by id: a read again (every 15 s) keeps each row's node, so the one with the focus keeps it. */}
                          <For each={revRows()} keyed={(r) => r.id}>
                            {(r) => (
                              <MenuRadioItem class="mi dlv-rev-row" value={r().id} label={r().label} title={rowWords(r().id)} disabled={!r().pickable} closeOnSelect>
                                <MenuItemIndicator class="dlv-rev-check" keepMounted>
                                  <Ic i="i-check" />
                                </MenuItemIndicator>
                                <span class="dlv-rev-seq">{r().label}</span>
                                <Show when={r().badge}>
                                  <span class="dlv-rev-tag">{r().badge}</span>
                                </Show>
                                <span class="dlv-rev-meta">
                                  <Show when={author(r().actor)}>
                                    <span class="dlv-rev-who">{author(r().actor)}</span>
                                  </Show>
                                  <span class="dlv-rev-at" title={new Date(r().at).toLocaleString(localeNow() === "en" ? undefined : localeNow())}>
                                    {ago(r().at)}
                                  </span>
                                </span>
                                <Show when={r().what}>
                                  <span class="dlv-rev-what">{r().what}</span>
                                </Show>
                              </MenuRadioItem>
                            )}
                          </For>
                        </MenuRadioGroup>
                        <Show when={offBehind() || (offersCompare() && props.placement !== "compare")}>
                          <MenuSeparator />
                        </Show>
                        <Show when={offBehind()}>
                          <MenuItem class="mi dlv-rev-row dlv-rev-back" value="latest">
                            <Ic i="i-back" />
                            <span class="dlv-rev-seq">{t("deliverables.bar.backToLatest")}</span>
                            <span class="dlv-rev-meta">
                              <span class="dlv-rev-at">{t("deliverables.rev.is", { n: String(headRecord()!.seq) })}</span>
                            </span>
                          </MenuItem>
                        </Show>
                        <Show when={offersCompare() && props.placement !== "compare"}>
                          <MenuItem class="mi dlv-rev-row" value="compare">
                            <Ic i="i-swap" />
                            <span class="dlv-rev-seq">{t("deliverables.bar.compareRevisions")}</span>
                          </MenuItem>
                        </Show>
                      </MenuContent>
                    </Menu>
                  </Show>
                )}
              </Show>
              <FileCount siblings={steps()} class="dlv-at" />
              {/* A signature under way or done (NI-W6): its envelope's state pill, right after the revision. */}
              {props.signature}
              {/* Proposals wait (the head or an older revision in view): one compact pill beside `Rev N ▾`, never a banner. */}
              <Show when={waitingPill()}>
                <Show
                  when={pillAction()}
                  fallback={
                    <span class="dlv-proposal-pill is-static" role="status" data-listed={pillListed() ? "" : undefined}>
                      <span class="dlv-pill-plate">{proposalWords()}</span>
                    </span>
                  }
                >
                  {(act) => (
                    <button type="button" class="dlv-proposal-pill" aria-label={pillCount() === 1 ? t("deliverables.bar.reviewProposal") : t("deliverables.bar.reviewMany", { n: String(pillCount()) })} data-listed={pillListed() ? "" : undefined} onClick={() => act()()}>
                      <span class="dlv-pill-plate">
                        {t("deliverables.bar.review")}
                        <span class="dlv-pill-word">{` ${pillCount() === 1 ? t("deliverables.rev.oneProposal") : t("deliverables.rev.proposals", { n: String(pillCount()) })}`}</span>
                      </span>
                    </button>
                  )}
                </Show>
              </Show>
              {/* An older committed revision in view: the editable head one press away, never only inside `Rev N ▾`. */}
              <Show when={offersHead() && !proposalStrip() && headWords()}>
                <button type="button" class="dlv-btn dlv-head-btn" aria-label={headWords()} title={headWords()} onClick={toHead}>
                  <Ic i={headEditable() ? "i-edit" : "i-back"} />
                  <span class="dlv-head-word">{headWords()}</span>
                </button>
              </Show>
              <span class={["dlv-save", stateClass(saveState(), failed()), uploading() !== null && "is-uploading"]} role="status" aria-live="polite" title={save()?.detail?.message}>
                {uploading() !== null ? t("deliverables.bar.uploading", { n: String(Math.round(uploading()! * 100)) }) : word()}
              </span>
            </div>

            <div class="dlv-bar-slot" data-slot="center" role="toolbar" aria-label={t("deliverables.bar.tools")} ref={(el) => setCenterEl(el)}>
              <Show when={!narrow()}>
                <Show when={finding() && !barFind()}>{findForm()}</Show>
                <Show when={!finding() && adapterTools().length > 0}>{toolButtons()}</Show>
                <Show when={props.placement === "compare" && !finding()}>
                  <Show when={offersSlider()} fallback={<CompareStepper changes={changes()} at={step()} onStep={setStep} />}>
                    {/* Where one side shows at a time, the row's own control has the slider beside the two revisions. */}
                    <Show when={compareLayout(surfaceWidth()) === "side"}>
                      <CompareLayoutPick value={compareView()} onPick={setLayoutPicked} />
                    </Show>
                  </Show>
                </Show>
              </Show>
            </div>

            <div class="dlv-bar-slot" data-slot="right">
              {/* A phone's bar: the file's Undo and Redo stand here while there is a step to walk (`host.navMount`). */}
              <Show when={props.placement === "mobile"}>
                <span class="dlv-nav-tools" ref={(el) => setNavEl(el)} />
              </Show>
              {/* Find and Download stand in the bar only where it has the room (Expanded, from 880px of surface); More keeps both everywhere. */}
              <Show when={chrome().right.includes("find") && findInBar() && !narrow()}>
                <button type="button" class="dlv-icon-btn dlv-find-btn" aria-label={t("deliverables.bar.findInFile")} title={t("deliverables.bar.findInFile")} aria-pressed={findActive() ? "true" : "false"} onClick={toggleFind}>
                  <Ic i="i-search" />
                </button>
              </Show>
              <Show when={downloadInBar()}>
                <button type="button" class="dlv-icon-btn dlv-download-btn" aria-label={t("deliverables.download")} title={t("deliverables.download")} aria-disabled={props.downloading ? "true" : undefined} onClick={() => void downloadFile()}>
                  <Ic i="i-dl" />
                </button>
              </Show>
              <Show when={chrome().right.includes("compare") && offersCompare() && !(proposalStrip() && props.placement !== "compare")}>
                {/* Compare keeps its word where there is room: no glyph says "two revisions side by side" by itself. */}
                <Toggle class="dlv-btn dlv-compare-btn" title={t("deliverables.bar.compare")} aria-label={t("deliverables.bar.compare")} pressed={props.placement === "compare"} onPressedChange={(on: boolean) => void movePlacement(on ? "compare" : "fullpage")}>
                  <Ic i="i-swap" />
                  <span class="dlv-compare-word">{t("deliverables.bar.compare")}</span>
                </Toggle>
              </Show>
              <Show when={chrome().right.includes("notes") && offersNotes()}>
                {/* The icon, and beside it how many notes there are once there are some: its tip and its label say Notes. */}
                {/* A selection made while Notes is closed lifts the button a tone: pressing it opens the field on that place. */}
                <Toggle
                  class="dlv-btn dlv-notes-btn"
                  pressed={notesOpen()}
                  data-count={String(notesCount())}
                  data-anchored={anchoredAway() ? "" : undefined}
                  title={t("deliverables.note.notes")}
                  aria-label={t("deliverables.note.count", { count: String(notesCount()), on: anchoredAway() ? t("deliverables.note.on", { place: anchorWords(selection()) }) : "" })}
                  onPressedChange={(on: boolean) => setNotesBy(on)}
                >
                  <span class="dlv-notes-i">
                    <Ic i="i-note" />
                  </span>
                  <Show when={notesCount() > 0}>
                    <span class="dlv-notes-n">{notesCount()}</span>
                  </Show>
                </Toggle>
              </Show>
              <Show when={chrome().right.includes("expand") && props.onPlacementChange}>
                <button type="button" class="dlv-icon-btn dlv-expand" aria-label={PLACEMENT_ACTIONS.fullpage} title={PLACEMENT_ACTIONS.fullpage} onClick={() => void movePlacement("fullpage")}>
                  <Ic i="i-full" />
                </button>
              </Show>
              <Show when={chrome().right.includes("placement") && props.onPlacementChange && props.canShowBeside && !narrow()}>
                <button type="button" class="dlv-icon-btn dlv-beside" aria-label={besideWords()} title={besideWords()} onClick={() => void movePlacement("panel")}>
                  <Ic i="i-beside" />
                </button>
              </Show>
              <Show when={offersMore()}>
                <Menu onAction={(v: string) => onMenu(v)}>
                  <MenuTrigger class="dlv-icon-btn" data-does="more" aria-label={t("deliverables.more")} title={t("deliverables.more")}>
                    <Ic i="i-more" />
                  </MenuTrigger>
                  <MenuContent class="pop upop dlv-menu" side="bottom" align="end" sideOffset={4} collisionPadding={8} aria-label={props.placement === "mobile" ? props.deliverable.name : t("deliverables.more")}>
                    <For each={adapterMenu()}>
                      {(item) => (
                        <MenuItem class="mi" value={`adapter:${item.id}`} disabled={item.disabled}>
                          {item.checked ? t("deliverables.bar.isOn", { label: item.label }) : item.label}
                        </MenuItem>
                      )}
                    </For>
                    <Show when={moreHasKind() && moreHasFile()}>
                      <MenuSeparator />
                    </Show>
                    <Show when={offersNotesRow()}>
                      <MenuItem class="mi" value="notes">
                        <span>{t("deliverables.note.notes")}</span>
                        <Show when={notesCount() > 0}>
                          <span class="mt num">{notesCount()}</span>
                        </Show>
                      </MenuItem>
                    </Show>
                    <Show when={offersDim()}>
                      <MenuCheckboxItem class="mi" value="dim" checked={dim()} onCheckedChange={(on: boolean) => setDim(on)}>
                        {t("deliverables.bar.dimPaper")}
                      </MenuCheckboxItem>
                    </Show>
                    <Show when={offersCompareRow()}>
                      <MenuItem class="mi" value="compare">
                        {t("deliverables.bar.compare")}
                      </MenuItem>
                    </Show>
                    <Show when={offersBesideRow()}>
                      <MenuItem class="mi" value="panel">
                        {besideWords()}
                      </MenuItem>
                    </Show>
                    <Show when={canFind()}>
                      <MenuItem class="mi" value="find">
                        {t("deliverables.bar.findInFile")}
                      </MenuItem>
                    </Show>
                    <Show when={offersFiles()}>
                      <MenuItem class="mi" value="files">
                        {t("deliverables.bar.openInFiles")}
                      </MenuItem>
                    </Show>
                    <Show when={offersThread()}>
                      <MenuItem class="mi" value="thread">
                        {t("deliverables.bar.openThread")}
                      </MenuItem>
                    </Show>
                    <Show when={offersStartThread()}>
                      <MenuItem class="mi" value="start-thread">
                        {t("deliverables.startThread")}
                      </MenuItem>
                    </Show>
                    <Show when={offersPopoutRow()}>
                      <MenuItem class="mi" value="popout">
                        <span>{t("deliverables.bar.openInNewWindow")}</span>
                        <span class="mt num">{popoutMenu.shortcut()}</span>
                      </MenuItem>
                    </Show>
                    <Show when={offersUpload()}>
                      <MenuItem class="mi" value="upload">
                        {t("deliverables.bar.uploadRevisedFile")}
                      </MenuItem>
                    </Show>
                    <Show when={offersPinRow()}>
                      <MenuItem class="mi" value="pin-sidebar" disabled={props.sidebarPin!.disabled}>
                        {props.sidebarPin!.pinned ? t("deliverables.bar.unpinFromSidebar") : t("deliverables.bar.pinToSidebar")}
                      </MenuItem>
                    </Show>
                    <For each={sidebarRows()}>
                      {(a) => (
                        <MenuItem class="mi" value={`sidebar:${a.value}`}>
                          {a.label}
                        </MenuItem>
                      )}
                    </For>
                    <Show when={(moreHasKind() || moreHasFile()) && moreHasOut()}>
                      <MenuSeparator />
                    </Show>
                    <Show when={offersCopyPath()}>
                      <MenuItem class="mi" value="copy-path">
                        {t("deliverables.bar.copyPath")}
                      </MenuItem>
                    </Show>
                    <Show when={props.onCopyLink}>
                      <MenuItem class="mi" value="copy-link">
                        {t("deliverables.bar.copyLink")}
                      </MenuItem>
                    </Show>
                    <Show when={offersDownload()}>
                      <MenuItem class="mi" value="download">
                        {t("deliverables.download")}
                      </MenuItem>
                    </Show>
                    <Show when={props.onReveal}>
                      <MenuItem class="mi" value="reveal">
                        {props.revealLabel ?? t("deliverables.bar.showInFiles")}
                      </MenuItem>
                    </Show>
                    <Show when={props.onOpenDefault}>
                      <MenuItem class="mi" value="open-default">
                        {t("deliverables.bar.openInDefaultApp")}
                      </MenuItem>
                    </Show>
                    <Show when={provider()}>
                      {(p) => (
                        <MenuItem class="mi" value="provider">
                          {t("deliverables.openIn", { provider: p().provider })}
                        </MenuItem>
                      )}
                    </Show>
                  </MenuContent>
                </Menu>
              </Show>
              <Show when={chrome().right.includes("close") && props.onClose}>
                <FileClose label={props.closeLabel} onClose={() => void requestClose()} />
              </Show>
            </div>
            {/* A phone held upright, or a short, wide surface: an adapter's Find takes the whole bar while it is open
                (`host.findBarMount`); on the short one the surface's own does too. Upright, the surface's own is a line
                under the bar's (its tools stand at the foot), in this same element: a phone turned with Find open moves
                neither the field nor the keys that are in it. */}
            <div class="dlv-bar-find" ref={(el) => setFindBarEl(el)} />
            <Show when={finding() && (props.placement === "mobile" || barFind())}>
              <div class={barFind() ? "dlv-bar-find" : "dlv-find-row"}>{findBar()}</div>
            </Show>
          </header>
        </Show>

        {/* The row (3.2): the tools under 880px of surface, the kind's own row, and Compare's turn control under 1100px.
            Each part is drawn only while it holds something; with none, the region is no height at all. */}
        <Show when={props.placement !== "inline"}>
          <div class="dlv-row">
            <Show when={props.providerBar}>{(bar) => bar()()}</Show>
            <Show when={chrome().center !== "bottom"}>
              <div class="dlv-tool-row" role="toolbar" aria-label={t("deliverables.bar.tools")} ref={(el) => setToolRowEl(el)}>
                <Show when={narrow()}>
                  <Show when={finding() && !barFind()}>{findForm()}</Show>
                  <Show when={!finding() && adapterTools().length > 0}>{toolButtons()}</Show>
                </Show>
              </div>
            </Show>
            <Show when={adapterRow()}>
              {(Row) => {
                const R = Row();
                return (
                  <div class="dlv-own-row">
                    <R {...chromeCtx()} />
                  </div>
                );
              }}
            </Show>
            <Show when={props.placement === "compare" && comparing()}>
              {(before) => (
                <div class="dlv-cmp-row">
                  <SegmentedControl
                    class="seg dlv-seg dlv-compare-pick"
                    aria-label={t("deliverables.deploy.revision")}
                    value={compareView() === "slider" ? "slider" : compareShow()}
                    onValueChange={(v: string | null) => {
                      if (!v) return;
                      if (offersSlider()) setLayoutPicked(v === "slider" ? "slider" : "side");
                      if (v !== "slider") setCompareShow(v as "before" | "after");
                    }}
                  >
                    <Show when={offersSlider()}>
                      <SegmentedControlItem value="slider">{t("deliverables.bar.slider")}</SegmentedControlItem>
                    </Show>
                    <SegmentedControlItem value="before">{t("deliverables.rev.is", { n: String(before().revision.seq) })}</SegmentedControlItem>
                    <SegmentedControlItem value="after">{props.revision ? (props.revision.state === "proposed" ? t("deliverables.rev.proposed", { n: String(props.revision.seq) }) : t("deliverables.rev.is", { n: String(props.revision.seq) })) : t("deliverables.bar.current")}</SegmentedControlItem>
                  </SegmentedControl>
                  <Show when={narrow() && !offersSlider()}>
                    <CompareStepper changes={changes()} at={step()} onStep={setStep} />
                  </Show>
                </div>
              )}
            </Show>
          </div>
        </Show>

        {/* Compare draws no banner (3.2), but a refusal of its decision is still said, where the banner would stand. */}
        <Show when={props.placement === "compare" && refusal()}>
          <div class="dlv-banner-stack">
            <p class="dlv-banner dlv-error dlv-refusal" role="alert">
              <span>{refusal()}</span>
              <button type="button" class="dlv-link" onClick={() => setRefusal(null)}>
                {t("deliverables.dismiss")}
              </button>
            </p>
          </div>
        </Show>

        <Show when={props.placement !== "inline" && props.placement !== "compare" && (proposalStrip() || props.deliverable.archived || refusal() || held() || props.cue || workingAsset() || assets().length > 0)}>
          <div class="dlv-banner-stack">
            <Show when={workingAsset()}>
              <WorkingAssetBanner
                parentName={parentName()}
                hasParent={!!props.deliverable.parent_deliverable}
                onOpenParent={props.deliverable.parent_deliverable ? () => openOther(props.deliverable.parent_deliverable!) : undefined}
              />
            </Show>
            <WorkingAssetsStrip assets={assets()} onPreview={openOther} />
            <Show when={props.deliverable.archived}>
              <div class="dlv-banner dlv-archived" role="status">
                <span>{t("deliverables.bar.archived")}</span>
                <span class="dlv-banner-actions">
                  <button type="button" class="dlv-btn" onClick={restore}>
                    {t("deliverables.bar.restore")}
                  </button>
                  <Show when={props.onUnpinSidebar}>
                    <button type="button" class="dlv-btn" onClick={() => props.onUnpinSidebar?.()}>
                      {t("deliverables.bar.unpinFromSidebar")}
                    </button>
                  </Show>
                </span>
              </div>
            </Show>
            <Show when={props.cue}>
              <div class="dlv-banner dlv-cue">{props.cue}</div>
            </Show>
            {/* A proposal in view: one compact strip. Proposals waiting behind the head are the bar's pill instead. */}
            <ProposalBanner
              model={proposalStrip() ? banner() : { ...banner(), show: false }}
              headWords={offersHead() ? headWords() : undefined}
              onEditHead={offersHead() ? toHead : undefined}
              onDecide={props.sendCommand && !askDecides() ? (d) => void decide(d) : undefined}
              onReview={offersCompare() && props.placement !== "compare" ? () => void movePlacement("compare") : props.onReviewProposals}
              onKeepMine={props.sendCommand && !askDecides() ? () => void keepMine() : undefined}
              onAskAgain={props.sendCommand && !askDecides() ? (l) => void askAgain(l) : undefined}
              askedAgain={askedAgain()}
              busy={deciding()}
            />
            <Show when={refusal()}>
              <p class="dlv-banner dlv-error dlv-refusal" role="alert">
                <span>{refusal()}</span>
                <button type="button" class="dlv-link" onClick={() => setRefusal(null)}>
                  {t("deliverables.dismiss")}
                </button>
              </p>
            </Show>
            {/* Never while a save of this mount's is landing: the revision it makes is taken in place, not held. */}
            <Show when={saveState() !== "saving" ? held() : null}>
              {(h) => (
                <p class="dlv-banner dlv-held" role="status">
                  <span>{h().revision ? t("deliverables.rev.ready", { n: String(h().revision!.seq) }) : t("deliverables.rev.newerReady")}</span>
                  <button type="button" class="dlv-link" onClick={() => remount(h())}>
                    {t("deliverables.bar.dropMyEditsAndOpenIt")}
                  </button>
                </p>
              )}
            </Show>
          </div>
        </Show>

        <div class="dlv-body">
          {/* The main canvas never moves in or out of a branch: Compare only adds the other side beside it. */}
          <div class={["dlv-main", { "dlv-compare": !!comparing() }]} data-show={comparing() ? compareShow() : undefined} data-layout={comparing() && compareView() === "slider" ? "slider" : undefined}>
            <Show when={comparing()}>
              {(before) => (
                <div class="dlv-side" data-side="before">
                  <CompareSideHead revision={before().revision} who={author(before().revision.actor)} side="before" />
                  <div class="dlv-canvas" data-side="before">
                    {beforeCanvas(before)}
                  </div>
                </div>
              )}
            </Show>
            <div class="dlv-side" data-side="main">
              <Show when={comparing()}>
                <CompareSideHead revision={props.revision} who={props.revision ? author(props.revision.actor) : ""} latest={props.revision?.id === props.deliverable.head_revision} side="after" what={revisionWhat(props.revision)} />
              </Show>
              <div
                class="dlv-canvas"
                data-side="main"
                data-cut={cutAtFoot() ? "" : undefined}
                ref={(el) => {
                  mainCanvasEl = el;
                  setCanvasEl(el);
                }}
              >
                {mainCanvas()}
              </div>
            </div>
          </div>
          <Show when={notesShown()}>{notesPanel()}</Show>
        </div>

        <Show when={chrome().center === "bottom"}>
          <div class="dlv-nav dlv-bottom" ref={(el) => setBottomEl(el)} />
          {/* An adapter's Replace row while its Find is open on a phone held upright: it stands in place of the tools. */}
          <div class="dlv-nav dlv-bottom dlv-bottom-find" ref={(el) => setFindFootEl(el)} />
        </Show>

        <Show when={offersUpload()}>
          <input
            ref={(el) => (uploadInput = el)}
            type="file"
            class="dlv-vh"
            tabindex={-1}
            aria-hidden="true"
            accept={uploadAccept(props.deliverable)}
            onChange={(e) => {
              const input = e.currentTarget as HTMLInputElement;
              const file = input.files?.[0];
              input.value = "";
              if (file) void uploadRevision(file);
            }}
          />
        </Show>

        {footView()}
      </section>
    </DeliverableHostContext>
  );
}

export default DeliverableSurface;
