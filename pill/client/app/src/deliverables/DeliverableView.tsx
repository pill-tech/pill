// The app's host for the Deliverable Surface (DL-2C): reads what it shows through the hub bridge, keeps its address and
// notes current, sends its commands, and gives the surface its save sink. One host
// for every place a file is shown: a thread's Side Panel, Expanded and Compare (`#/deliverable/<id>`), the Files
// reader, an ask's pin and a notice's Notice Focus.
//
// What it shows is a target: a registered deliverable (its revisions, notes and proposals), or a file that is no
// deliverable yet, read as it is now: a file on a machine (Files, a link), a file the hub keeps (a message's), or one
// still on this device (a composer's chip). Those have no revisions and no notes; a note on them starts a thread.

import { Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { link, read, status, the, useRow } from "../sync";
import { useReveal } from "../files/reveal";
import { desktopFilesAvailable, isLocalAbsolutePath, mintedStage, localNodeOr, openDefaultLocalFile } from "../files/desktopNative";
import { useThisComputer } from "../thread/thisComputer";
import type { DragOut } from "../files/desktopNative";
import { toast } from "../kit/Toast";
import { ReaderTrouble, type TroubleFile } from "../files/ReaderTrouble";
import { iconOf, tooLargeHere } from "../files/explorer";
import { deliverableExt } from "./office/officeFormats";
import { Ic } from "../ui";
import { readPage } from "../asks/pageCache";
import { pageKindOf } from "../asks/pageKind";
import { discussBrief } from "../route";
import { useCrumbName } from "../shell/crumbNames";
import { mode } from "../theme";
import type { DeliverablePlacement } from "./adapterContract";
import { DeliverableSurface, type DeliverableSurfaceProps, type StartThreadOptions, type SurfaceContext } from "./DeliverableSurface";
import { DeliverableSignatureBadge, useSignature } from "./DeliverableSignatureBadge";
import {
  deliverableSaveSink,
  fileAddressOf,
  getDeliverable,
  keptFileAddress,
  listAllNotes,
  listNotes,
  listRevisions,
  deliverableReason,
  loadErrorMessage,
  loadReason,
  troubleDownloads,
  localCopy,
  cardCannotPlay,
  TOO_LARGE_TO_SHOW,
  canStreamCrossOriginMedia,
  canStreamCrossOriginArchive,
  canStreamCrossOriginPdf,
  nodeFileAddress,
  readOverLine,
  sendDeliverableCommand,
  hubThreadsNotes,
  notifyDeliverableChanged,
  onDeliverableChanged,
  deliverableSeen,
  NOTES_WITH_REPLIES_MOST,
  sendToThread,
  stagesForDrag,
  hubHoldsEdits,
  type FileAddress,
} from "./hubBridge";
import type { DeliverableSaveSink } from "./hostContext";
import { cardBack, machineAway, machinesUp, mintLands, readOrder, remintShown, replaceBefore, sameRevisionRecord } from "./viewGuards";
import { behindMint, openTrouble } from "./openTrouble";
import { dropLocalFile, holdLocalFile, localFileOf, sweepLocalFilesByDeliverable, tagLocalFile } from "./localBytes";
import { saveDirectUrl, saveFileData, transfer } from "../files/download";
import type { Transfer } from "../files/download";
import { aborted, isStop, throttled, untilAborted } from "../files/progress";
import type { OnProgress, StreamProgress } from "../files/progress";
import { CARD_MOST } from "./adapters/safety";
import { FileTile, Streaming } from "./adapters/shared";
import { mimeOfName, revisedFileError, revisedFileTooLarge } from "./fileTypes";
import { UPLOADED_REVISION_SUMMARY, heldEditsSummary, type UnreturnedEditsSummary } from "./notes/notesModel";
import { markEditsReturned, returnedRevision } from "./returnedEdits";
import type { Actor, DeliverableCommandName, HeldEditsRecord, DeliverableNoteRecord, DeliverablePinRecord, DeliverableRecord, DeliverableRevisionRecord, DeliverableSelector, ThreadId } from "./types";
import { DELIVERABLE_COMMANDS, aboutPlace } from "./types";
import { FileClose, FileLead, FileCount, focusStep, placeAmong, stepFocused, stepsDrawn, useStepKeys, type FileSiblings, type HeldStep } from "./FileSteps";
import { deliverableBrief, fileBrief, seedNewDraft } from "./threadBrief";
import { OWN_DRAFTS_MOST, mergeRevisions, ownDrafts, withOwnDrafts } from "./startFacts";
import { LOCAL_AUTHOR, bridgeSendCommand, bridgedNotes, noteSinkKey, replyKeyOf, type DeliverableNoteSink } from "./noteSinkBridge";
import { dropGoneReplies } from "./goneReplies";
import { repliesToSend } from "./replyQueue";
import { sendAttachAware } from "./holdCompat";
import { ProviderBar, ProviderHostContext, providerAdapter } from "./adapters/ProviderAdapter";
// A release (NI-P2) and a pull request (NI-W2) are read alike here: each is the hub's own snapshot of a provider's object
// (`hubSnapshot.ts`), never a provider's document, never downloaded, uploaded over or dragged out raw.
import { isHubSnapshotDeliverable as isReleaseDeliverable } from "./hubSnapshot";
import { initialProviderMode, providerDocOf, providerProductName, providerRefusal, pushRefusalWords, type ProviderBusy, type ProviderMode, type ProviderStatus, type ProviderSyncAnswer } from "./providerUrl";
import "../i18n/catalogs/en/deliverables";
import { t as tr } from "../i18n/t";
import "./deliverables.css";

/** What a host shows. */
export type DeliverableTarget =
  | { kind: "deliverable"; id: string; rev?: string | null; compare?: string | null }
  | { kind: "node"; node: string | null; path: string; thread?: string | null }
  | { kind: "artifact"; attachment: string; name: string; mime?: string; thread?: string | null }
  | { kind: "local"; blob: Blob; name: string }
  /** A page an agent made before the terms were locked (`pag_…`): opened as the Markdown deliverable it is (16.2). */
  | { kind: "page"; page: string };

/** A target as words: the same file gives the same key, however its object was made. */
export function targetKey(t: DeliverableTarget): string {
  switch (t.kind) {
    case "deliverable":
      return `d:${t.id}`;
    case "node":
      return `n:${t.node ?? ""}:${t.path}:${t.thread ?? ""}`;
    case "artifact":
      return `a:${t.attachment}`;
    case "page":
      return `p:${t.page}`;
    case "local":
      return `l:${t.name}:${t.blob.size}`;
  }
}

/** What was read, for the host around it (an ask's labels, a notice's cue, Files' Start thread). */
export interface DeliverableLoaded {
  deliverable: DeliverableRecord;
  revision: DeliverableRevisionRecord | null;
  head: DeliverableRevisionRecord | null;
  revisions: readonly DeliverableRevisionRecord[];
  drafts: number;
  /** The member's own drafts' ids, for an answer that carries them (`deliverable.answer_review`). */
  draftIds: readonly string[];
  /** The newest row revision among the notes read: another one only once a note changed, never at a read again alone. */
  notesRev?: number;
  /** The member's edits the file's thread has not been sent yet (`#19158` 2.3), for a host's own send. */
  edits: UnreturnedEditsSummary | null;
}

export interface DeliverableViewProps
  extends Pick<
    DeliverableSurfaceProps,
    | "onClose"
    | "closeKeeps"
    | "context"
    | "closeLabel"
    | "besideLabel"
    | "pinned"
    | "delivered"
    | "standalone"
    | "onStartThread"
    | "foot"
    | "trayMount"
    | "cue"
    | "onOpenInFiles"
    | "filesInBar"
    | "onCopyPath"
    | "onCopyLink"
    | "onReveal"
    | "revealLabel"
    | "canShowBeside"
    | "onSaid"
    | "sidebarPin"
    | "siblings"
    | "appSidebar"
    | "onToggleSidebarPin"
    | "onRestore"
    | "onUnpinSidebar"
    | "sidebarActions"
    | "onSidebarAction"
    | "onOpenThread"
    | "note"
    | "notesOpen"
    | "closeCheck"
    | "saveCheck"
    | "pendingCheck"
  > {
  target: DeliverableTarget;
  placement: DeliverablePlacement;
  onPlacementChange?: (p: DeliverablePlacement) => void;
  /** The pin an ask or a notice holds, for Pinned and its staleness. */
  pin?: DeliverablePinRecord | null;
  /**
   * The thread the host sends what waits to, where the file's own record names none (Notice Focus: the thread that
   * posted the notice).
   */
  thread?: ThreadId | null;
  /** The revision to show by id or number (`?rev=`), overriding the target's. */
  rev?: string | null;
  /**
   * A revision chosen in the bar's Version history (`Rev N ▾`): the host's `rev` (its address's `?rev=`, or its own
   * state) follows. `opts.latest`: the head was chosen (its own row, Back to latest), so the host drops `rev` and
   * follows the head again. Told so too once this surface's own Accept or Save moved the head while `rev` named a
   * revision (Iter 1F R2-1): the next edit saves on from the head, never read-only behind it.
   */
  onPickRevision?: (r: DeliverableRevisionRecord, opts?: { latest?: boolean }) => void;
  onLoaded?: (l: DeliverableLoaded) => void;
  /**
   * Where it is: `opening` (its skeleton), `ready` (the surface and its bar drawn) or `failed` (its trouble), told on
   * every change (`DeliverablePage` says it on the document's root, `dlvEdgeRoot.ts`).
   */
  onPhase?: (phase: DlvViewPhase) => void;
  /**
   * A file nothing can be shown of: the words in its place (Files names its trouble), a way to read it again, and what
   * is known of the file (its name, size and Download), null until it was read.
   */
  fallback?: (why: string, retry: () => void, file: TroubleFile | null) => JSX.Element;
  /**
   * Where notes go on a file that is no deliverable (`noteSinkBridge.ts`): an ask's answer, or a thread's draft. The
   * Notes drawer and the canvas's pins and boxes then take notes on it as on a deliverable's.
   */
  noteSink?: DeliverableNoteSink | null;
  /** What the host calls the file (its pin, its row, its view), said by the bar until the file's own record is read. */
  nameHint?: string | null;
  /** What a file that is no deliverable is called on screen, when its name is a path or an address. */
  titleOverride?: string | null;
  /** Its type, when its name has no ending that says (an untyped file whose asker said what it is). */
  mimeOverride?: string | null;
  /**
   * What the host knows of the file's newest state (its revision count, head or newest proposal, as words): a change
   * reads the file again at once. A thread's card (which never reads on a timer) and the Side Panel pass it from the
   * thread's list, so an agent's V2 shows as soon as its turn settles, never frozen on V1.
   */
  refreshKey?: string | number | null;
}

/**
 * A file's bar while there is no surface to draw one (it opens, was cancelled, or could not be read; Files, while it looks
 * up what a file is), over what is said of it: the sidebar's toggle, `×` and the steps, and its name, each where the
 * surface's own bar has it (wiki ux/deliverable-navigation).
 */
export function DeliverableStateShell(props: Pick<DeliverableViewProps, "placement" | "appSidebar" | "onClose" | "closeLabel" | "siblings"> & { name: string; onStepLeft?: (step: HeldStep) => void; children: JSX.Element }): JSX.Element {
  const panel = () => props.placement === "panel";
  let shell: HTMLDivElement | undefined;
  let bar: HTMLElement | undefined;
  const step = (dir: 1 | -1, by: "key" | "pointer") => props.siblings?.onStep(dir, by);
  // Reached by a step: the focus waits here, and goes on to the file's own bar once that is drawn.
  createEffect(
    () => !!props.siblings,
    (on) => {
      const was = on ? untrack(() => props.siblings?.heldStep?.(false)) : null;
      if (was) focusStep(bar, was, untrack(() => props.siblings));
    },
  );
  // A step the reader has the focus on as this bar goes: said to the host, for the bar that takes its place.
  onCleanup(() => {
    const on = stepFocused(bar);
    if (on) props.onStepLeft?.(on);
  });
  useStepKeys(() => shell, () => (panel() ? null : props.siblings), step);
  return (
    <div class="dlv-state-shell" data-placement={props.placement} ref={(el: HTMLDivElement) => (shell = el)}>
      <header class="dlv-bar" data-steps={stepsDrawn(props.siblings) ? (placeAmong(props.siblings) ? "2" : "1") : undefined} ref={(el: HTMLElement) => (bar = el)}>
        <div class="dlv-bar-slot" data-slot="left">
          <Show when={props.appSidebar && !panel() && props.placement !== "mobile"}>
            <button type="button" class="dlv-icon-btn dlv-sb-toggle" aria-label={tr("deliverables.bar.sidebar")} title={tr("deliverables.bar.sidebar")} aria-pressed={props.appSidebar!.open ? "true" : "false"} onClick={() => props.appSidebar!.onToggle()}>
              <Ic i="i-sidebar" />
            </button>
          </Show>
          <FileLead onClose={!panel() && props.onClose ? () => props.onClose!() : undefined} closeLabel={props.closeLabel} siblings={props.siblings} onStep={step} />
          <h2 class="dlv-title" dir="auto" title={props.name} tabindex={-1}>
            {props.name}
          </h2>
          <FileCount siblings={props.siblings} class="dlv-at" />
        </div>
        <div class="dlv-bar-slot" data-slot="right">
          <Show when={panel() && props.onClose}>
            <FileClose label={props.closeLabel} onClose={() => props.onClose!()} />
          </Show>
        </div>
      </header>
      {props.children}
    </div>
  );
}

/** Where a shown file is: opening, drawn, or failed to open (its `<Show>` branches below, in their order). */
export type DlvViewPhase = "opening" | "ready" | "failed";

/** A file's type by its name, for a file that is no deliverable yet: the adapters decide by name and type together. */
export { mimeOfName };

const nameOfPath = (path: string) => path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;

/**
 * The record a file that is no deliverable yet is drawn with: its source, no revision, nothing archived. Its id is the
 * app's own (`file:`, `att:`, `local:`) and never sent to the hub as a deliverable's.
 */
export function fileRecord(target: Exclude<DeliverableTarget, { kind: "deliverable" | "page" }>): DeliverableRecord {
  const base = { scope: "owner" as const, revision_count: 0, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" } as Actor, rev: 0, created_rev: 0 };
  if (target.kind === "node") {
    const name = nameOfPath(target.path);
    return { ...base, id: `file:${target.node ?? ""}:${target.path}`, name, media_type: mimeOfName(name), source: { kind: "node", node: target.node ?? "", path: target.path }, ...(target.thread ? { thread: target.thread } : {}) };
  }
  if (target.kind === "artifact") return { ...base, id: `att:${target.attachment}`, name: target.name, media_type: target.mime || mimeOfName(target.name), source: { kind: "artifact", attachment: target.attachment }, ...(target.thread ? { thread: target.thread } : {}) };
  return { ...base, id: `local:${target.name}`, name: target.name, media_type: target.blob.type || mimeOfName(target.name), source: { kind: "artifact", attachment: "" } };
}

const extOfName = (name: string) => /\.([A-Za-z0-9]{1,8})$/.exec(name)?.[1] ?? "";

/**
 * A file's record as its host names it (`titleOverride`, `mimeOverride`): the title keeps the file's own ending, so the
 * file is still drawn by the adapter its name says, and saved by a name with its ending; a type said is taken only for
 * a name with no ending that says one.
 */
export function withOverrides(r: DeliverableRecord, title?: string | null, mime?: string | null): DeliverableRecord {
  const t = (title ?? "").trim();
  const ext = extOfName(r.name);
  const name = t ? (ext && extOfName(t).toLowerCase() !== ext.toLowerCase() ? `${t}.${ext}` : t) : r.name;
  const m = (mime ?? "").trim().toLowerCase();
  const media_type = m && (r.media_type === "application/octet-stream" || !r.media_type) ? m : r.media_type;
  return name === r.name && media_type === r.media_type ? r : { ...r, name, media_type };
}

/** The revision a `?rev=` names: its id, or its number. */
export function revisionNamed(revisions: readonly DeliverableRevisionRecord[], rev: string | null | undefined): DeliverableRevisionRecord | null {
  if (!rev) return null;
  return revisions.find((r) => r.id === rev) ?? revisions.find((r) => String(r.seq) === rev) ?? null;
}

/** The newest proposal waiting, if any: what Compare shows with no `?rev=` (2.2). */
export function waitingProposal(revisions: readonly DeliverableRevisionRecord[]): DeliverableRevisionRecord | null {
  return revisions.filter((r) => r.state === "proposed").sort((a, b) => b.seq - a.seq)[0] ?? null;
}

/** Whether a deliverable has something to compare: a proposal waits, or there are two revisions at least. */
export function hasCompare(revisions: readonly DeliverableRevisionRecord[], proposedCount: number): boolean {
  return proposedCount > 0 || revisions.some((r) => r.state === "proposed") || revisions.filter((r) => r.state === "committed").length >= 2;
}

/** What Compare shows with no more said (2.2): a proposal against its base, else the revision before the head with the head. */
export function compareBase(shown: DeliverableRevisionRecord | null, revisions: readonly DeliverableRevisionRecord[], named?: string | null): DeliverableRevisionRecord | null {
  const asked = revisionNamed(revisions, named);
  if (asked) return asked;
  if (!shown) return null;
  const parent = shown.parents?.[0];
  if (parent) return revisions.find((r) => r.id === parent) ?? null;
  const committed = revisions.filter((r) => r.state === "committed" && r.seq < shown.seq).sort((a, b) => b.seq - a.seq);
  return committed[0] ?? null;
}

/** How often a shown deliverable is read again (its notes, proposals and head), besides every new line. */
const REREAD_MS = 15_000;
/** How long a save waits for the read after it before it says Saved anyway. */
const SAVE_READ_MS = 1_500;

/** A cloud provider's document's sync state (DL-4, the member's app's own read). */
function providerStatus(deliverable: string): Promise<ProviderStatus> {
  return read<ProviderStatus>("deliverables.provider_status", { deliverable });
}

/** Pull latest, by the member's own press (`force`: over edits made in Pill, once they said yes). */
function providerPull(deliverable: string, force = false): Promise<ProviderSyncAnswer> {
  return read<ProviderSyncAnswer>("deliverables.provider_sync", { deliverable, direction: "pull", ...(force ? { force: true } : {}) });
}

/**
 * Push, by the member's own press (DL-4B): the edits made in Pill sent back, only while the provider's version is still
 * the one this screen last read (`expected_external_version`); the hub refuses a document changed since as a conflict.
 */
function providerPush(deliverable: string, expected: string | null | undefined): Promise<ProviderSyncAnswer> {
  return read<ProviderSyncAnswer>("deliverables.provider_sync", { deliverable, direction: "push", ...(expected ? { expected_external_version: expected } : {}) });
}

/** What is drawn: a revision with the address of its own bytes, always set together (`#13256` P1-2). */
interface Shown {
  /** The record and revision the address was minted for. */
  key: string;
  revision: DeliverableRevisionRecord | null;
  address: FileAddress;
}

/** Replies' bodies come only with a short list (`limit` 10 or less): the most a slice of notes is read with for them. */
const WHOLE_NOTES_MOST = 10;

export function DeliverableView(props: DeliverableViewProps) {
  const [record, setRecord] = createSignal<DeliverableRecord | null>(null, { ownedWrite: true });
  const [revisions, setRevisions] = createSignal<readonly DeliverableRevisionRecord[]>([], { ownedWrite: true });
  const [head, setHead] = createSignal<DeliverableRevisionRecord | null>(null, { ownedWrite: true });
  const [proposedCount, setProposedCount] = createSignal(0, { ownedWrite: true });
  /** The member's held edits still to be returned, as the hub worked them out (`held_edits`). */
  const [heldEdits, setHeldEdits] = createSignal<HeldEditsRecord | null>(null, { ownedWrite: true });
  const [notes, setNotes] = createSignal<readonly DeliverableNoteRecord[]>([], { ownedWrite: true });
  const [view, setView] = createSignal<Shown | null>(null, { ownedWrite: true });
  const [before, setBefore] = createSignal<{ revision: DeliverableRevisionRecord; fileUrl: string } | null>(null, { ownedWrite: true });
  /**
   * Why the file did not open, its reads' failure and its mint's apart (`openTrouble.ts`): a read that lands never
   * clears a mint that failed, and a new line or a read that lands mints again when it did, the failure kept until one
   * lands (waves/active #22036, `#18388` PE1). Behind is what it waits for: nothing drawn, or an older revision drawn
   * while its newer head's mint failed (`behindMint`, `#24949` N3), so that head is minted again once it can be.
   * `mintKey` is declared below: read only once a read lands or a line opens, after this View is set up.
   */
  const trouble = openTrouble(link, () => behindMint(mintKey(), view()));
  const { failed, setReadFailed, mintTries } = trouble;
  const [tries, setTries] = createSignal(0, { ownedWrite: true });
  /**
   * How far the file's bytes have got while its address is still made of them (read whole over the line, or copied into
   * this device from another origin): null before the first, and once the surface mounts. `cancelled`: the person let go of
   * that read; Load file starts it over.
   */
  const [opening, setOpening] = createSignal<StreamProgress | null>(null, { ownedWrite: true });
  const [cancelled, setCancelled] = createSignal<{ size: number | null } | null>(null, { ownedWrite: true });
  // A cloud provider's document (DL-4): its sync state, the mode the member picked (none: the copy when there is one),
  // the sync under way and the last refusal.
  const [provStatus, setProvStatus] = createSignal<ProviderStatus | null>(null, { ownedWrite: true });
  const [provMode, setProvMode] = createSignal<ProviderMode | null>(null, { ownedWrite: true });
  const [provBusy, setProvBusy] = createSignal<ProviderBusy>(null, { ownedWrite: true });
  const [provError, setProvError] = createSignal<string | null>(null, { ownedWrite: true });
  const held: string[] = [];
  /** A legacy page's words, read as Markdown. */
  let pageBlob: Blob | null = null;
  const hold = (a: FileAddress) => {
    if (a.local) {
      held.push(a.url);
      // A provider's copy held on this device is known as its own: let go with it once purged or disconnected (DL-4B).
      const r = untrack(record);
      if (r && r.source.kind === "provider") tagLocalFile(a.url, { deliverableId: r.id, provider: r.source.provider });
    }
    return a;
  };
  const releaseHeld = (url: string) => {
    const i = held.indexOf(url);
    if (i >= 0) held.splice(i, 1);
    dropLocalFile(url);
  };
  /** Compare's other side set, the local copy it drew let go once replaced or cleared (declared before `reset` uses it). */
  const setOther = (next: { revision: DeliverableRevisionRecord; fileUrl: string } | null) =>
    replaceBefore({ read: () => untrack(before), write: (b) => void setBefore(b), release: releaseHeld }, next);
  /** False once this view is gone: nothing it reads lands. */
  let alive = true;
  // Only this view's own addresses go with it (its view, Compare's side, a download's copy: each held through `hold`):
  // another view of the same deliverable (the side panel while an inline card scrolls away) keeps its own (DL-4B P2-3).
  onCleanup(() => {
    alive = false;
    for (const u of held.splice(0)) dropLocalFile(u);
  });

  const me = (): Actor | null => {
    const m = status()?.member;
    return m ? { kind: "member", member: m } : null;
  };
  const target = () => props.target;
  /**
   * Which file is shown, as words: a host may pass its target as an object written in place (`target={{ … }}`), which
   * is a new object each time it is read, so a read that lands is checked against this, never the object itself.
   */
  const key = createMemo(() => targetKey(props.target));
  const isDeliverable = () => target().kind === "deliverable";
  /**
   * The revision named, as words: a memo, so a host that passes its target as a new object each time (a thread's cards
   * every card refresh) reads nothing again while the revision is the same (`#15123` P2-N3).
   */
  const revWanted = createMemo(() => props.rev ?? (target().kind === "deliverable" ? (target() as { rev?: string | null }).rev : null) ?? null);

  /**
   * The revision asked for: the one named (`?rev=`); in Compare with none named, the proposal that waits (2.2); else
   * the head. What is drawn (`view`) follows it once that revision's own bytes have an address.
   */
  const wanted = createMemo<DeliverableRevisionRecord | null>(() => revisionNamed(revisions(), revWanted()) ?? (props.placement === "compare" ? waitingProposal(revisions()) : null) ?? head());
  /** The revision drawn: always the one whose bytes the surface has. */
  const shown = () => view()?.revision ?? null;

  // ------------------------------------------------------------------------------------------- reads
  /**
   * The order reads land in (`readOrder`): a read lands only when it was asked after the newest one that landed, so a
   * slow read still lands while a newer one is in flight, but what a save made is never laid over by a read asked
   * before it, nor anything by a read from before a start-over (`#17465`, `#17877` P2-2).
   */
  const reads = readOrder();
  /** The newest read asked (its `reads.ask()` turn): a read asked after a change has seen it. */
  let lastAsked = 0;
  /**
   * Reads under way, and a change the bus said while one was: once they all land, the file is read once more, so a
   * read asked just before another surface's change (a card's, which never reads on a timer) never leaves it stale.
   */
  let reading = 0;
  let rereadWanted = false;
  /** The head and proposals the last read found, as words: a change is told to the other surfaces (null: none read). */
  let revisionsSeen: string | null = null;
  /** This surface's own commands on their way: the change the bus says of them is read by `sendCommand` itself. */
  let ownSending = 0;
  /**
   * The bus said the file changed (`deliverableBus.ts`). This surface's own command reads again already, once it lands
   * (`sendCommand`): one read for both. A read under way may have been asked before this change: it is read once more
   * when it lands (`rereadWanted`). One listener for the surface's life, so the bus knows it (`deliverableSeen`'s `by`).
   */
  const heard = () => {
    if (ownSending > 0) return;
    if (reading > 0) return void (rereadWanted = true);
    void readAll();
  };
  /**
   * This surface's own change that can move the head (a proposal resolved, a save), until a read asked after it is
   * applied: the head before it, and the newest read asked when it was made (Iter 1F R2-1, Review 1 Minor 2).
   */
  let ownChange: { from: string | null; after: number } | null = null;
  const readAll = async () => {
    reading++;
    try {
      await readAllNow();
    } finally {
      reading--;
      if (reading === 0 && rereadWanted && alive) {
        rereadWanted = false;
        void readAll();
      }
    }
  };
  const readAllNow = async () => {
    if (!alive) return;
    const t = untrack(target);
    const k = untrack(key);
    const turn = reads.ask();
    lastAsked = turn;
    const stale = () => !alive || untrack(key) !== k || !reads.current(turn);
    /**
     * This read was marked applied (before its writes): a write that throws then still says "did not load", where
     * `stale()` would read it as overtaken and leave the skeleton with no Retry (`#18087` minor).
     */
    let landed = false;
    try {
      if (t.kind === "page") {
        const read = await readPage(t.page);
        if (stale()) return;
        reads.applied(turn);
        landed = true;
        const title = typeof read.page.title === "string" && read.page.title.trim() ? read.page.title.trim() : tr("deliverables.open.report");
        // Written as a web page or plain text, it is opened as one (a web page in its sandboxed viewer), never as Markdown.
        const kind = pageKindOf(read.page);
        const type = kind === "html" ? "text/html" : kind === "text" ? "text/plain" : "text/markdown";
        const name = kind === "html" ? (/\.html?$/i.test(title) ? title : `${title}.html`) : kind === "text" ? (/\.txt$/i.test(title) ? title : `${title}.txt`) : /\.(md|markdown)$/i.test(title) ? title : `${title}.md`;
        const blob = new Blob([read.content], { type });
        pageBlob = blob;
        // The page's project goes with it, so a picture from that project's wiki is drawn (`CodeAndDocsAdapter`).
        const project = typeof read.page.project === "string" && read.page.project ? read.page.project : undefined;
        // Its version is its revision count: a web page's view is named by it (`CodeAndDocsAdapter`), so a new version is
        // a new view, its state its own.
        if (!untrack(record)) setRecord({ ...fileRecord({ kind: "local", blob, name }), id: `page:${t.page}`, revision_count: read.version || 1, ...(project ? { project } : {}) });
        trouble.retryMint();
        return;
      }
      if (t.kind !== "deliverable") {
        // A file on a machine (the Files reader) has nothing of the hub's to read: each read only tries a failed mint
        // again, so a machine back online opens its file within a reread.
        if (!untrack(record)) setRecord(withOverrides(fileRecord(t), untrack(() => props.titleOverride), untrack(() => props.mimeOverride)));
        else trouble.retryMint();
        return;
      }
      const placement = untrack(() => props.placement);
      const comparing = placement === "compare";
      // A card (`inline`) shows the file alone: no replies to show, so their bodies are not read for it.
      const card = placement === "inline";
      // A hub that reads notes with their replies (`include_replies`) gives every thread whole in the long list: notes
      // 11 and on too. One that predates it is read as before, and the short lists below lay the replies over.
      const threads = !card && hubThreadsNotes() !== false;
      const short = !card && hubThreadsNotes() !== true;
      const [detail, revs, ns, mine, open, resolved, patched] = await Promise.all([
        getDeliverable(t.id),
        listRevisions(t.id, { limit: 50 }),
        // Every note, a page at a time (`listAllNotes`, at most 1,000; DL-2C follow-up R1; 500 with their replies).
        listAllNotes(t.id, threads ? { limit: NOTES_WITH_REPLIES_MOST, include_replies: true } : { limit: 100 }),
        // The member's own drafts read on their own too (only theirs come back, 64 at most): a file with more sent notes
        // than the long list's last page still counts and carries every draft (`itm_01MA6PWSN5KW9E1S3N1RWZ67M7`). A
        // refused read leaves the long list's drafts. Not for a card: no card's host carries drafts, so it would only
        // cost a read per mount and per reread (`#30488` m1).
        card ? Promise.resolve(null) : listAllNotes(t.id, { batch_state: "draft", limit: OWN_DRAFTS_MOST }).catch(() => null),
        // Replies' bodies, and selectors, come only with a short list (`record/src/reduce/deliverable.rs`): the open
        // and resolved notes already sent are read again that way (a draft never takes one of its few places) and their
        // replies laid over the long list.
        short ? listNotes(t.id, { status: "open", batch_state: "sent", limit: WHOLE_NOTES_MOST }).catch(() => null) : Promise.resolve(null),
        short ? listNotes(t.id, { status: "resolved", batch_state: "sent", limit: WHOLE_NOTES_MOST }).catch(() => null) : Promise.resolve(null),
        // Compare's stepper needs every change's place: the change set's selectors come with the inline patch.
        comparing ? listRevisions(t.id, { limit: WHOLE_NOTES_MOST, include_inline_patch: true }).catch(() => null) : Promise.resolve(null),
      ]);
      if (stale()) return;
      reads.applied(turn);
      landed = true;
      // A provider's document: its sync state with every read (never failing the read: the frame still shows).
      // A release (an AppDrop build) is the hub's own snapshot of a provider's: no cloud document to sync.
      if (detail.deliverable.source.kind === "provider" && !isReleaseDeliverable(detail.deliverable) && !card) {
        void providerStatus(t.id).then(
          (s) => untrack(key) === k && setProvStatus(s),
          () => undefined,
        );
      }
      setRecord(detail.deliverable);
      setHead(detail.head);
      setProposedCount(detail.proposed_count ?? 0);
      setHeldEdits(detail.held_edits ?? null);
      // Newest first, as Revisions lists them; the proposals waiting are always among them (as `startFactsOf` merges them).
      setRevisions(mergeRevisions(detail, revs.revisions ?? [], patched?.revisions ?? []));
      // A read asked after this surface's own Accept or Save, applied: the head it moved to is known now (R2-1).
      if (ownChange && turn > ownChange.after) settleOwnChange(detail.head ?? null);
      // A newer revision this read found first (an agent's V2 committed or proposed, read on this surface's timer or
      // its host's refresh): every other surface showing the file reads it too, at once (a card never reads on a timer),
      // said once for all of them (`deliverableSeen`, #36396 m-A). The proposals by id, never only their count: one
      // declined and another proposed between two reads is a change too.
      const proposals = mergeRevisions(detail, revs.revisions ?? []).filter((r) => r.state === "proposed").map((r) => r.id);
      const seenNow = `${detail.head?.id ?? ""}|${proposals.join(",")}|${detail.proposed_count ?? 0}`;
      deliverableSeen(detail.deliverable.id, seenNow, revisionsSeen !== null && revisionsSeen !== seenNow, heard);
      revisionsSeen = seenNow;
      const whole = new Map<string, DeliverableNoteRecord>();
      for (const n of [...(open?.notes ?? []), ...(resolved?.notes ?? [])]) whole.set(n.id, n);
      setNotes(withOwnDrafts(ns.notes ?? [], mine?.notes).map((n) => {
        const w = whole.get(n.id);
        return w ? { ...n, ...(w.replies ? { replies: w.replies } : {}), ...(w.selector && !n.selector ? { selector: w.selector } : {}) } : n;
      }));
      // A reply waiting on a note this read does not hold (its draft discarded on another device): the hub is asked, and
      // one on a note that is gone is no longer counted nor sent, here or by the ask or notice around the file.
      void dropGoneReplies(t.id, new Set([...(ns.notes ?? []), ...(mine?.notes ?? [])].map((n) => n.id)));
      setReadFailed(null);
      // Nothing drawn and the last mint failed (its machine offline): try it again, its Try again kept until it lands.
      trouble.retryMint();
    } catch (e) {
      if (alive && untrack(key) === k && (landed || !stale())) setReadFailed(e instanceof Error ? e.message : String(e));
    }
  };
  /** Another file in the same place, or a retry: start over. */
  const reset = () => {
    reads.reset();
    revisionsSeen = null;
    setRecord(null);
    const was = untrack(view);
    setView(null);
    if (was?.address.local) releaseHeld(was.address.url);
    setOther(null);
    setRevisions([]);
    setHead(null);
    setNotes([]);
    setHeldEdits(null);
    trouble.clear();
    setOpening(null);
    setCancelled(null);
    setProvStatus(null);
    setProvMode(null);
    setProvBusy(null);
    setProvError(null);
  };
  createEffect(key, reset, { defer: true });
  // Read again when the revision asked for changes too: a card (which never reads on a timer) then finds a revision
  // newer than the list it read.
  createEffect(
    () => [key(), link(), tries(), revWanted()] as const,
    () => void readAll(),
  );
  // The host saw the file move (`refreshKey`: a thread's list read its V2 as the turn settled): read it again at once.
  // A memo, so a host that passes the same words again reads nothing (`engineering/solid-2-ui-hazards` §1).
  const refreshWanted = createMemo(() => (props.refreshKey == null ? "" : String(props.refreshKey)));
  createEffect(refreshWanted, () => void readAll(), { defer: true });
  // The file changed anywhere in the app (a note, a reply, a resolve, a batch sent, a proposal answered, a commit):
  // read again at once, every surface showing it, never on the next timed read (`deliverableBus.ts`). Keyed on the
  // deliverable's id alone, so a read again of the same file keeps the same listener.
  const busId = createMemo(() => (props.target.kind === "deliverable" ? props.target.id : ""));
  createEffect(busId, (id) => {
    if (!id) return;
    return onDeliverableChanged(id, heard);
  });
  // Read again every `REREAD_MS` while shown, but never for a card (`inline`): a thread's cards and the Inbox's notice
  // cards read once, and again only when what they show (their target or revision) changes (`#14990` P2-N3).
  const isCard = createMemo(() => props.placement === "inline");
  const isComparing = createMemo(() => props.placement === "compare");
  createEffect(
    isCard,
    (card) => {
      if (card) return;
      const timer = setInterval(() => {
        if (typeof document === "undefined" || document.visibilityState === "visible") void readAll();
      }, REREAD_MS);
      return () => clearInterval(timer);
    },
  );
  // Compare's stepper needs the change set's selectors: read at once on entering Compare, not at the next reread.
  createEffect(
    isComparing,
    (comparing) => {
      if (comparing) void readAll();
    },
    { defer: true },
  );
  const retry = () => {
    reset();
    setTries((n) => n + 1);
  };

  /**
   * Whether this is a cloud provider's document (DL-4). A release (NI-P2: an AppDrop build, kept from its provider) is
   * not: its own adapter draws it with the surface's whole chrome, never the provider's bar or live frame.
   */
  const isProvider = createMemo(() => isDeliverable() && record()?.source.kind === "provider" && !isReleaseDeliverable(record()));
  /** A release (NI-P2): published again, never uploaded over, and its card's own links stand in for a raw download. */
  const isRelease = createMemo(() => isDeliverable() && isReleaseDeliverable(record()));
  // Where its signature stands (NI-W6): a DocuSign envelope's state, read for a registered file shown with its bar (a
  // card's crop reads none: its thread's cards read theirs together, DeliverableCard.tsx).
  const signature = useSignature(() => (!isCard() && isDeliverable() && !isRelease() ? (record()?.id ?? null) : null));
  /** The provider mode shown: the member's pick, else the synced copy when there is one, else the live frame. */
  const provShown = createMemo<ProviderMode>(() => provMode() ?? initialProviderMode(provStatus(), !!head()));
  /** Drawn live: no bytes of Pill's to mint (none pulled yet, or the member asked for the live frame). */
  const live = createMemo(() => isProvider() && ((provShown() === "live" && props.placement !== "compare") || !record()?.head_revision || provStatus()?.snapshot === "purged"));
  const provDoc = createMemo(() => (isProvider() ? providerDocOf(record()!.source as { kind: string; provider?: string; external_id?: string; url?: string | null }) : null));
  const provBadge = () => {
    const r = record();
    if (!r || r.source.kind !== "provider" || !isProvider()) return null;
    return provDoc()?.productName ?? providerProductName(r.source.provider, provStatus()?.doc_kind ?? null);
  };
  // A provider's copy purged (the member's purge, or its account disconnected): nothing of it stays held here, in any
  // view. A sign-in that ran out (`not_connected`) purges nothing, so it sweeps nothing.
  createEffect(
    () => {
      const s = provStatus();
      return s && s.snapshot === "purged" ? s.deliverable : "";
    },
    (id) => {
      if (id) sweepLocalFilesByDeliverable(id);
    },
  );
  /** Push the edits made in Pill to the provider; a document changed there since says Conflict (the hub keeps it). */
  const push = async () => {
    const r = untrack(record);
    if (!r || untrack(provBusy)) return;
    setProvBusy("push");
    setProvError(null);
    try {
      await providerPush(r.id, untrack(provStatus)?.external_version);
      setProvMode("synced");
    } catch (e) {
      const refused = providerRefusal(e);
      if (refused.code === "conflict") setProvStatus((s) => (s ? { ...s, can_push: false, last_sync: { direction: "push", outcome: "error", at: Date.now(), code: "conflict" } } : s));
      setProvError(pushRefusalWords(refused));
    } finally {
      setProvBusy(null);
      void readAll();
    }
  };
  /** Pull latest (over edits made in Pill once the person said yes, in the row), then show the copy. */
  const pull = async (force = false) => {
    const r = untrack(record);
    if (!r || untrack(provBusy)) return;
    setProvBusy("pull");
    setProvError(null);
    try {
      await providerPull(r.id, force);
      setProvMode("synced");
    } catch (e) {
      const refused = providerRefusal(e);
      setProvError(refused.code === "local_changes" ? tr("deliverables.open.pullOver") : refused.message);
    } finally {
      setProvBusy(null);
      void readAll();
    }
  };

  /**
   * Mints the address of what a target shows at `rev` (a deliverable's head when null). `stop`: a read over the line
   * stops at its next piece once `stopped` (the view gone, or another mint since), and one from an address at once by
   * its `signal`, never reading on for nothing.
   * `onProgress`: how far a read of the whole file has got, where making the address takes one.
   */
  const mint = (rev: DeliverableRevisionRecord | null, disposition?: "inline" | "attachment", stop?: { stopped: () => boolean; signal?: AbortSignal }, most?: number, onProgress?: OnProgress): Promise<FileAddress> => {
    const t = untrack(target);
    const r = untrack(record)!;
    // Its type, so a video, a recording or a PDF over the line is read by range as it is shown, never whole first. `most`:
    // a drag out's staging holds a read over the line to its cap (Wave N4).
    const following = { ...(stop ? { stopped: stop.stopped } : {}), ...(stop?.signal ? { signal: stop.signal } : {}), ...(onProgress ? { onProgress } : {}) };
    const opts = { ...following, mediaType: r.media_type ?? null };
    const read = most !== undefined ? { ...opts, most, noProbe: true } : untrack(isCard) ? { ...opts, card: true } : opts;
    const at: Promise<FileAddress> =
      t.kind === "deliverable"
        ? fileAddressOf(r, rev, disposition, read)
        : t.kind === "node"
          ? nodeFileAddress(t.node, t.path, t.thread ?? null, read, disposition)
          : t.kind === "artifact"
            ? keptFileAddress(t.attachment, t.thread ?? null, t.name, read, disposition)
            : t.kind === "page"
              ? Promise.resolve({ url: holdLocalFile(pageBlob ?? new Blob([], { type: "text/markdown" })), local: true })
              : Promise.resolve({ url: holdLocalFile(t.blob, { name: t.name }), local: true });
    // An address on another origin is read into this device: the page's `img-src`/`media-src 'self'` would refuse it,
    // and a link to it would take the tab away (`#13256` P2-5). Media in the phone's app plays from it itself, a part at
    // a time (`canStreamCrossOriginMedia`): a copy would hold all of it in the app's memory first.
    // A PDF on another origin is read by pdf.js a part at a time from its stream address (`canStreamCrossOriginPdf`):
    // a copy would hold every page of it in the app's memory before the first is drawn. So is an archive, by its own.
    // A card copies no file past what a card reads: its adapter reads its first window from that address, or says what it
    // is and how large. A video or a recording has no such viewer: the page refuses its address, so none is mounted.
    const unread = untrack(isCard) && Number(rev?.byte_size ?? 0) > CARD_MOST;
    return at.then((a) => {
      if (unread && disposition !== "attachment" && cardCannotPlay(a, r)) throw new Error(TOO_LARGE_TO_SHOW);
      return a.crossOrigin && disposition !== "attachment" && !unread && !canStreamCrossOriginMedia(r.media_type, a.url) && !canStreamCrossOriginPdf(r.media_type, a.url) && !canStreamCrossOriginArchive(r, a.url) ? localCopy(a.url, r.media_type, following) : a;
    });
  };

  // What is drawn: minted once per revision, and set only with its own address, never one of another revision. A mint
  // overtaken by a later one, or landing once the View is gone, is dropped when it lands.
  let minted = 0;
  /** Lets go of the mint under way at once: the view gone, a newer mint, or Cancel. */
  let minting: AbortController | null = null;
  onCleanup(() => minting?.abort());
  /**
   * What a mint is for, as words: a memo, so a read that sets a new record (or revision) object with the same ids mints
   * nothing again (an effect runs whenever its compute does: `engineering/solid-2-ui-hazards` §1, `#15123` P1-N2).
   */
  const mintKey = createMemo(() => {
    const r = record();
    if (!r) return "";
    // `mintTries`: a mint that failed is tried again once a new line opens or a read lands (`openTrouble`).
    return `${r.id}|${live() ? "live" : (wanted()?.id ?? "")}|${mintTries()}`;
  });
  createEffect(
    mintKey,
    (k) => {
      // Counted before the empty check (as `beforeKey`'s): a mint still out when the record is cleared (Try again)
      // is overtaken, so it lands or fails into nothing rather than over the cleared trouble.
      const n = ++minted;
      minting?.abort();
      minting = null;
      if (!k) return;
      // A provider's live frame draws from its provider: nothing of Pill's is minted for it.
      if (untrack(live)) {
        trouble.mintLanded();
        const was = untrack(view);
        setView({ key: k, revision: null, address: { url: "", local: false } });
        if (was?.address.local) releaseHeld(was.address.url);
        // Told a microtask later, and only while the View is still here: one unmounted meanwhile tells its host nothing.
        queueMicrotask(() => void (alive && tellLoaded()));
        return;
      }
      const rev = untrack(wanted);
      // What it is for, without the try count: a mint that failed for another file or revision is not this one's
      // trouble; one for the same stays, with its Try again, while this one is out (never the skeleton every reread).
      const what = k.slice(0, k.lastIndexOf("|"));
      trouble.mintStarted(what);
      setOpening(null);
      setCancelled(null);
      const said = throttled((p) => alive && n === minted && void setOpening(p));
      const mine = (minting = new AbortController());
      mint(rev, undefined, { stopped: () => !(alive && n === minted), signal: mine.signal }, undefined, untrack(isCard) ? undefined : said).then(
        (a) => {
          said.stop();
          if (!mintLands(a, alive && n === minted, dropLocalFile)) return;
          trouble.mintLanded();
          setOpening(null);
          const was = untrack(view);
          setView({ key: k, revision: rev, address: hold(a) });
          if (was?.address.local && was.address.url !== a.url) releaseHeld(was.address.url);
          tellLoaded();
        },
        (e: unknown) => {
          said.stop();
          if (!(alive && n === minted)) return;
          const why = e instanceof Error ? e.message : String(e);
          // A card whose newer version is not read says so of that one: never an older one still drawn under its name.
          if (untrack(isCard) && tooLargeHere(why)) {
            const was = untrack(view);
            setView(null);
            if (was?.address.local) releaseHeld(was.address.url);
          }
          trouble.mintRejected(what, why);
        },
      );
    },
  );
  /** Cancel while its address is being made: that mint is overtaken, so its read stops and nothing of it lands. */
  const cancelOpening = () => {
    minted++;
    minting?.abort();
    const size = untrack(opening)?.total ?? null;
    trouble.mintLanded();
    setOpening(null);
    setCancelled({ size });
  };
  // The revision drawn is read again with every read (its state, its change set), its address kept. A read again that
  // hands back the same revision (new objects, every field equal) sets nothing: a new `view` would wake the Surface and
  // its adapter every `REREAD_MS` (`#38144`: an image's loaded size wiped while its `src` stayed, its wait never lifted).
  createEffect(
    () => [revisions(), head()] as const,
    ([revs, h]) => {
      const v = untrack(view);
      if (!v?.revision) return;
      const now = revs.find((r) => r.id === v.revision!.id) ?? (h?.id === v.revision.id ? h : null);
      if (now && !sameRevisionRecord(now, v.revision)) setView({ ...v, revision: now });
    },
    { defer: true },
  );

  // Compare's other side, minted while comparing, with the same guard. The address it drew is let go once replaced or
  // cleared.
  let mintedBefore = 0;
  /** What the other side is minted for, as words: a memo, so a read again with the same ids mints it nothing again. */
  const beforeKey = createMemo(() =>
    isComparing() && record() && isDeliverable() ? `${record()!.id}|${shown()?.id ?? ""}|${(target() as { compare?: string | null }).compare ?? ""}|${revisions().length}` : "",
  );
  createEffect(
    beforeKey,
    (k) => {
      const n = ++mintedBefore;
      if (!k) return void setOther(null);
      const base = compareBase(untrack(shown), untrack(revisions), (untrack(target) as { compare?: string | null }).compare);
      if (!base) return void setOther(null);
      const mine = new AbortController();
      void mint(base, undefined, { stopped: () => !(alive && n === mintedBefore), signal: mine.signal }).then(
        (a) => {
          if (!mintLands(a, alive && n === mintedBefore, dropLocalFile)) return;
          setOther({ revision: base, fileUrl: hold(a).url });
        },
        () => void (alive && n === mintedBefore && setOther(null)),
      );
      return () => mine.abort();
    },
  );

  /**
   * The member's edits the thread has not been sent yet (`#19158` 2.3): their own committed revisions since the newest of
   * someone else's, and of the one they last returned or dismissed (kept per deliverable across reloads).
   */
  const edits = createMemo((): UnreturnedEditsSummary | null => {
    const r = record();
    // A hub that holds no edits (an older one) told the thread of every save: nothing waits to be sent.
    if (!r || !isDeliverable() || r.archived || !hubHoldsEdits()) return null;
    return heldEditsSummary(heldEdits(), revisions(), returnedRevision(r.id));
  });
  // No device holds a deliverable's row: a crumb and a Back to it read the name its surface says here.
  useCrumbName(
    (id) => ({ kind: "deliverable", id }),
    () => [record()?.id ?? "", record()?.name ?? ""],
  );
  /** Tells the host what is shown, and again whenever the notes or revisions are read again. */
  const tellLoaded = () => {
    const r = untrack(record);
    if (!r || !props.onLoaded) return;
    const drafts = ownDrafts(untrack(notes), me());
    const notesRev = untrack(notes).reduce((most, n) => Math.max(most, n.rev ?? 0), 0);
    props.onLoaded({ deliverable: r, revision: untrack(shown), head: untrack(head), revisions: untrack(revisions), drafts: drafts.length, draftIds: drafts.map((d) => d.id), notesRev, edits: untrack(edits) });
  };
  createEffect(
    () => [notes(), revisions(), head(), edits()] as const,
    () => {
      if (untrack(view)) tellLoaded();
    },
    { defer: true },
  );

  // ------------------------------------------------------------------------------------------- notes elsewhere
  /** A file that is no deliverable, with somewhere for its notes to go (an ask's answer, a thread's draft). */
  const noteSinkNow = createMemo(() => (isDeliverable() || !props.noteSink ? null : props.noteSink), { equals: (a, b) => noteSinkKey(a) === noteSinkKey(b) });
  /** Who the surface lists notes as: with a sink, a note made here is the member's own even before the app knows them. */
  const memberRow = useRow("member", () => status()?.member ?? null);
  const memberName = () => {
    const name = (memberRow() as { name?: unknown } | null)?.name;
    return typeof name === "string" && name.trim() ? name.trim() : null;
  };
  const surfaceMe = () => me() ?? (noteSinkNow() ? LOCAL_AUTHOR : null);
  /** The sink's notes on this file, as the surface reads notes. */
  const bridged = createMemo(() => {
    const k = noteSinkNow();
    const r = record();
    return k && r ? bridgedNotes(k, { deliverable: r.id, me: surfaceMe()! }) : null;
  });
  const bridgedSend = createMemo(() => {
    const k = noteSinkNow();
    // A note on all of a picture is a box over all of it, as an ask's answer has always read it.
    return k ? bridgeSendCommand(k, undefined, { picture: /^image\//i.test(record()?.media_type ?? "") }) : undefined;
  });

  // ------------------------------------------------------------------------------------------- commands
  /**
   * This surface's own change (an Accept, a Save, an upload) moved the head from `from` while `rev` named a revision:
   * once a read asked after it is applied (a timed read too, whichever lands), the host is told the head was chosen,
   * so `?rev=` goes (Iter 1F R2-1). A proposal
   * opened from Version history and accepted is the head now; a Save made while pinned saved past the revision named.
   * Either way the file is shown as it is, editable, never `Rev 3 of 4` read-only. A change that moved nothing (a note,
   * a reply) leaves the revision the member chose.
   */
  const settleOwnChange = (h: DeliverableRevisionRecord | null) => {
    const c = ownChange;
    ownChange = null;
    if (!c || !alive || untrack(revWanted) == null || !h || h.id === c.from) return;
    props.onPickRevision?.(h, { latest: true });
  };
  /** Waits for a read asked from now on, then follows the head if this change moved it; `readAll` settles it. */
  const ownChangeMade = (from: string | null) => {
    ownChange = { from, after: lastAsked };
  };
  const sendCommand = async (name: DeliverableCommandName, args: unknown) => {
    // Only a proposal resolved can move the head: a note or a reply never takes the member off the revision chosen.
    const from = name === DELIVERABLE_COMMANDS.resolveProposal ? (untrack(head)?.id ?? null) : undefined;
    ownSending++;
    let out: unknown;
    try {
      out = await sendDeliverableCommand(name, args);
    } finally {
      // Let go a microtask later: the bus tells its listeners a microtask after the command said it changed.
      queueMicrotask(() => void ownSending--);
    }
    if (from !== undefined) ownChangeMade(from);
    void readAll();
    // A note's own commands name only the note: every other surface showing this file reads it again too.
    const r = untrack(record);
    if (r) notifyDeliverableChanged(r.id);
    return out;
  };
  /** A hub that takes no files or references on a note says so in plain words, never drops them (`holdCompat.ts`). */
  const sendNoting = (name: DeliverableCommandName, args: unknown) => sendAttachAware(name, args, (n, a) => sendCommand(n as DeliverableCommandName, a));
  const thread = (): ThreadId | undefined => {
    const t = target();
    const own = t.kind === "node" || t.kind === "artifact" ? (t as { thread?: string | null }).thread : undefined;
    // Notice Focus sends back to the thread the notice came from, as its Comment and Open thread do: a Hive's notice
    // about a worker's file takes the notes to the Hive, never to one thread while the page names another.
    if (props.context === "notice" && props.thread) return props.thread;
    return record()?.thread ?? own ?? props.thread ?? undefined;
  };
  const steer = async (text: string, about: DeliverableSelector | null) => {
    const to = thread();
    if (!to || !text.trim()) return;
    await sendToThread(to, about ? aboutPlace(about, text) : text);
  };
  /**
   * Start thread where the host gives none (Expanded from a View, a deliverable no thread made, a notice's file): a new
   * thread's composer about this file, never the thread that made it, carrying a brief ("Not sent") with the part
   * picked and what waits on the file here. The words typed go into its draft. Nothing is made or sent until the
   * member presses Start there, so nothing is sent from here either (null).
   */
  const startThread = (text: string, about: DeliverableSelector | null, opts?: StartThreadOptions): Promise<ThreadId | null> => {
    const r = untrack(record);
    if (!r) return Promise.resolve(null);
    const t = untrack(target);
    const project = r.project ?? null;
    const drafts = t.kind === "deliverable" ? ownDrafts(untrack(notes), me()) : [];
    const draftIds = drafts.map((d) => d.id);
    const rev = untrack(shown);
    const b =
      t.kind === "node"
        ? fileBrief({ project, name: r.name, path: t.path, node: t.node, selection: about })
        : deliverableBrief({
            project,
            deliverable: t.kind === "page" ? t.page : t.kind === "artifact" ? t.attachment : r.id,
            refLabel: t.kind === "page" ? "Page" : t.kind === "artifact" ? "Attachment" : "Deliverable",
            name: r.name,
            revision: rev ? { id: rev.id, seq: rev.seq } : null,
            source: r.source?.kind === "node" ? { node: r.source.node, path: r.source.path } : null,
            selection: about,
            // A save not done keeps the held edits back (`#22245` P2-1): the thread starts without them.
            edits: t.kind === "deliverable" && opts?.withEdits !== false ? untrack(edits) : null,
            draftIds,
            queuedReplies: t.kind === "deliverable" ? repliesToSend(r.id, draftIds) : 0,
          });
    seedNewDraft(project, text);
    discussBrief(b);
    return Promise.resolve(null);
  };

  /** A fresh address for the revision drawn, when the one it has ran out (`#13256` P2-4). */
  // Same key and revision id, not the same object: a read again lands a new one every `REREAD_MS`. Once the View is
  // gone (`alive`), `view` keeps its last value but `held` is already let go: a mint landing then is dropped, never held.
  const remint = (): Promise<string | null> =>
    // `releaseHeld`: a replaced stream (or a copy that lost) goes off `held` too, so nothing let go is dropped twice.
    remintShown({ read: () => (alive ? untrack(view) : null), write: (next) => void setView(next), mint: (rev) => mint(rev), hold, drop: releaseHeld });
  /** A Download that failed, said by a toast: no surface is up to say it. */
  const didNotDownload = (name: string, e: unknown) =>
    void toast({ text: tr("deliverables.open.notDownloaded", { name, why: loadReason(e instanceof Error ? e.message : String(e)) ?? tr("deliverables.open.checkConnection") }), tone: "fault" });
  /** A Download reading the file over the line now, one at a time: held plainly too, as a second press may come first. */
  const [downloading, setDownloading] = createSignal(false, { ownedWrite: true });
  let readingOver: Transfer | null = null;
  /**
   * `read` with the transfer's toast up (`files/download.ts` `transfer`): how far the bytes have got over the line before
   * there are any to save, and its Cancel: the read stops at its next piece, and the person has Download back at once,
   * never once what was still on its way has come in.
   */
  const whileReading = async <T,>(name: string, read: (via: Transfer) => Promise<T>): Promise<T> => {
    const via = transfer(name);
    readingOver = via;
    setDownloading(true);
    try {
      return await untilAborted(read(via), via.signal);
    } finally {
      readingOver = null;
      setDownloading(false);
      via.done();
    }
  };
  /**
   * Download (5.6): a fresh address that says "attachment", or the bytes held here; never a link that leaves the app.
   * Saved the one way every screen saves a file (`files/download.ts`): a link, the share sheet, or the app's own save.
   * With nothing drawn (its mint failed), the revision asked for. A press while one is reading over the line starts no
   * second one: its toast comes back, where it was put away.
   */
  const download = async () => {
    const v = untrack(view);
    const r = untrack(record);
    const t = untrack(target);
    if (readingOver) return readingOver.raise();
    if (!r) return;
    const rev = v ? v.revision : untrack(wanted);
    const started = Date.now();
    /**
     * Bytes held on this device (`blob:`, or an SVG's own `local:` address): saved as the bytes they are, never fetched
     * (the app's `connect-src` allows no `blob:`), and never as a link a tab would draw.
     */
    const saveHeld = async (held: string) => {
      const bytes = localFileOf(held);
      if (bytes) return void (await saveFileData({ data: bytes, name: r.name, mime: r.media_type }));
      await saveDirectUrl(held, r.name, { mime: r.media_type, started });
    };
    // A stream or a range read holds no bytes here to save: the file is read again for its download, below.
    if (v?.address.local && !v.address.stream) return saveHeld(v.address.url);
    let a: FileAddress;
    try {
      a = await whileReading(r.name, async (via) => {
        const made = await mint(rev, "attachment", via, undefined, via.onProgress);
        // Cancelled as its last piece came in: nothing of it is saved.
        if (!via.stopped()) return made;
        if (made.local) dropLocalFile(made.url);
        throw aborted();
      });
    } catch (e) {
      // Its own Cancel: nothing went wrong.
      if (isStop(e)) return;
      // Read on after this view was closed: no surface is left to say it failed, so a toast does.
      if (!alive) return didNotDownload(r.name, e);
      throw e;
    }
    if (a.local) {
      // Held for this save alone: let go once its bytes are handed on.
      await saveHeld(a.url);
      if (a.url !== v?.address.url) dropLocalFile(a.url);
      return;
    }
    const size = Number(rev?.byte_size);
    await saveDirectUrl(a.url, r.name, {
      mime: r.media_type,
      attachment: true,
      started,
      ...(Number.isFinite(size) && size > 0 ? { size } : {}),
      // A ticket lasts two minutes: a tap on a held Download later asks for a fresh one.
      remint: async () => {
        const again = await mint(rev, "attachment");
        if (again.local) {
          dropLocalFile(again.url);
          return null;
        }
        return again.url;
      },
      // The app could not fetch the address, or a page could not read it: the bytes over the line.
      fallbackRead: () =>
        whileReading(r.name, ({ stopped, onProgress }) =>
          t.kind === "node"
            ? readOverLine({ kind: "node", path: t.path, ...(t.node ? { node: t.node } : {}), ...(t.thread ? { thread: t.thread } : {}) }, null, null, { stopped, onProgress })
            : t.kind === "artifact"
              ? readOverLine({ kind: "attachment", attachment: t.attachment, ...(t.thread ? { thread: t.thread } : {}) }, null, null, { stopped, onProgress })
              : readOverLine({ kind: "deliverable_revision", deliverable: r.id, ...(rev ? { revision: rev.id } : {}) }, rev, r, { stopped, onProgress }),
        ),
    });
  };

  /**
   * The surface's save sink: a save resolves only once the revisions, head and notes are read again, so a pinned file's
   * answers (Approve with my edits) follow a save at once, never the next timed read (`#17465`). A save the hub committed
   * never fails for a read after it that did not land: the next read catches up.
   */
  const sink = createMemo((): DeliverableSaveSink | null => {
    if (!isDeliverable() || !record()) return null;
    // Held for the one send. On Notice Focus too where the notice came from a thread: "Send updates to thread" carries
    // the edits there with the notes, in one wake. A notice from no thread has no send, so each save tells the file's
    // thread at once, as before (`#19158` P2-1).
    const inner = deliverableSaveSink(record()!.id, { hold: props.context !== "notice" || !!thread() });
    return {
      async save(bytes, info) {
        const from = untrack(head)?.id ?? null;
        const out = await inner.save(bytes, info);
        // The surface knows this revision for its own before the read below moves the head to it.
        info.onCommitted?.(out);
        // Bounded: a read that stalls never holds the file in Saving once the hub has committed it; it lands when it
        // lands, and the timed read catches up otherwise.
        ownChangeMade(from);
        await Promise.race([readAll().catch(() => undefined), new Promise<void>((done) => setTimeout(done, SAVE_READ_MS))]);
        return out;
      },
    };
  });
  /** "Upload revised file": the file picked, of the deliverable's own kind, committed through the sink as a held save. */
  const uploadRevision = async (file: File, onProgress?: (done: number) => void) => {
    const s = untrack(sink);
    const r = untrack(record);
    if (!s || !r) throw new Error(tr("deliverables.open.aRevisedFileCantBeUploaded"));
    const wrong = revisedFileError(r, file) || revisedFileTooLarge(file.size);
    if (wrong) throw new Error(wrong);
    await s.save(file, { name: r.name, mediaType: r.media_type, expectHead: untrack(head)?.id ?? null, expectSha256: null, summary: UPLOADED_REVISION_SUMMARY, onProgress });
  };
  const author = (a: Actor) => {
    const m = me();
    if (m && a.kind === "member" && m.kind === "member" && a.member === m.member) return tr("deliverables.who.you");
    return a.kind === "thread" ? tr("deliverables.who.agent") : a.kind === "member" ? tr("deliverables.who.member") : a.kind === "routine" ? tr("deliverables.who.routine") : "Pill";
  };
  /**
   * Show in Finder / Explorer / Files (Files Wave 3b): a file on a machine online that shows files (`can_reveal`), beside
   * Download. A host may pass its own; a file the hub keeps, a deliverable or one on this device has none.
   */
  const nodeTarget = () => {
    const t = target();
    return t.kind === "node" ? t : null;
  };
  const machineName = (node: string | null | undefined) => {
    if (!node) return "";
    try {
      const row = the().row("node", node);
      return row && typeof row.name === "string" ? row.name : "";
    } catch {
      return "";
    }
  };
  /**
   * The file on a machine behind what is shown (Wave N4): a file on a machine (Files, a link), or a deliverable whose
   * source is one. A release, a page, a file the hub keeps and one on this device have none.
   */
  const localSource = (): { node: string; path: string } | null => {
    const t = nodeTarget();
    if (t) return t.node ? { node: t.node, path: t.path } : null;
    const src = record()?.source;
    return target().kind === "deliverable" && src?.kind === "node" && src.node && !isRelease() ? { node: src.node, path: src.path } : null;
  };
  const nativeFiles = desktopFilesAvailable();
  const localNode = () => (nativeFiles ? (localSource()?.node ?? "") : "");
  const onThisComputer = nativeFiles ? localNodeOr(localNode, useThisComputer(localNode)) : () => false;
  /** The file is on this computer, by an absolute path, in the desktop app: the shell opens, shows and drags it itself. */
  const local = () => nativeFiles && onThisComputer() && isLocalAbsolutePath(localSource()?.path);
  /** A deliverable's file on this computer is the file as it is now: only the head (or a live file) is it. */
  const localIsShown = () => {
    if (nodeTarget()) return true;
    const head = record()?.head_revision ?? null;
    const rev = view()?.revision?.id ?? null;
    return !rev || rev === head;
  };
  // A deliverable's own machine is asked only where it is this computer: a card in a browser never reads volumes for it.
  const revealNode = () => nodeTarget()?.node ?? (local() ? localSource()!.node : null);
  const reveal = useReveal({ node: revealNode, machine: () => machineName(revealNode()), thread: () => nodeTarget()?.thread ?? null, local });
  const onReveal = () => {
    if (props.onReveal) return props.onReveal;
    const t = nodeTarget();
    if (!t) {
      const src = local() ? localSource() : null;
      return src && reveal.can(src.path) ? () => void reveal.run(src.path) : undefined;
    }
    return t && reveal.can(t.path) ? () => void reveal.run(t.path) : undefined;
  };
  /** Open in default app: a file on this computer in the desktop app, as it is now (never a release). */
  const onOpenDefault = () => {
    const src = local() && localIsShown() && !isRelease() ? localSource() : null;
    if (!src) return undefined;
    return () =>
      void openDefaultLocalFile(src.path).then((why) => {
        if (why) toast({ text: tr("deliverables.open.notOpened", { why, name: record()?.name ?? tr("deliverables.open.theFile") }), tone: "fault" });
      });
  };
  /**
   * What the bar's drag handle drags out (the desktop app): the file where it is on this computer, else the revision
   * shown, staged from the hub first. A release is never dragged.
   */
  const dragOut = createMemo((): DragOut | null => {
    if (!nativeFiles || isRelease()) return null;
    const r = record();
    const v = view();
    if (!r || !v) return null;
    const src = localSource();
    if (src && local() && localIsShown()) return { kind: "local", path: src.path, name: r.name };
    const rev = v.revision ?? null;
    const t = target();
    // A file still on this device (a composer's chip) is no file anywhere yet: nothing to drag out.
    if (t.kind === "local") return null;
    // A page dragged once its words are here, by a name with an ending; a provider's document with no revision has no
    // bytes the hub holds; a line whose stream the shell cannot fetch stages nothing.
    if (t.kind === "page" && !pageBlob) return null;
    if (r.source?.kind === "provider" && !r.head_revision && !rev) return null;
    if (!stagesForDrag()) return null;
    const name = t.kind === "page" && !/\.[A-Za-z0-9]{1,8}$/.test(r.name) ? `${r.name}.md` : r.name;
    const key = t.kind === "node" ? `node:${t.node ?? ""}:${t.path}` : t.kind === "artifact" ? `att:${t.attachment}` : t.kind === "page" ? `page:${t.page}` : `dlv:${r.id}:${rev?.id ?? "live"}`;
    return { kind: "stage", key, name, from: mintedStage((read) => mint(rev, "attachment", { stopped: read.stopped }, read.most)) };
  });

  /**
   * The machine the file is on, by name, for the reader's trouble ("Home server is offline", never "The machine is
   * offline"): a file on a machine (Files), or a deliverable whose source is one.
   */
  const troubleMachine = () => {
    const src = record()?.source;
    return machineName(nodeTarget()?.node ?? (src?.kind === "node" ? src.node : null)) || null;
  };

  // A card never reads on a timer (above), so one that failed because its machine was away reads again once that
  // machine is back, as its words say ("It shows again once the machine is back", `loadErrorMessage`). The hub's health
  // is watched only while a card waits so, behind what it is to draw (`behindMint`): with nothing drawn, or still
  // showing an older revision whose new head's mint failed (it shows that revision, not the words, and mints the head
  // once its machine is back, `#24949` N3); a card whose machine is not known reads again when any machine comes back
  // (`#24173`). Its first look follows away, so a machine already up by then is back (`cardBack`, `#24614`).
  const cardWaits = createMemo(() => isCard() && behindMint(mintKey(), view()) && machineAway(failed()));
  const health = useRow("health", () => (cardWaits() ? "workspace" : null));
  /** The machines up while a card waits, as words (`machinesUp`): its own alone when known (or none), else every one up. */
  const cardMachinesUp = createMemo<string | null>(() => {
    if (!cardWaits()) return null;
    const src = record()?.source;
    return machinesUp(health()?.places, nodeTarget()?.node ?? (src?.kind === "node" ? src.node : null));
  });
  const cardEdge = cardBack();
  createEffect(cardMachinesUp, (up) => {
    if (cardEdge.step(up)) void readAll();
  });

  /**
   * What the reader's trouble says of the file, and its Download where one may still land (`troubleDownloads`). `named`:
   * whether the bar over it names the file already.
   */
  const troubleFile = (why: string, named: boolean): TroubleFile | null => {
    const r = record();
    if (!r) return null;
    return {
      name: named ? null : r.name,
      kind: stateKind(),
      size: wanted()?.byte_size ?? null,
      // Read as it is drawn: a host's `fallback` is called once, and its Download still dims while the file is read.
      get busy() {
        return downloading();
      },
      ...(troubleDownloads(why) && !isRelease() && !live()
        ? {
            onDownload: () => void downloadSaid(),
          }
        : {}),
    };
  };
  /** Download where no surface is mounted to say why it failed. */
  const downloadSaid = () => {
    const name = untrack(record)?.name ?? tr("deliverables.open.thisFile");
    return download().catch((e: unknown) => didNotDownload(name, e));
  };

  /**
   * Opening, or why it did not open: a skeleton, the reader's trouble (outside a card), or a card's compact words. A
   * card's crop is inert (its whole crop opens the file), so its words carry no Retry it could never press.
   */
  const stateBody = () => (
    <Show
      when={failed()}
      fallback={
        <Show
          when={cancelled()}
          fallback={
            <Streaming
              name={stateName()}
              progress={opening()}
              onCancel={cancelOpening}
              inline={props.placement === "inline"}
              wait={
                <div class="dlv-state" role="status" aria-label={tr("deliverables.pr.opening")}>
                  <span class="dlv-skel" />
                  <span class="dlv-skel" />
                  <span class="dlv-skel" />
                </div>
              }
            />
          }
        >
          {(c) => <FileTile kind={stateKind()} icon={stateIcon()} size={c().size ?? wanted()?.byte_size ?? null} action={{ label: tr("deliverables.open.loadFile"), run: retry }} download={isRelease() ? undefined : { run: () => void downloadSaid(), busy: downloading }} />}
        </Show>
      }
    >
      {(why) =>
        props.fallback ? (
          props.fallback(why(), retry, troubleFile(why(), props.placement !== "inline"))
        ) : props.placement !== "inline" ? (
          <ReaderTrouble why={why()} machine={troubleMachine()} reason={deliverableReason(why())} file={troubleFile(why(), true)} onRetry={retry} />
        ) : tooLargeHere(why()) ? (
          // More than a card reads, or its hub's own limit: what the file is and how large, never an error.
          <FileTile kind={stateKind()} icon={stateIcon()} size={wanted()?.byte_size ?? null} inline />
        ) : (
          <div class="dlv-state dlv-trouble" role="alert">
            <p>{loadErrorMessage(record()?.name, why())}</p>
          </div>
        )
      }
    </Show>
  );
  const stateName = () => record()?.name ?? (props.nameHint || props.siblings?.name || tr("deliverables.deliverable"));
  /** What the file is, in a word: its extension, else its type. */
  const stateKind = () => {
    const r = record();
    return (r && deliverableExt(r).toUpperCase()) || r?.media_type || tr("deliverables.file");
  };
  const stateIcon = () => iconOf({ name: stateName(), kind: "file" });
  /** The branch drawn below, in its order: the surface once read and shown, else its trouble, else its skeleton. */
  const viewPhase = createMemo<DlvViewPhase>(() => (record() && view() ? "ready" : failed() ? "failed" : "opening"));
  createEffect(viewPhase, (ph) => {
    props.onPhase?.(ph);
  });

  /** The step that had the focus in the bar standing in, as it went: the file's own bar puts it back (a plain open too). */
  let stepLeft: HeldStep | null = null;
  const siblings = createMemo((): FileSiblings | null | undefined => {
    const among = props.siblings;
    return (
      among && {
        ...among,
        // Where the focus was last is newer than the step the file was reached by; a pointer's still goes to the name.
        heldStep: (done) => {
          const by = among.heldStep?.(done) ?? null;
          const left = stepLeft;
          if (done) stepLeft = null;
          return by?.by === "pointer" ? by : (left ?? by);
        },
      }
    );
  });

  /**
   * Opening, cancelled or failed: the state under the surface's own bar, so the way out and the way along the files are
   * where they will be once the file is drawn. A card has no bar: its state alone.
   */
  return (
    <Show
      when={record() && view()}
      fallback={
        <Show when={props.placement !== "inline"} fallback={stateBody()}>
          <DeliverableStateShell
            placement={props.placement}
            name={stateName()}
            appSidebar={props.appSidebar}
            // No surface is drawn yet: there is no close step to run.
            onClose={props.onClose}
            closeLabel={props.closeLabel}
            siblings={siblings()}
            onStepLeft={(step) => (stepLeft = step)}
          >
            {stateBody()}
          </DeliverableStateShell>
        </Show>
      }
    >
      <ProviderHostContext value={{ status: provStatus, pull: () => void pull(false), busy: provBusy }}>
      <DeliverableSurface
        deliverable={record()!}
        revision={view()!.revision}
        fileUrl={view()!.address.url}
        placement={props.placement}
        onPlacementChange={props.onPlacementChange}
        theme={mode() === "paper" ? "light" : "dark"}
        me={surfaceMe()}
        notes={bridged() ?? notes()}
        latestSeq={head()?.seq}
        proposedCount={proposedCount()}
        pin={props.pin ?? null}
        thread={thread()}
        sendCommand={isDeliverable() ? sendNoting : bridgedSend()}
        replyKey={replyKeyOf(noteSinkNow())}
        attachmentsEnabled={isDeliverable()}
        compare={before()}
        canCompare={isDeliverable() && hasCompare(revisions(), proposedCount())}
        onClose={props.onClose}
        closeKeeps={props.closeKeeps}
        onSteer={thread() ? steer : undefined}
        onOpenThread={props.onOpenThread}
        remintFileUrl={remint}
        onDownload={isRelease() ? undefined : download}
        downloading={downloading()}
        line={link()}
        saveSink={sink()}
        memberName={memberName()}
        edits={edits()}
        onEditsReturned={(rev, seq) => {
          const r = untrack(record);
          if (r) markEditsReturned(r.id, rev, seq);
        }}
        // A provider's document is revised in its provider, never uploaded over here (`#19158` m6); a release is
        // published again.
        onUploadRevision={sink() && !isProvider() && !isRelease() ? uploadRevision : undefined}
        authorName={author}
        revisions={revisions()}
        onPickRevision={props.onPickRevision}
        note={props.note}
        notesOpen={props.notesOpen}
        context={props.context as SurfaceContext | undefined}
        closeLabel={props.closeLabel}
        besideLabel={props.besideLabel}
        pinned={props.pinned}
        delivered={props.delivered}
        standalone={props.standalone ?? !thread()}
        onStartThread={props.onStartThread ?? startThread}
        foot={props.foot}
        trayMount={props.trayMount}
        cue={props.cue}
        signature={
          <Show when={signature()}>
            {(sig) => <DeliverableSignatureBadge status={sig()} project={record()?.project ?? null} />}
          </Show>
        }
        onOpenInFiles={props.onOpenInFiles}
        filesInBar={props.filesInBar}
        onCopyPath={props.onCopyPath}
        onCopyLink={props.onCopyLink}
        onReveal={onReveal()}
        revealLabel={props.onReveal ? props.revealLabel : reveal.label()}
        onOpenDefault={onOpenDefault()}
        dragOut={dragOut()}
        canShowBeside={props.canShowBeside}
        onSaid={props.onSaid}
        sidebarPin={props.sidebarPin}
        siblings={siblings()}
        appSidebar={props.appSidebar}
        onToggleSidebarPin={props.onToggleSidebarPin}
        onRestore={props.onRestore}
        onUnpinSidebar={props.onUnpinSidebar}
        sidebarActions={props.sidebarActions}
        onSidebarAction={props.onSidebarAction}
        closeCheck={props.closeCheck}
        saveCheck={props.saveCheck}
        pendingCheck={props.pendingCheck}
        adapter={live() ? providerAdapter : undefined}
        providerBadge={provBadge()}
        providerBar={
          isProvider()
            ? () => (
                <ProviderBar
                  doc={provDoc()}
                  status={provStatus()}
                  mode={live() ? "live" : "synced"}
                  onMode={(m) => setProvMode(m)}
                  onPull={(force) => void pull(!!force)}
                  onPush={() => void push()}
                  busy={provBusy()}
                  error={provError()}
                  canSync={!record()!.archived}
                />
              )
            : undefined
        }
      />
      </ProviderHostContext>
    </Show>
  );
}

export default DeliverableView;
