// The composer (board 9a): row one is for writing; while a turn runs, Send
// gives the words to the running turn (steer) and Queue holds them for the
// next. A turn waiting in the queue for a slot is not running: Send gives it
// the words as a message, which the hub hands to that turn when it starts.
// Queued messages are a strip joined to its top, as T3 draws them.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack, onSettled } from "solid-js";
import { Portal, type JSX } from "@solidjs/web";
import { newThreadRow } from "@pill/sync";
import type { Json, Row } from "@pill/sync";
import { lineReady, send, status, the, useHealth, usePage, usePicksLoaded, useRow, useRowsLoaded } from "../sync";
import { sendSaid } from "../shell/sendSaid";
import { needsPinOnReply, noteJoined } from "./messageable";
import { effectiveThreadRole, inheritedTarget, placeWaitsOnRole, projectHiveRole } from "./execLocation";
import { forgetPendingCreate, notePendingCreate, pendingCreate } from "./pendingCreate";
import { firstTitle } from "./firstTitle";
import type { FirstMessage } from "./firstTitle";
import { titleNow } from "../attach/entities";
import { composerLeft, composerTravels } from "./composerTravel";
import { STILL_SENDING, UNREACHED, watchSlowSend } from "./slowSend";
import type { SlowSend } from "./slowSend";
import { MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/solid/menu";
import { PaneMenu as Menu } from "./PaneMenu";
import {
  TriggerMenu,
  TriggerMenuContent,
  TriggerMenuGroup,
  TriggerMenuGroupLabel,
  TriggerMenuItem,
  TriggerMenuList,
  TriggerMenuStatus,
  createTriggerMenuController,
} from "@ui-sdk/solid/trigger-menu";
import { mentionsIn, modelCandidates, projectCandidates, prunePicks, roleCandidates, tagPlaces } from "./mentions";
import type { Candidate, Mention } from "./mentions";
import { brief, go, phone, place, setBrief } from "../route";
import type { Brief } from "../route";
import { HELD_AS_SECRET, editBackFor, leadFor, newThread, outgoing, sendWhenUploaded, takeEditBack, waitsBehind } from "./uploadSend";
import type { OutgoingInput } from "./uploadSend";
import { UploadStrip } from "./UploadSend";
import { accountsKnownOf, byPath, turnInput } from "./turnInput";
import { authOn } from "./modelHarnesses";
import { routingRead, sourcesOn } from "../settings/sourcesOn";
import type { CarriedFile } from "./turnInput";
import { hasFeature } from "../features";
import { chineseOffered } from "../i18n/offered";
import { useModel } from "../model";
import { plainNoticeChips } from "../attach/noticeRef";
import { plainViewChips, viewRefOffered } from "../attach/viewRef";
import { RefIcon } from "../attach/RefMark";
import { briefHead, dropKeptTail, keepBriefTail, mayCarryBrief, stripBriefContext, withBrief, withKeptTail } from "./brief";
import { keptRows, peek } from "./keptRows";
import { queuedParts, resigned } from "./spoken";
import { BriefHeader } from "./BriefHeader";
import { dictatedOf, draftMoves, draftOf, draftedThreads, keepDictated, keepDraft, newDraftKey, onDraftFlush } from "../drafts";
import { TYPING_MS, flushDraftSync, holdDraftSync, sentDraft } from "../draftSync";
import { Ic, Pg, ProjectIcon, cap, str } from "../ui";
import { StaticAvatar } from "../board/RoleBotAvatar";
import { hiveSeed } from "../board/pillPal/traits";
import { Picker } from "./Picker";
import { NoModel, connectWords, noModelWords } from "./NoModel";
import { rememberModel, useStartModel } from "./startModel";
import { handOff, handingOff, headedTo, onceHandedOff } from "./handingOff";
import { givenBefore, waitingWords } from "./waitingWords";
import { announce } from "../shell/Announcer";
import type { Choice } from "./Picker";
import { createdOn, effectiveEffort, effectiveSpeed, handoffOf, shownChoice, unaskedSpeed } from "./effortChoice";
import { speedsOf } from "./pickRows";
import { usePickerData } from "./pickerData";
import { useSharedRows } from "./sharedRows";
import { onPark, onUnpark, pageFocus, useParked, whileShown } from "./parked";
import { marksUntouched, underFile } from "./besideFocus";
import { shownHarness } from "../kit/modelPick";
import { Bolts } from "../kit/ModelPicker";
import { fallbacksOf } from "../settings/effortPick";
import type { SetWith, SpeedWith } from "./effortChoice";
import { useChosenThreads, useThreadReaching } from "../settings/reachRows";
import { citeGroupsOf, citeWaits, heldOrder, isCiteKey } from "./citable";
import type { Cite, CiteGroup } from "./citable";
import { VoiceButton } from "../dictation/VoiceButton";
import { dictatingIn, useVoiceHost } from "../dictation/voiceHost";
import { VoiceComposerBar } from "../dictation/VoiceComposerBar";
import { DictatedMark, DictatedPill } from "../dictation/DictatedBadge";
import { cancel as cancelDictation, clearSaid, detach as detachDictation, said as dictationSaid, stopAndDetach } from "../dictation/record";
import type { DictationHandle } from "../dictation/record";
import { signedIf } from "../dictation/signature";
import { readInterleavedCitations, withCitations } from "../dictation/cite";
import type { Citation } from "../dictation/cite";
import { citesFor, clearCites, dropCite, restoreCites } from "./cites";
import { flushNoteEdits, persistNoteEdits } from "./NoteEditCard";
import { AttachedChips, carriesChips } from "../attach/Chips";
import { FileInput, FileInputTrigger, createFileInputController } from "@ui-sdk/solid/file-input";
import { clearAttached, dropSent, notesFor, refsFor, restoreAttached } from "../attach/batch";
import { attachReason, choicesOf, isAssistantThread, mayCarryAttached, placeShown, plainReason, previewAttached, readAttached, sendArgs } from "../attach/format";
import { mayCarryDictated, mayCarryInline } from "../attach/format";
import type { InlineCarried, PendingNote, PendingRef } from "../attach/format";
import { carriesOurs, carriesRef, clearOwnDrag, readRef, refDropTarget } from "../attach/drag";
import { RichEditor } from "./RichEditor";
import { filesOf } from "../attach/pastedFiles";
import { takeStrayPastes, usedLast } from "./strayPaste";
import type { PasteTaker } from "./strayPaste";
import type { EditorApi } from "./RichEditor";
import { carried as carriedBy, refChip, vaultChip, vaultsAsLinks, withoutVaultChips } from "./composerModel";
import { holdComposer, registerComposer } from "./composerHold";
import type { HeldComposer } from "./composerHold";
import { openVaultAdd } from "../settings/vaultAddState";
import { later, nothing } from "../kit/later";
import { hubUpdating } from "../shell/Updating";
import { MODIFIERS, focusGivenBack, watchKeysTaken } from "./keysTaken";
import { MODAL } from "../shell/whatsNewState";
import { holdReload } from "../shell/unsaved";
import { focusLost, focusQuietly, holdUndo, openedByKey, pressRaisesKeyboard } from "../shell/focusBack";
import { isApplePlatform } from "../shell/newShortcut";
import { openSystem } from "../settings/state";
import { useAuthOf } from "../settings/accountsRead";
import { useHubSetup } from "../shell/hub";
import {
  awayOf,
  behindQueued,
  droppedHere,
  drawnAsSent,
  heldForUpload,
  isInlineQueued,
  predictedHere,
  projectArchivedOf,
  sentCarrying,
  sentForUpload,
  sentHere,
  sentFirst,
  sentNow,
  steerAttached,
  steerFallsBack,
  steerResent,
  steeredNow,
  takesNow,
  unsent,
  untouched,
} from "./pending";
import { giveBack, givenBack, pickOf, tookBack } from "./takeBack";
import { noteSendError, sendErrorFor, tookSendError } from "./sendError";
import { plainOf, unsaidRefs } from "../attach/userText";
import { canRetarget, steerOf } from "./queuedSteer";
import { queuePlan, runOnPick, sameTarget, sendRuns, sourceWaits, stampOf, steersInto, switchChip, switchLabel, tailTarget, targetLabel, targetOf, targetTook, wireTarget } from "./handoffHints";
import type { ExecutionTarget, QueueStep, SendHow, Target } from "./handoffHints";
import { clampTop, hubPlace, movable, reorder, slotAt, stepTo } from "./queuedOrder";
import type { Pending, SteerAnswer } from "./pending";
import { shouldQueueOnEnter, shouldSubmitOnEnter, useTouchOnlyPointer } from "./composerKeys";
import { isStopping, requestStop } from "./stopping";
import { SecretComposerGuard, calmSecretGuard, guardSecretWords } from "./SecretComposerGuard";
import { fillSecretInThread, handOverToAsk, hasOpenSecret, secretAskBlocked } from "../asks/secretFill";
import { looksSecret } from "../asks/secretGuard";
import { openAsk } from "../asks/openAsk";
import { Kbd } from "../kit/Button";
import { TOAST_HOST, dismissToast, toast } from "../kit/Toast";
import { IDLE, browsing, draftAfterMove, historyBlocked, historyKey, historyMoved, mayEnter, movesCaret, prependOlder } from "./composerHistory";
import type { HistoryState, Step } from "./composerHistory";
import { onSlashRegistryChange, scoreSlash, slashCommands, slashSaid } from "./slash/registry";
import type { SlashCommand, SlashContext, SlashEffects } from "./slash/registry";
import { linesWord, snippetScope, snippetsOf } from "./slash/snippets";
import type { Snippet } from "./slash/snippets";
import type { SnippetStart } from "./slash/SnippetModal";
import { addPaste, changePaste, clearPastes, ensurePastesInDraft, expandInlinePastes, forgetPastes, heldDraft, holdDraft, holdSentPastes, isSmartPaste, makePaste, normalizeLines, pasteChipFor, pasteMetrics, pasteOf, pastesFor, pastesIn, pruneOrphanPastes, restorePastes, takePastes } from "./smartPaste";
import type { SmartPaste } from "./smartPaste";
import { pastesToSend } from "./pasteSend";
import { sentPastesAsTokens } from "./sentPaste";
import type { PasteWords } from "./sentPaste";
import { PasteModal } from "./PasteModal";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/composer";
import type { Key } from "../i18n/types";
import "../design/composer-superpowers.css";

/** The member's past messages as the thread gives them (`HistoryPage`), and the long pastes their chips name. */
interface PastMessages {
  items: readonly string[];
  oldestSeq: number | null;
  pastes?: readonly PasteWords[];
}

/** What a `/` list row stands for: a command (`cmd:`), a snippet (`snip:`) or the snippets' own actions (`act:`). */
const SLASH_SNIPPETS = "act:snippets";
const SLASH_SAVE_DRAFT = "act:save-draft";
/** The `/` list's filter and rank: a row's slug or words starting with, or holding, what follows the `/` (`scoreSlash`). */
const slashFilter = (item: { label?: string; keywords?: readonly string[] }, query: string): number =>
  scoreSlash({ slug: (item.label ?? "").toLowerCase(), title: item.keywords?.[0] ?? "", keywords: item.keywords?.slice(1) ?? [] }, query);
/** A `/` row as the menu holds it (its data, filtered by the menu before anything is drawn). */
type SlashItem = { value: string; label: string; keywords: string[] };
type SlashData = { type: "group"; label: string; items: SlashItem[] }[];

/** The `/vault` list: fetched after the first screen (`App.tsx`), its marks and the vault's with it. */
export const VaultPicker = later(() => import("./slash/VaultPicker"), "VaultPicker", nothing);
/** The Snippets sheet, fetched as that list is. */
export const SnippetModal = later(() => import("./slash/SnippetModal"), "SnippetModal", nothing);

// A deliverable's notes that did not go to the thread Start made: they stay on the file, as drafts and queued replies.
const notesNotSent = () => t("composer.box.notesLost");
/** What a send says of itself, as it is drawn: the two a slow one is known by keep their English (`slowSend.ts`). */
const sentSaid = (words: string): string => (words === UNREACHED ? t("composer.pending.noHub") : words === STILL_SENDING ? t("composer.pending.slow") : words);
/** What the @ list's groups are called, by the English `citable.ts` tells them by. */
const CITE_SAYS = { Threads: "composer.picker.threads", Outcomes: "composer.picker.outcomes", Tasks: "composer.picker.tasks", Views: "composer.picker.views" } as const satisfies Record<string, Key>;
const citeSaid = (label: string): string => (Object.hasOwn(CITE_SAYS, label) ? t(CITE_SAYS[label as keyof typeof CITE_SAYS]) : label);
const runOn = (target: Target): string => t("composer.box.runOn", { target: targetLabel(target) });

/** Words with each chip's token said as its name (a queued message on one line). */
function chipWords(text: string): string {
  // The composer's own tokens and the hub's links alike (`[thread: "Title" (thr_…)](pill-ref://…)`), by their names.
  return plainOf(text);
}

/**
 * Whether a queued message was dictated: its own words end with the signature (`dictation/signature.ts`), before any
 * brief it carries (`queuedParts`) and the comments and references listed after it all. `allowBrief`: whether it may
 * carry one (`mayCarryBrief`); one that may not is read whole. `allowAttached`: whether it may carry a `pill-attached`
 * block (`mayCarryAttached`); one that may not is read with any such block as its words. `allowDictated`: whether it
 * may carry the signature at all (`mayCarryDictated`); one that may not is never dictated.
 */
function dictatedText(text: string, allowBrief = true, allowAttached = true, allowDictated = true): boolean {
  if (!allowDictated) return false;
  const shown = allowBrief ? stripBriefContext(text).shown : text;
  return queuedParts((allowAttached ? readAttached(shown)?.words : undefined) ?? shown).dictated;
}

/** A queued message's words as drawn and edited: its signature read off, before any brief it carries (`queuedParts`). */
function unsigned(text: string): string {
  const p = queuedParts(text);
  return `${p.words}${p.tail}`;
}

/**
 * A queued message on one line: its words and the passages it quotes, each where it stands; what it carries said by place, never its block.
 * A dictated one's signature is never shown: the row carries the dictated mark instead. What goes unseen with a brief
 * (`stripBriefContext`) is the agent's: never in the row, its title, its menu or its label. `allowBrief`: whether it may
 * carry one (`mayCarryBrief`): one a channel brought in, or another sender's, is said whole, its every word in the row.
 * `allowAttached`: whether it may carry a `pill-attached` block (`mayCarryAttached`): one that may not is drawn with
 * any such block as its words. `allowInline` (`mayCarryInline`): one that may not keeps every token, link and id as
 * written, never said as a name. A reference listed after the words is said only when they do not name it in place
 * (`unsaidRefs`), so one cited inline is said once. `allowDictated` (`mayCarryDictated`): one that may not keeps its
 * signature as words.
 */
function plain(full: string, allowBrief = true, allowAttached = true, allowInline = true, allowDictated = true): string {
  const text = allowBrief ? stripBriefContext(full).shown : full;
  const a = allowAttached ? readAttached(text) : null;
  const words = (s: string) => (allowInline ? chipWords(s) : s.replace(/\s+/g, " "));
  const own = (s: string) => (allowDictated ? unsigned(s) : s);
  if (a) return [words(own(a.words)).trim(), ...a.notes.map((n) => placeShown(n.anchor)), ...(allowInline ? unsaidRefs(own(a.words), a.refs) : a.refs).map((r) => r.title), ...(a.events.length ? [choicesOf(a.events.length)] : [])].filter(Boolean).reduce((x, b) => (x ? t("composer.box.and", { a: x, b }) : b), "");
  return readInterleavedCitations(own(text))
    .map((p) => (p.kind === "cite" ? `${t("composer.box.quoted", { q: p.excerpt })}${p.comment ? ` ${p.comment}` : ""}` : words(p.text).trim()))
    .filter(Boolean)
    .join(" ");
}

/** Queue's key, as this machine writes it. */
const QUEUE_KEYS = isApplePlatform() ? "\u2318\u21E7\u21B5" : "Ctrl+Shift+Enter";
/** How long a phone's composer keeps its controls open once the words let the focus go. */
const REST_AFTER_MS = 300;
/** How long after a send a press on Stop is still that send's second tap. */
const STOP_AFTER_SEND_MS = 600;

/** How far a pointer goes before a press on a queued row becomes a drag (a click or a tap stays one). */
const DRAG_SLOP = 4;
/** How near the list's top or bottom edge a dragged row scrolls it, and how far it scrolls a frame at most. */
const SCROLL_EDGE = 24;
const SCROLL_STEP = 8;
/** How long the strip holds the order a move drew when the queue never comes to draw it (the hub refused it). */
const SETTLE_MS = 600;
/** How long a grip moved by keyboard has its focus put back once its row is drawn in its new place. */
const REFOCUS_MS = 1500;

/** A press on a queued row, and once it has moved, the drag it became. */
interface Press {
  id: string;
  pointer: number;
  /** The pointer's kind: `mouse`, `pen` or `touch`. */
  type: string;
  /** What took the press: the grip, or the row itself (a mouse or a pen). */
  el: HTMLElement;
  /** The list it is followed in as it scrolls (the one the listener was put on, so it is taken off the same). */
  list: HTMLElement | null;
  y: number;
  dragging: boolean;
  /** Where in the row the pointer took it, and the row's height (measured as the drag starts). */
  grab: number;
  height: number;
  top: number;
  slot: number;
}

/** Two orders of the same rows, whatever their order. */
const sameRows = (a: readonly string[], b: readonly string[]) => a.length === b.length && [...a].sort().join(" ") === [...b].sort().join(" ");

function Queued(props: {
  thread: string;
  items: Row[];
  all: Row[];
  editing: string | null;
  running: boolean;
  /** Where the running turn runs: a message queued for another harness, model or effort is never sent now into it. */
  runningTarget: Target;
  /** The thread row's revision: a retarget is looked at once the queue is drawn at or past the revision that took it. */
  rev: number;
  /** Each queued message's place in the line (`queuePlan`), by its id: where the line switches target. */
  plan: Map<string, QueueStep>;
  /** What the composer's picker names now: a queued message can be moved onto it. */
  pick: Target | null;
  /** A harness's own picture, where the hub keeps one: a switch's chip wears the mark the composer's chip does. */
  iconOf: (harness: string | null | undefined) => string | null;
  onEdit: (m: Row) => void;
  /** Send now taken by the running turn: the reader's own say, as a Send is (the thread goes to its end). */
  onSent?: () => void;
}): JSX.Element {
  // Folded until it is opened (T5): its head says how many wait, and what goes next.
  const [open, setOpen] = createSignal(false);
  // Under a finger a row ends in one More, as a phone's: three 44px controls a row leave a tablet's message no room.
  const touchOnly = useTouchOnlyPointer();
  const inMenu = () => phone() || touchOnly();
  // What the strip draws for a drag: the row lifted, its top in the list, and the slot it would land in.
  const [drag, setDrag] = createSignal<{ id: string; top: number; height: number; slot: number } | null>(null, { ownedWrite: true });
  // The order a move just drew, held (grid order, no row moved in the page) until the queue draws it: the queue's
  // answer comes from the sync worker a task or more after the release, and the old order must not show meanwhile.
  const [settled, setSettled] = createSignal<string[] | null>(null, { ownedWrite: true });
  let list: HTMLOListElement | undefined;
  // Read and written as the pointer moves, never through a signal (a signal's write is read back only once flushed).
  let press: Press | null = null;
  let lastY = 0;
  let scrolling = 0;
  let swallowClick = false;
  let settleTimer = 0;
  const shownIds = () => props.items.map((m) => str(m.id));
  const allIds = () => props.all.map((m) => str(m.id));
  const canMove = (m: Row) => props.items.length > 1 && movable(m, props.editing);
  // Into the running turn, with the files it carries (`steerOf`): taken out of the queue only once the turn has it, so
  // a steer refused (the turn ended, a tag no longer stands, a file no longer kept) leaves the message where it was.
  const now = async (m: Row) => {
    const steer = steerOf(props.thread, m, props.runningTarget);
    if (!steer) return;
    const a = await send(steer.name, steer.args).answer.catch(() => null);
    if (!a?.ok) return;
    sendSaid("thread.queued_cancel", { thread: props.thread, message: str(m.id) }, t("composer.box.notUnqueued"));
    props.onSent?.();
  };
  const canSteer = (m: Row) => props.running && !!steerOf(props.thread, m, props.runningTarget);
  // Edited back into the composer as its words alone: never one carrying comments or references (its words would drop
  // them), nor the device's own copy of one sent with what it carries (`carries`), on its way to the hub, whose uploads
  // and references the hub has not kept yet.
  // Nor any of the device's own copies (`local`): the hub gives the message an id of its own, and an edit named by this one
  // is refused, its words lost. The button comes with the hub's row.
  const editable = (m: Row) => m.local !== true && m.carries !== true && !(mayCarryAttached(m) && readAttached(str(m.text)));
  // Where a queued message runs, moved (`thread.queued_edit` with its words as they are, so nothing it says is lost):
  // onto the picker's target, or back to wherever the line runs before it (none). Only the member's own words from the
  // app: an edit forgets a joined channel message's parts (`via_parts`), and one carrying comments or references is sent
  // as it is. Only a row the hub keeps, never a local one not yet confirmed: a retarget names it by its id.
  const retargetable = (m: Row) => canRetarget(m);
  const pickFor = (m: Row): Target | null => {
    return runOnPick(props.pick, props.plan.get(str(m.id))?.at, retargetable(m));
  };
  // A menu's "Run on" pick, read again as it is chosen: a hub update while the menu was open can leave nothing to pick
  // (the row now runs there, or is no longer the member's to move), and a pick of none must never clear its target.
  const pickInto = (m: Row) => {
    const t = pickFor(m);
    if (t) void retarget(m, t);
  };
  // Each message's latest retarget the hub took, by the revision it took it at: looked at once the queue is drawn at
  // that revision or past it, never on a clock. A hub that keeps the words and drops the target is said, never left
  // silent; a later retarget of the same message takes the earlier one's place, so only the newest is ever judged.
  const [checking, setChecking] = createSignal<ReadonlyMap<string, { token: number; asked: ExecutionTarget | null; rev: number }>>(new Map(), { ownedWrite: true });
  let retargets = 0;
  const latest = new Map<string, number>();
  const retarget = async (m: Row, to: Target | null) => {
    const id = str(m.id);
    const token = ++retargets;
    const asked: ExecutionTarget | null = to ? wireTarget(to) : null;
    latest.set(id, token);
    const a = await send("thread.queued_edit", { thread: props.thread, message: id, text: str(m.text), execution_target: (asked ?? null) as unknown as Json }).answer.catch(() => null);
    if (latest.get(id) !== token) return;
    if (!a?.ok) return void toast(plainReason((a as { reason?: unknown } | null)?.reason, t("composer.box.switchLost")));
    setChecking((was) => new Map(was).set(id, { token, asked, rev: Number((a as { rev?: unknown }).rev) || 0 }));
  };
  createEffect(
    () => ({ rev: props.rev, all: props.all, checking: checking() }),
    ({ rev, all, checking: now }) => {
      if (!now.size) return;
      const done: string[] = [];
      for (const [id, c] of now) {
        if (latest.get(id) !== c.token) {
          done.push(id);
          continue;
        }
        if (rev < c.rev) continue;
        done.push(id);
        const kept = all.find((q) => str(q.id) === id);
        if (kept && !targetTook(targetOf(kept), c.asked)) toast(t("composer.box.switchOld"));
      }
      if (done.length) setChecking((was) => {
        const next = new Map(was);
        for (const id of done) next.delete(id);
        return next;
      });
    },
  );
  // The order a move just sent will draw, until the strip draws it (or anything else changes the queue): a second
  // step pressed before the first is drawn builds on the first, not on the order the strip still shows.
  let expect: { all: string[]; shown: string[] } | null = null;
  /** Nothing expected any more: the strip draws the queue as it is. */
  function letGo() {
    clearTimeout(settleTimer);
    settleTimer = 0;
    expect = null;
    setSettled(null);
  }
  // Said by the app's announcer, never a live region in the strip (it would keep the composer live behind a modal); the
  // announcer draws each anew, so a second move to the same place is heard too.
  const say = (words: string) => announce(words);
  /** Tells the hub `id` goes to `to` among the rows shown, worked out against the whole queue at this moment. */
  const moveTo = (id: string, to: number, shown = shownIds()): boolean => {
    const all = expect?.shown.join(" ") === shown.join(" ") ? expect.all : allIds();
    const place = hubPlace(all, shown, id, to);
    if (place === null) return false;
    sendSaid("thread.queued_move", { thread: props.thread, message: id, to: place }, t("composer.box.notMoved"));
    const next = reorder(shown, id, to);
    const rest = all.filter((x) => x !== id);
    rest.splice(Math.min(place, rest.length), 0, id);
    expect = { all: rest, shown: next };
    clearTimeout(settleTimer);
    setSettled(next);
    settleTimer = window.setTimeout(letGo, SETTLE_MS);
    say(t("composer.box.movedTo", { n: String(next.indexOf(id) + 1), total: String(next.length) }));
    return true;
  };
  /** The rows as the strip should take them now: as the last move will draw them, else as they are drawn. */
  const orderNow = () => {
    const shown = shownIds();
    return expect && sameRows(expect.shown, shown) ? expect.shown : shown;
  };
  // A grip moved by keyboard is drawn again in its new place, and the page drops the focus of a node it moves: focus
  // follows the grip there until its row is drawn in the order the move asked for with the focus on it. Focus put
  // somewhere else meanwhile, a press anywhere, another move or a while gone by ends the watch.
  let refocus: { id: string; order: string; until: number; frame: number } | null = null;
  function stopRefocus() {
    if (refocus?.frame) cancelAnimationFrame(refocus.frame);
    refocus = null;
    window.removeEventListener("pointerdown", stopRefocus, true);
  }
  const refocusTick = () => {
    const r = refocus;
    if (!r) return;
    r.frame = 0;
    const at = document.activeElement;
    if (performance.now() > r.until || (at && at !== document.body && !list?.contains(at))) return stopRefocus();
    const grip = list?.querySelector<HTMLElement>(`.qg[data-id="${CSS.escape(r.id)}"]`);
    if (grip && at !== grip) grip.focus();
    if (grip && document.activeElement === grip && shownIds().join(" ") === r.order) return stopRefocus();
    r.frame = requestAnimationFrame(refocusTick);
  };
  const keepFocus = (id: string) => {
    stopRefocus();
    refocus = { id, order: orderNow().join(" "), until: performance.now() + REFOCUS_MS, frame: 0 };
    window.addEventListener("pointerdown", stopRefocus, true);
    refocus.frame = requestAnimationFrame(refocusTick);
  };
  const onKey = (e: KeyboardEvent, m: Row) => {
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    if (!canMove(m) || press) return;
    const id = str(m.id);
    const shown = orderNow();
    const to = stepTo(shown.indexOf(id), e.key === "ArrowUp" ? -1 : 1, shown.length);
    if (to !== null && moveTo(id, to, shown)) keepFocus(id);
  };
  // Where the lifted row is now, from the pointer's height and the list's scroll.
  const follow = () => {
    const p = press;
    if (!p?.dragging || !list) return;
    const box = list.getBoundingClientRect();
    const count = props.items.length;
    p.top = clampTop(lastY - box.top + list.scrollTop - p.grab, p.height, count);
    p.slot = slotAt(p.top, p.height, count);
    setDrag({ id: p.id, top: p.top, height: p.height, slot: p.slot });
  };
  // Near the list's top or bottom edge, a drag scrolls the list (four rows show, then it scrolls inside itself).
  const autoScroll = () => {
    scrolling = 0;
    const p = press;
    if (!p?.dragging || !list) return;
    const box = list.getBoundingClientRect();
    const by = lastY < box.top + SCROLL_EDGE ? -Math.min(SCROLL_STEP, box.top + SCROLL_EDGE - lastY) : lastY > box.bottom - SCROLL_EDGE ? Math.min(SCROLL_STEP, lastY - (box.bottom - SCROLL_EDGE)) : 0;
    if (!by) return;
    const was = list.scrollTop;
    list.scrollTop = was + by;
    if (list.scrollTop === was) return;
    follow();
    scrolling = requestAnimationFrame(autoScroll);
  };
  const stop = () => {
    const p = press;
    press = null;
    if (scrolling) cancelAnimationFrame(scrolling);
    scrolling = 0;
    window.removeEventListener("pointermove", onMove, true);
    window.removeEventListener("pointerup", onUp, true);
    window.removeEventListener("pointercancel", onPointerCancel, true);
    window.removeEventListener("contextmenu", onContextMenu, true);
    window.removeEventListener("keydown", onEscape, true);
    window.removeEventListener("blur", cancel);
    if (p) {
      p.list?.removeEventListener("scroll", follow);
      try {
        if (p.el.hasPointerCapture(p.pointer)) p.el.releasePointerCapture(p.pointer);
      } catch {
        /* the row is gone */
      }
    }
    setDrag(null);
    return p;
  };
  // Let go of without moving anything: Escape, the pointer taken away (pointercancel), the window left, the row gone.
  function cancel() {
    const p = stop();
    if (p?.dragging) swallowed();
  }
  function onEscape(e: KeyboardEvent) {
    if (e.key !== "Escape" || !press) return;
    // Escape lets the drag go, and nothing else (an edit in the composer stays).
    e.preventDefault();
    e.stopPropagation();
    cancel();
  }
  // Only the press's own pointer taken away lets it go: another finger's or pen's does not.
  function onPointerCancel(e: PointerEvent) {
    if (press && e.pointerId === press.pointer) cancel();
  }
  // A menu opened mid-press (a right click, Control-click) takes the release with it: the press lets go. A finger held
  // still on the grip opens no menu instead, and drags on.
  function onContextMenu(e: MouseEvent) {
    if (!press) return;
    if (press.type === "touch") return void e.preventDefault();
    cancel();
  }
  function onMove(e: PointerEvent) {
    const p = press;
    if (!p || e.pointerId !== p.pointer) return;
    // A mouse or a pen moving with no button down: its release was lost (outside the window, to a menu). Nothing drags.
    if (e.pointerType !== "touch" && e.buttons === 0) return cancel();
    lastY = e.clientY;
    if (!shownIds().includes(p.id)) return cancel();
    if (!p.dragging) {
      if (Math.abs(e.clientY - p.y) < DRAG_SLOP) return;
      const row = p.el.closest(".qr") as HTMLElement | null;
      if (!row || !list) return cancel();
      const box = row.getBoundingClientRect();
      p.dragging = true;
      p.height = box.height || 32;
      p.grab = p.y - box.top;
      // Lifted from the order the strip draws, a move still on its way included.
      p.slot = orderNow().indexOf(p.id);
      setSettled(null);
      stopRefocus();
      try {
        p.el.setPointerCapture(p.pointer);
      } catch {
        /* the pointer is gone already */
      }
      window.getSelection()?.removeAllRanges();
    }
    e.preventDefault();
    follow();
    if (!scrolling) scrolling = requestAnimationFrame(autoScroll);
  }
  function onUp(e: PointerEvent) {
    const p = press;
    if (!p || e.pointerId !== p.pointer) return;
    lastY = e.clientY;
    if (p.dragging) {
      follow();
      swallowed();
      // Placed by what the queue is as it is dropped: a row gone meanwhile moves nothing. The order it draws is held
      // before the drag lets go, in the same flush: no frame draws the rows as they were between the two.
      if (shownIds().includes(p.id)) moveTo(p.id, p.slot, orderNow());
    }
    stop();
  }
  const down = (e: PointerEvent, m: Row) => {
    if (press || e.button !== 0 || !e.isPrimary) return;
    const target = e.target as Element;
    const grip = target.closest<HTMLElement>(".qg");
    // A finger on the row scrolls the list; only the grip drags it. The row's own buttons stay buttons.
    if (!grip && (e.pointerType === "touch" || target.closest(".qa, button, a, input, textarea"))) return;
    if (!canMove(m)) return;
    // On the row itself a press would select its words: a drag of the row instead.
    if (!grip) e.preventDefault();
    stopRefocus();
    press = { id: str(m.id), pointer: e.pointerId, type: e.pointerType, el: grip ?? (e.currentTarget as HTMLElement), list: list ?? null, y: e.clientY, dragging: false, grab: 0, height: 0, top: 0, slot: 0 };
    lastY = e.clientY;
    window.addEventListener("pointermove", onMove, { capture: true, passive: false });
    window.addEventListener("pointerup", onUp, true);
    window.addEventListener("pointercancel", onPointerCancel, true);
    window.addEventListener("contextmenu", onContextMenu, true);
    window.addEventListener("keydown", onEscape, true);
    window.addEventListener("blur", cancel);
    // The list scrolled under a held row (a wheel, a trackpad): the row stays under the pointer, its slot follows.
    press.list?.addEventListener("scroll", follow, { passive: true });
  };
  // The click a drag ends in is not a click on what it ended over. It comes in the same task as the pointer's release, or
  // never (a finger that moved, a release outside the list): the next task forgets it.
  function swallowed() {
    swallowClick = true;
    setTimeout(() => (swallowClick = false), 0);
  }
  const onClickCapture = (e: MouseEvent) => {
    if (!swallowClick) return;
    swallowClick = false;
    e.preventDefault();
    e.stopPropagation();
  };
  createEffect(
    () => props.items.map((m) => str(m.id)).join(" "),
    () => {
      // Drawn as the last move expects, or the queue changed some other way (a row come or gone): nothing is expected
      // any more. The first of two quick moves drawn while the second is on its way keeps the second's order held.
      const shown = shownIds();
      if (!expect || expect.shown.join(" ") === shown.join(" ") || !sameRows(expect.shown, shown)) letGo();
      // The row lifted gone from the queue (sent, removed, here or elsewhere) while it is dragged: the drag lets go.
      if (press && !shown.includes(press.id)) cancel();
    },
  );
  onCleanup(() => {
    stop();
    stopRefocus();
    clearTimeout(settleTimer);
  });
  return (
    <section class="qs" aria-label={t("composer.box.queuedList")}>
      <button type="button" class="qh num" aria-expanded={open() ? "true" : "false"} onClick={() => (cancel(), letGo(), setOpen(!open()))}>
        <span class="qi">
          <Ic i="i-chev" class="ic s chv" />
        </span>
        <span class="qhl">
          {t("composer.box.queued")} <span class="qn">{props.items.length}</span>
        </span>
        {/* Folded, the line says what goes next: the first message's own words, cut to the line. */}
        <Show when={!open() && props.items[0]}>
          {(m) => (
            <span class="qhp" title={plain(str(m().text), mayCarryBrief(m()), mayCarryAttached(m()), mayCarryInline(m()), mayCarryDictated(m()))}>
              {plain(str(m().text), mayCarryBrief(m()), mayCarryAttached(m()), mayCarryInline(m()), mayCarryDictated(m()))}
            </span>
          )}
        </Show>
      </button>
      <Show when={open()}>
        <ol
          class={{ ql: true, drg: !!drag() }}
          ref={(el: HTMLOListElement) => {
            list = el;
            el.addEventListener("click", onClickCapture, true);
          }}
          style={drag() ? { "--qrh": `${drag()!.height}px` } : undefined}
        >
          <For each={props.items} keyed={(m) => str(m.id)}>
            {(m) => {
              const id = () => str(m().id);
              const lifted = () => drag()?.id === id();
              // While a row is dragged the others make room for it where it would land (grid order: no row is moved
              // in the page, so the dragged one keeps its pointer).
              // Once dropped (or moved by keyboard), the rows keep the new order the same way until the queue draws it.
              const style = () => {
                const d = drag();
                if (d) {
                  if (d.id === id()) return { "--at": String(d.top / d.height) };
                  const at = orderNow()
                    .filter((x) => x !== d.id)
                    .indexOf(id());
                  return { order: String(at >= d.slot ? at + 1 : at) };
                }
                const held = settled();
                if (!held) return undefined;
                const at = held.indexOf(id());
                return { order: String(at < 0 ? held.length : at) };
              };
              return (
                <li class={{ qr: true, drag: lifted(), ed: props.editing === id() }} style={style()} onPointerDown={(e) => down(e, m())}>
                  <button
                    type="button"
                    class="qg"
                    data-id={id()}
                    aria-label={t("composer.box.moveIn", { what: plain(str(m().text), mayCarryBrief(m()), mayCarryAttached(m()), mayCarryInline(m()), mayCarryDictated(m())) })}
                    aria-keyshortcuts="ArrowUp ArrowDown"
                    aria-disabled={canMove(m()) ? undefined : "true"}
                    title={canMove(m()) ? t("composer.box.moveHow") : undefined}
                    onKeyDown={(e) => onKey(e, m())}
                  >
                    <Ic i="i-grip" class="ic s" />
                    <span class="qgn num" aria-hidden="true">
                      {props.items.findIndex((x) => str(x.id) === id()) + 1}
                    </span>
                  </button>
                  <span class={{ qc: true, "qc-x": !!props.plan.get(id())?.switches }}>
                    <Show when={dictatedText(str(m().text), mayCarryBrief(m()), mayCarryAttached(m()), mayCarryDictated(m()))}>
                      <DictatedMark />
                    </Show>
                    <span class="qt" title={plain(str(m().text), mayCarryBrief(m()), mayCarryAttached(m()), mayCarryInline(m()), mayCarryDictated(m()))}>
                      {plain(str(m().text), mayCarryBrief(m()), mayCarryAttached(m()), mayCarryInline(m()), mayCarryDictated(m()))}
                    </span>
                    {/* Where the line switches target: a chip after the message's words, or under them in a 44px row
                        (never a row of its own, so a drag's one row height holds), saying only what changes, the whole
                        switch in its title and label; its menu moves the member's own message onto the picker's target
                        or back. */}
                    <Show when={props.plan.get(id())?.switches ? props.plan.get(id()) : null}>
                      {(step) => {
                        const full = () => switchLabel(step().prev, step().at);
                        const said = () => switchChip(step().prev, step().at);
                        const chip = () => (
                          <span class="qxp">
                            <Show when={said().harness} fallback={<Ic i="i-swap" class="ic s" />}>
                              <Pg harness={said().harness} icon={props.iconOf(said().harness)} />
                            </Show>
                            <Show when={said().name}>
                              <span class="qxl">{said().name}</span>
                            </Show>
                            <Show when={said().speed}>
                              <span class="qxs">
                                {/* The bolts divide a speed from what stands before it; Standard has none, so a dot does. */}
                                <Show when={said().bolts} fallback={said().name ? <span>·</span> : null}>
                                  <Bolts n={said().bolts as 1 | 2} class="qxb" />
                                </Show>
                                <span>{said().speed}</span>
                              </span>
                            </Show>
                          </span>
                        );
                        return (
                          <Show when={retargetable(m())} fallback={<span class="qx" role="img" aria-label={full()} title={full()}>{chip()}</span>}>
                            <Menu
                              onAction={(v) => {
                                if (v === "pick") pickInto(m());
                                if (v === "clear") void retarget(m(), null);
                              }}
                            >
                              <MenuTrigger class="qx" aria-label={t("composer.box.change", { what: full() })} title={full()}>
                                {chip()}
                              </MenuTrigger>
                              <MenuContent class="pop upop qmenu" side="top" align="start" sideOffset={4} collisionPadding={8} aria-label={full()}>
                                <Show when={((t) => (t && !sameTarget(t, step().prev) ? t : null))(pickFor(m()))}>
                                  {(t) => (
                                    <MenuItem class="mi" value="pick">
                                      {runOn(t())}
                                    </MenuItem>
                                  )}
                                </Show>
                                <MenuItem class="mi" value="clear">
                                  {runOn(step().prev)}
                                </MenuItem>
                              </MenuContent>
                            </Menu>
                          </Show>
                        );
                      }}
                    </Show>
                  </span>
                  {/* On the phone the row ends in one thing, "More": a menu titled with the message, which holds the row's
                      actions, so the message keeps its one line and the row its 44px (T5). */}
                  <Show when={inMenu()}>
                    <span class="qa qa-more">
                      <Menu
                        onAction={(v) => {
                          if (v === "edit") props.onEdit(m());
                          if (v === "now") void now(m());
                          if (v === "pick") pickInto(m());
                          if (v === "remove") (droppedHere(str(m().id)), sendSaid("thread.queued_cancel", { thread: props.thread, message: str(m().id) }, t("composer.box.notUnqueued")));
                        }}
                      >
                        <MenuTrigger class="qb qm" aria-label={t("composer.box.moreOf", { what: plain(str(m().text), mayCarryBrief(m()), mayCarryAttached(m()), mayCarryInline(m()), mayCarryDictated(m())) })} title={t("composer.box.more")}>
                          <Ic i="i-more" class="ic s" />
                        </MenuTrigger>
                        <MenuContent class="pop upop qmenu" side="top" align="end" sideOffset={4} collisionPadding={8} aria-label={plain(str(m().text), mayCarryBrief(m()), mayCarryAttached(m()), mayCarryInline(m()), mayCarryDictated(m()))}>
                          <p class="qmt one" aria-hidden="true">
                            {plain(str(m().text), mayCarryBrief(m()), mayCarryAttached(m()), mayCarryInline(m()), mayCarryDictated(m()))}
                          </p>
                          <Show when={editable(m())}>
                            <MenuItem class="mi" value="edit">
                              {t("composer.box.editHere")}
                            </MenuItem>
                          </Show>
                          <Show when={canSteer(m())}>
                            <MenuItem class="mi" value="now">
                              {t("composer.box.sendNow")}
                            </MenuItem>
                          </Show>
                          <Show when={pickFor(m())}>
                            {(t) => (
                              <MenuItem class="mi" value="pick">
                                {runOn(t())}
                              </MenuItem>
                            )}
                          </Show>
                          <MenuItem class="mi" value="remove">
                            {t("composer.box.unqueue")}
                          </MenuItem>
                        </MenuContent>
                      </Menu>
                    </span>
                  </Show>
                  <Show when={!inMenu()}>
                  <span class="qa">
                    {/* A message carrying comments or references is sent as it is: its words alone would drop them. */}
                    <Show when={editable(m())}>
                      <button type="button" class="qb" aria-label={t("composer.box.editHere")} title={t("composer.box.editHere")} onClick={() => props.onEdit(m())}>
                        <Ic i="i-edit" class="ic s" />
                      </button>
                    </Show>
                    {/* A row the line does not switch at, onto the picker's target: as the phone's More menu has it. */}
                    <Show when={!props.plan.get(id())?.switches && pickFor(m())}>
                      {(t) => (
                        <button type="button" class="qb" aria-label={runOn(t())} title={runOn(t())} onClick={() => void retarget(m(), t())}>
                          <Ic i="i-swap" class="ic s" />
                        </button>
                      )}
                    </Show>
                    {/* Only a running turn takes a message now: one waiting for a slot gets the queue when it starts. Its
                        files go with it. A channel's message, or one that can't carry its files so, waits for its turn
                        (`steerOf`). */}
                    <Show when={canSteer(m())}>
                      <button type="button" class="qb" onClick={() => void now(m())}>
                        <Ic i="i-steer" class="ic s" />
                        <span class="qw">{t("composer.box.sendNow")}</span>
                      </button>
                    </Show>
                    <button type="button" class="qb" aria-label={t("composer.box.unqueue")} title={t("composer.box.unqueue")} onClick={() => (droppedHere(str(m().id)), sendSaid("thread.queued_cancel", { thread: props.thread, message: str(m().id) }, t("composer.box.notUnqueued")))}>
                      <Ic i="i-x" class="ic s" />
                    </button>
                  </span>
                  </Show>
                </li>
              );
            }}
          </For>
          <Show when={drag()}>{(d) => <li class="qsl" aria-hidden="true" style={{ order: String(d().slot) }} />}</Show>
        </ol>
      </Show>
    </section>
  );
}

/** What leads a tag: a role's initial in its hue, a model's harness mark, a project's own icon. */
export function TagMark(props: { role: boolean; label: string; harness: string | null; hue: number; project?: boolean; icon?: unknown }): JSX.Element {
  return (
    <Show
      when={props.project}
      fallback={
        <Show when={props.role} fallback={<Pg harness={props.harness} />}>
          <span class="mna" style={{ "--c": `var(--u${props.hue})` }} aria-hidden="true">
            {props.label.slice(0, 1).toUpperCase()}
          </span>
        </Show>
      }
    >
      <ProjectIcon name={props.label} icon={props.icon} class="mnp-ic" />
    </Show>
  );
}

/** What leads a suggestion in the @ list: a role's own Pill Pal (its small cut, 28 tall), a model's harness mark, a project's icon. */
function SuggestionMark(props: { c: Candidate; project: string | null }): JSX.Element {
  const role = () => props.c.pal || props.c.label;
  return (
    <span class="mnm" aria-hidden="true">
      <Show
        when={props.c.mention.kind === "project"}
        fallback={
          <Show when={props.c.mention.kind === "role"} fallback={<Pg harness={props.c.harness} />}>
            <StaticAvatar role={role()} harness={props.c.harness} seed={hiveSeed(role(), props.project)} size={28} class="mnv" />
          </Show>
        }
      >
        <ProjectIcon name={props.c.label} icon={props.c.icon} class="mnp-ic" />
      </Show>
    </span>
  );
}

/** A suggestion's second line as it is drawn: a project's state in the app's language. */
const hintOf = (c: Candidate): string => (c.mention.kind === "project" && c.hint ? t(c.hint === "Paused" ? "composer.picker.paused" : "composer.picker.stopped") : c.hint);
/** What a suggestion is also found by: a role's model, a model's harness (by its name and its id) and name, a project's state (in English too). */
const keywordsOf = (c: Candidate): string[] => [...new Set([hintOf(c), c.hint, ...(c.mention.kind === "model" ? [str(c.mention.model), str(c.mention.harness)] : [])])].filter(Boolean);

/** What takes keys of its own: a field, a dialog, or a widget moved through with the arrow keys (the thread's own list). */
export const TAKES_KEYS =
  'input, textarea, select, [contenteditable]:not([contenteditable="false"]), dialog, [role="dialog"], [role="alertdialog"], [role="menu"], [role="menubar"], [role="listbox"], [role="combobox"], [role="radiogroup"], [role="tree"], [role="slider"], [role="spinbutton"]';

/**
 * Whether the words may take the focus on their own as they are drawn: nothing that takes keys of its own has it (a
 * field, a dialog, a menu or a list), only the page or what was pressed to get here (New discussion, a row).
 */
export function mayTakeFocus(active: Element | null): boolean {
  if (!active || active === document.body || active === document.documentElement) return true;
  if (!active.isConnected) return true;
  return !active.closest(TAKES_KEYS);
}

/** How many frames a composer drawn to take the focus keeps trying while the focus does not land (about two seconds). */
const AUTOFOCUS_FRAMES = 120;

/**
 * Whether the words may take the focus on their own for the screen's main pointer: anything but a touch screen (a
 * mouse, a trackpad, or none at all, a keyboard alone), whose keyboard is at hand, not one that slides up over the page.
 */
export function mayAutoFocusPointer(): boolean {
  return !(typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches);
}

/**
 * Whether a key pressed in words that took the focus on their own makes them the member's (`markAutoFocused`): a
 * character, Shift with one, Option with one (macOS) or AltGr with one (Ctrl and Alt together, Windows and Linux) all
 * do; a modifier by itself, or a Cmd or Ctrl chord (⌘\ the sidebar, ⌘K Search, Ctrl+\ ...), is the app's, not typing.
 */
export function isAutoFocusClearingKey(e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey">): boolean {
  if (MODIFIERS.has(e.key)) return false;
  if ((e.metaKey || e.ctrlKey) && !e.altKey) return false;
  return true;
}

/**
 * What a reply in `thread` does once it was taken: pins the thread when it is an agent's or the hub's discussion the
 * member has not taken as theirs yet (`needsPinOnReply`, read as it was when the reply was sent), once only. A refused
 * reply pins nothing; a taken one marks the thread as one a person wrote in (`noteJoined`, S6, gap G15). Hands the
 * answer back.
 */
function pinOnReply(thread: string, row: Row | null | undefined): <A extends { ok: boolean }>(a: A) => A {
  let pin = needsPinOnReply(row);
  return (a) => {
    if (a.ok) noteJoined(thread);
    if (a.ok && pin) {
      pin = false;
      sendSaid("thread.pin", { thread, on: true }, t("composer.box.notPinned"));
    }
    return a;
  };
}

/** A thread's composer, or with no thread, the one that starts a new thread. */
/**
 * The drafts a composer shows now, each with how many show it (a split pane may show one twice): whether the member is
 * where a message waiting on its dictation was sent from, read when it fails or comes back as spoken (`sendLater`'s
 * `tell`), however often the composer was drawn again since (left and come back, the other pane).
 */
const shownDrafts = new Map<string, number>();
const draftShown = (key: string): boolean => (shownDrafts.get(key) ?? 0) > 0;

export function Composer(props: {
  thread: string | null;
  row?: Row | null | undefined;
  running?: boolean;
  /** The thread waits in the queue while its node runs a turn of its own (`ranAhead.ts`): Stop, never Queue. */
  ranAhead?: boolean;
  /** The seq of the start mark of the turn run ahead (`openTurnStart`), that a Stop of it is held against. */
  openSeq?: number | null;
  name: string;
  project?: string | null;
  /** The thread's owner pal steps into the composer's left end (the Desk at rest, in a narrow pane). */
  palIn?: boolean;
  pal?: JSX.Element;
  /** What the thread draws as sent: not shown as queued here. */
  drawn?: Pending[];
  /** The queued message whose copy the transcript already has, the queue a beat behind: not shown as queued either. */
  ahead?: (queued: Row[]) => string | null;
  /**
   * The words take the focus once, as soon as this is true (a thread with nothing in it yet). Left out: only a new
   * discussion's composer does (the fresh pane's).
   */
  autoFocus?: boolean;
  /** The member's own messages in this thread, oldest first (`collectThreadHistory`): Up and Down step through them. Read
   *  only as those keys are pressed. */
  history?: () => readonly string[];
  /** `history` with the transcript piece of its oldest message (`collectThreadHistoryPage`); read instead of it when given. */
  historyPage?: () => PastMessages;
  /**
   * The member's messages older than piece `beforeSeq` the hub still has to give (`null`: the history as a whole, asked
   * for before the hub's first page came). `null` back at once: there are none, and the key stays the field's own.
   */
  moreHistory?: (beforeSeq: number | null) => Promise<PastMessages | null> | null;
  /**
   * The reader's own Send that the thread draws no `pnd` bubble for (one of no words, carrying notes or references alone;
   * one the thread's queue holds; Send now on a queued message): the thread goes to its end, as for any Send of theirs.
   * Never a Queue or an edit of a queued message. `resent`: a steer refused because no turn runs any more, sent as a
   * message instead: the reader was taken to the end as it was sent, and it now waits for a turn of its own.
   */
  onSent?: (resent?: boolean) => void;
}): JSX.Element {
  // Its thread's pane is kept out of sight (`parked.ts`): it hears no key or paste, takes no focus, and is no composer to
  // put a chip in, until it is back on screen.
  const parked = useParked();
  // Written from the draft's effect too.
  const [text, setText] = createSignal("", { ownedWrite: true });
  // Whether the words in the field were spoken (`dictation/signature.ts`): the draft's mark, kept with it (`drafts.ts`),
  // or a queued message's while it is edited. Sent signed as dictated.
  const [dictated, setDictatedSig] = createSignal(false, { ownedWrite: true });
  // This composer's mic: the recording it takes its words row over for is this one's alone.
  const voice = useVoiceHost();
  const mic = voice.mic;
  const voicePhase = voice.phase;
  const voiceOn = voice.on;
  const [editingSig, setEditingSig] = createSignal<string | null>(null, { ownedWrite: true });
  // Kept in a plain variable as well: a signal's new value is read only once the update has run, and the field's change
  // can come in the same task as the edit that set it (a queued message loaded into the field).
  let editingNow: string | null = null;
  const editing = () => (editingSig(), editingNow);
  const setEditing = (v: string | null) => {
    editingNow = v;
    setEditingSig(v);
  };
  // Whether the queued message edited was read before a brief (`queuedParts`): its edit is re-signed there.
  let editBriefed = false;
  /** Where the message edited stands in the queue shown, from 1; 0 once it is gone from it. */
  const editingAt = () => queued().findIndex((q) => str(q.id) === editing()) + 1;
  // Whether the queued message being edited may draw a long paste as a chip (`mayCarryInline`): its pastes are chips here too.
  let editPastes = false;
  const [choice, setChoice] = createSignal<Choice>({ model: null, harness: null, effort: null, place: null, target: null });
  // A new discussion starts where the project's discussions run, until somewhere else is picked.
  const [picked, setPicked] = createSignal(false);
  const m = useModel();
  // The pickers' shared catalogue: read only as a pick is made, for the row a default is shown on.
  const pickerData = usePickerData(m);
  const health = useHealth();
  // Steered into: a turn that runs now, as the record takes a steer (its state running). Never one waiting in the
  // queue for a slot, nor one only wanted, which a steer would miss.
  const steers = () => !!props.running && str(props.row?.state) === "running";
  const touchOnly = useTouchOnlyPointer();
  // Stop pressed on this turn, its interrupt on the way: the live line's Stop rests with it (`stopping.ts`).
  const turnId = () => str(props.row?.turn) || null;
  const stopping = () => !!props.thread && isStopping(props.thread, !!props.running, turnId(), props.openSeq);
  // Where the project's new discussions run, as set (the hub passes it over when it cannot take this one).
  const discussionTarget = () => {
    if (props.thread || !props.project) return null;
    return str(m.projects().find((x) => x.id === props.project)?.discussion_target) || null;
  };
  // A brief for Hive (Add a role, Refine a playbook...): only on the new discussion of the project it was opened for.
  const carried = () => {
    const b = brief();
    return !props.thread && b && b.project === (props.project ?? null) ? b : null;
  };
  // The field (`RichEditor`): words with chips in place, read and written in the wire's form.
  let field: EditorApi | undefined;
  // The composer's box: the @ list stands on it.
  let box: HTMLFormElement | undefined;
  // Takes off the listeners the box's ref put on. Called from the composer's own cleanup, not the ref: Solid refuses
  // `onCleanup` inside a ref callback (CLEANUP_IN_FORBIDDEN_SCOPE, which halts a dev build).
  let unbox: (() => void) | undefined;
  onCleanup(() => unbox?.());
  // The box's ring goes with a drag that ends anywhere on the page.
  let ringOff: () => void = () => {};
  whileShown(parked, () => {
    const off = () => ringOff();
    window.addEventListener("drop", off, true);
    window.addEventListener("dragend", off, true);
    return () => {
      window.removeEventListener("drop", off, true);
      window.removeEventListener("dragend", off, true);
    };
  });
  // A new discussion opened (or a thread with nothing in it yet), on a screen with a mouse or a trackpad: the words take
  // the focus as they are drawn, so typing starts at once, with no click first. Once only, never on a phone or a tablet
  // (its keyboard would slide up over what was just opened), and never from a field, a dialog or a menu that has it: a
  // sync update drawing the composer again moves nothing.
  let autoFocused = false;
  // The member went into a field, a dialog or a menu since the composer was drawn, or an inline rename gave the focus
  // back to its row or title (begun before the composer came or after): the focus is theirs, wherever it is by the
  // time the field is ready or the composer is told to try (`keysTaken.ts`).
  const watchKeys = () => (typeof document === "undefined" ? undefined : watchKeysTaken(document, TAKES_KEYS, (el) => !!box?.contains(el)));
  let keysTaken = watchKeys();
  onCleanup(() => keysTaken?.stop());
  // Once it has taken the focus or given up, for good: nothing is watched for it any more. A composer not yet asked, or
  // still waiting for its field, keeps watching: it may be told to try later (a thread read in after it was drawn).
  const settle = () => {
    autoFocused = true;
    keysTaken?.stop();
  };
  // The focus given on its own is no one's typing until the member's hand is on the words (a key that types, a press, a
  // paste, a cut, a drop, an input method starting, the words changed) or the focus goes elsewhere on the page: until
  // then the box says so (`data-autofocused`), and a reload by itself or What's New waiting for the page to be free
  // does not wait on it (`typingIn`, shell/typing.ts). The window losing the focus (another
  // tab, another app) leaves it where it was: still no one's typing; so does a window opened over the page taking it
  // (What's New by itself, a confirm), which gives it back to the words when it closes. A brief or an ask the new
  // discussion carries is held in memory only: a reload by itself would lose it, so it waits while one is there,
  // whoever has the focus.
  let unmark: (() => void) | undefined;
  onCleanup(() => unmark?.());
  const markAutoFocused = (el: HTMLFormElement) => {
    unmark?.();
    el.setAttribute("data-autofocused", "");
    const clear = () => unmark?.();
    const left = () =>
      setTimeout(() => {
        const now = document.activeElement;
        if (!el.contains(now) && !now?.closest(MODAL)) unmark?.();
      }, 0);
    // A chord (⌘\, ⌘K) or a modifier by itself is not typing; anything that changes the words is. The editor
    // cancels `beforeinput` (⌘⌫, Ctrl+⌫, Ctrl+H/D/K on macOS), `cut` and `drop` to make the change itself, so no
    // `input` follows them: each clears it on its own, and so does the editor's change (`onChange`, its undo and redo).
    const key = (e: KeyboardEvent) => {
      if (isAutoFocusClearingKey(e)) clear();
    };
    el.addEventListener("keydown", key, true);
    el.addEventListener("beforeinput", clear, true);
    el.addEventListener("input", clear, true);
    el.addEventListener("cut", clear, true);
    el.addEventListener("drop", clear, true);
    el.addEventListener("pointerdown", clear, true);
    el.addEventListener("paste", clear, true);
    el.addEventListener("compositionstart", clear, true);
    el.addEventListener("focusout", left, true);
    unmark = () => {
      unmark = undefined;
      el.removeAttribute("data-autofocused");
      el.removeEventListener("keydown", key, true);
      el.removeEventListener("beforeinput", clear, true);
      el.removeEventListener("input", clear, true);
      el.removeEventListener("cut", clear, true);
      el.removeEventListener("drop", clear, true);
      el.removeEventListener("pointerdown", clear, true);
      el.removeEventListener("paste", clear, true);
      el.removeEventListener("compositionstart", clear, true);
      el.removeEventListener("focusout", left, true);
    };
  };
  // Tried as soon as the composer is drawn (a microtask: the field's editor is made as it mounts, so it is there before
  // the frame is painted), and again each frame for a moment until the focus is in it: the field not there yet, or not
  // able to take it yet (the page inert while it first syncs, the editor not yet attached).
  const autoFocus = (tries: number) => {
    if (autoFocused || untrack(parked)) return;
    if (keysTaken?.taken() || focusGivenBack(pageFocus())) {
      settle();
      return;
    }
    const again = () => {
      if (tries < AUTOFOCUS_FRAMES) requestAnimationFrame(() => autoFocus(tries + 1));
    };
    if (!field || !box?.isConnected) return again();
    if (!(untrack(() => props.autoFocus) ?? (!props.thread && !!box.closest(".th.fresh")))) return;
    // Under a file over the pane it never waits its turn: the file gone, `besideGone` gives the focus to what opened it, or
    // to these words where nothing is known to have.
    if (box.contains(document.activeElement) || underFile(box)) {
      settle();
      return;
    }
    if (!mayAutoFocusPointer() || !mayTakeFocus(pageFocus())) {
      settle();
      return;
    }
    field.focus();
    if (!box.contains(document.activeElement)) return again();
    settle();
    markAutoFocused(box);
  };
  createEffect(
    () => props.autoFocus,
    (asked) => {
      if (autoFocused || asked === false) return;
      queueMicrotask(() => autoFocus(0));
    },
  );
  // Opened again from where it was kept: a thread with nothing in it yet takes the focus as it did when first opened.
  onPark(parked, () => {
    unmark?.();
    settle();
  });
  onUnpark(parked, () => {
    if (untrack(() => props.autoFocus) !== true) return;
    autoFocused = false;
    keysTaken = watchKeys();
    queueMicrotask(() => autoFocus(0));
  });
  // A phone's composer rests as one line while nobody writes in it, and opens its row of controls once the words have
  // the focus. A press on one of them takes the focus off the words (iOS gives it to no button), so it closes a moment
  // later, and never while something the composer opened is up.
  const [writing, setWriting] = createSignal(false, { ownedWrite: true });
  let restTimer = 0;
  onCleanup(() => clearTimeout(restTimer));
  const wrote = () => (clearTimeout(restTimer), setWriting(true));
  const restSoon = () => {
    clearTimeout(restTimer);
    restTimer = window.setTimeout(() => {
      if (!box?.isConnected) return;
      // The focus still in it: its own leaving asks again. A picker or a list of its open: until that closes.
      if (box.contains(document.activeElement)) return;
      if (box.querySelector("[aria-expanded=true]")) return restSoon();
      setWriting(false);
    }, REST_AFTER_MS);
  };
  // Just started from New thread: from where that composer stood to the thread's foot (an iPad, a desktop).
  onSettled(() => (untrack(() => props.thread && !parked()) ? composerTravels(box?.closest<HTMLElement>(".cmp"), untrack(() => props.thread)!, phone()) : undefined));
  const boxAnchor = { getBoundingClientRect: () => box?.getBoundingClientRect() ?? new DOMRect() };
  // Files pasted anywhere on the page outside a field come here, while chips may be added.
  const taker: PasteTaker = {
    box: () => box,
    ready: () => !editing() && !!field,
    take: (files) => {
      for (const f of files) field?.upload(f);
    },
    takePending: (files) => {
      for (const f of files) field?.uploadPending(f);
    },
  };
  whileShown(parked, () => takeStrayPastes(taker));
  // The messages waiting for a turn to finish. One the thread draws as sent (sent while no turn ran, on its way to
  // the next) is not waiting.
  const queued = () => {
    const all = (props.row?.queued as Row[] | undefined) ?? [];
    if (!props.thread) return all;
    // What the thread draws as sent (pending.ts), or already has in its transcript, is not here; nor is what it draws
    // inline (the hub's, a routine's, a view's, another agent's): `Queued` still places moves against the whole queue.
    const ahead = props.ahead?.(all) ?? null;
    const thread = props.thread;
    return all.filter((q) => !drawnAsSent(props.drawn ?? [], q) && String(q.id) !== ahead && !isInlineQueued(q, thread) && !heldForUpload(q));
  };
  // In a project you always talk to the hive, so there is no model to pick; outside one, a thread picks its own.
  // An open thread whose row has not come yet goes by the route's project, so the picker does not flash in.
  // A brief carried in (kept in memory only, not in the draft): a reload by itself would lose it, so it waits.
  createEffect(
    () => !!carried(),
    (on) => (on ? holdReload() : undefined),
  );
  const inProject = () => (props.thread ? (props.row ? !!props.row.project : !!place().project) : !!props.project);
  const threadReach = useThreadReaching(() => props.row, () => (props.thread ? place().project : props.project) ?? null);
  // Where it runs: the thread's own target, else its role's, else its project's, else where the workspace's new runs
  // start; a thread that lives on a machine already stays there rather than inherit a sandbox it cannot run in, as the
  // hub places it (`inheritedTarget`).
  // A thread this page just started, as it was sent, until the hub's row for it comes (`pendingCreate.ts`).
  const sentWith = () => (props.thread ? pendingCreate(props.thread, props.row) : null);
  const projectId = () => (props.thread ? (props.row ? str(props.row.project) : str(sentWith()?.project) || str(place().project)) : str(props.project)) || null;
  // The workspace's roles (and whether they are read yet): who a thread runs as decides where it runs, and in a project's
  // thread its roles are the tags (@) offered. Read before anything below reads them.
  const rolesRead = useSharedRows("role");
  const roles = rolesRead.rows;
  // A new discussion in a project runs as its Hive (the hub starts every member's there), so it inherits Hive's
  // target before the project's; where the project's discussions are set to start (`home`) still comes first.
  const hiveRole = () => (!props.thread && props.project ? projectHiveRole(roles(), props.project) : null);
  // An open thread's role, read from the roles as the header's badge reads it (`effectiveThreadRole`): its own; just
  // sent, before the hub names one, Hive, as the hub will (its drawn row, `rev` 0, or no row yet for one this page
  // started); never for a thread the hub keeps with no role (a worker's, an assistant's).
  // Whether where it runs is known yet: one that waits on its role (`placeWaitsOnRole`) waits for the roles, which a
  // screen that has just opened may not have yet. Until then its place is not drawn, rather than its project's.
  // A role already read stays known while the roles read again (a reconnect, a phone resumed, an offline launch: the
  // list is not loaded then, but holds what it had).
  const runsAsKnown = () => !props.thread || !props.row || !!runsAs() || rolesRead.loaded() || !placeWaitsOnRole(props.row, boundRow() ? [boundRow()!] : undefined);
  // Started by this page (read once: a thread's composer is its own): the picker reads its project's places until the
  // hub has the thread, and keeps them until its own answer is in, a node taking its first turn or not
  // (`TargetScope.fresh`). The hub knows no thread before its row is in.
  const started = untrack(() => !!props.thread && !!pendingCreate(props.thread, props.row));
  const confirmed = () => !!props.thread && Number(props.row?.rev) > 0;
  const runsAs = () => {
    if (!props.thread) return hiveRole();
    if (props.row) return effectiveThreadRole(props.row, projectId(), roles());
    const sent = sentWith();
    return sent ? projectHiveRole(roles(), sent.project) : null;
  };
  // A contact's conversation runs only where its contact is set to: never kept on a machine against that.
  const boundNode = () => (props.thread && (!props.row?.assistant || str((props.row.assistant as Row).contact_tier) === "owner") ? str(props.row?.node) : "");
  const boundRow = useRow("node", () => boundNode() || null);
  // Or the cloud sandbox of its own it lives in (on no machine): never pulled onto a machine by what it inherits.
  const boundSandbox = () => (props.thread && !boundNode() && (!props.row?.assistant || str((props.row.assistant as Row).contact_tier) === "owner") ? str(props.row?.sandbox_provider) : "");
  const where = () => {
    const project = projectId();
    const inherited =
      inheritedTarget({
        role: runsAs(),
        project: m.projects().find((p) => p.id === project),
        workspace: m.workspace(),
        node: boundNode(),
        nodeSandbox: str(boundRow()?.sandbox),
        sandboxProvider: boundSandbox(),
      }) || null;
    return { project, thread: confirmed() ? props.thread! : null, fresh: started, inherited, home: picked() ? null : discussionTarget() };
  };
  // The hub's row is in, or this thread's composer goes: what it was sent with is no longer read (the oldest go past a few).
  createEffect(
    () => (props.thread && Number(props.row?.rev) > 0 ? props.thread : null),
    // (Its name stays drawn until the hub gives the thread one: `pendingCreate.ts` `drawnRow`.)
    (id) => void (id && pendingCreate(id, untrack(() => props.row))),
  );
  onCleanup(() => forgetPendingCreate(untrack(() => props.thread)));
  // Until a model is picked, a new thread outside a project shows what it will run on: the workspace's default, else the
  // model last used, else the hub's pick (`startModel.ts`).
  const start = useStartModel(m);
  const defaultChoice = () => {
    const d = (m.workspace()?.default_model as Row | null | undefined) ?? null;
    if (d && str(d.model)) return { model: str(d.model), harness: str(d.harness) || null, effort: str(d.effort) || null, speed: str(d.speed) || null };
    const on = start.model();
    return on ? { ...on, speed: null } : {};
  };
  // With no default set, the model shown is said as it is sent, so the thread runs on what the member saw.
  const says = () => picked() || (!start.set() && !!start.model());
  // Sent before anything is set up (the hub says what is missing): the draft stays, and what to connect is said.
  const [setup, setSetup] = createSignal<{ reason: string; needs: string[] } | null>(null);
  // What is missing is said by the app's announcer as it appears; the banner holds no live region, so its button goes
  // inert with the page behind a modal. Said once per appearance (a Solid effect runs again on any change it reads, equal
  // or not); each send clears it first, so a send refused again is said again.
  createEffect(
    () => setup()?.reason ?? null,
    (reason, was) => {
      if (reason && reason !== was) announce(reason);
    },
  );
  // Whether a Home thread can run yet, as the hub says (`hub.status`): when it can, a send opens its thread at once.
  const hub = useHubSetup();
  // A Home send waiting on the hub's word: a second Enter sends nothing more. Kept in a plain flag as well, since a
  // signal's new value is read only once the update has run, and two Enters can come in one task.
  const [sending, setSending] = createSignal(false, { ownedWrite: true });
  let inFlight = false;
  // Gone from the page (the member went elsewhere): a late answer to a Home send opens nothing and clears nothing.
  let mounted = true;
  // A send waiting on the hub's word, watched for being slow (`slowSend.ts`): one at a time, as `inFlight` keeps it.
  let slowSend: SlowSend | null = null;
  const watchSend = (): SlowSend => {
    slowSend?.stop();
    const w = watchSlowSend({ open: () => status()?.line === "open", say: setWhySent, shown: whySent });
    slowSend = w;
    return w;
  };
  onCleanup(() => {
    mounted = false;
    slowSend?.stop();
    slowSend = null;
  });
  // The line dropping (or coming back) while a send waits changes what is said of it at once.
  createEffect(
    () => status()?.line === "open",
    (open) => slowSend?.line(open),
  );
  // Set up while the banner showed (a harness or an account added): it goes.
  createEffect(
    () => hub.setup().ready,
    (ready) => {
      if (ready === true) setSetup(null);
    },
  );
  // A thread's own model, else its role's (a discussion runs on Hive's); its effort as its next turn asks it: its own,
  // else its role's fallback's (on a fallback's model), its role's, the Assistant's (a thread that follows it) or the default model's, as the hub works it out.
  const role = useRow("role", () => str(props.row?.role) || null);
  const setWith = (r: Row | null | undefined): SetWith | null => (r ? { model: str(r.model) || null, effort: str(r.effort) || null } : null);
  const threadEffort = (model: string | null): string | null =>
    effectiveEffort({
      own: str(props.row?.effort) || null,
      role: setWith(role()),
      // A turn on one of its role's fallbacks asks that fallback's effort.
      fallbacks: fallbacksOf(role()),
      assistant: props.row?.follows_assistant === true ? setWith(m.workspace()?.assistant_model as Row | null | undefined) : null,
      default: setWith(m.workspace()?.default_model as Row | null | undefined),
      model,
      efforts: ((m.models().find((x) => x.name === model)?.efforts as string[] | undefined) ?? []).filter(Boolean),
    });
  // Its speed as its next turn asks it (`turn_speed`): its own pick, Standard on a model it chose, else whoever owns the
  // model it runs on (its role's fallback, its role, the Assistant, the default), clamped to what the model offers, and
  // as its harness sends it (`speed_option`: any on Codex, Fast alone on Claude Code, none elsewhere).
  const speedWith = (r: Row | null | undefined): SpeedWith | null => (r ? { model: str(r.model) || null, speed: str(r.speed) || null } : null);
  const threadSpeed = (model: string | null, harness: string | null): string | null =>
    effectiveSpeed({
      own: str(props.row?.speed) || null,
      chosen: props.row?.chosen === true && props.row?.follows_assistant !== true,
      role: speedWith(role()),
      fallbacks: fallbacksOf(role()).map((f) => ({ model: f.model, speed: f.speed ?? null })),
      assistant: props.row?.follows_assistant === true ? speedWith(m.workspace()?.assistant_model as Row | null | undefined) : null,
      default: speedWith(m.workspace()?.default_model as Row | null | undefined),
      model,
      speeds: speedsOf(m.models().find((x) => x.name === model)),
      // A harness not known here (the hub picks one): the speed as picked.
      harness: harness ?? undefined,
    });
  // Where the thread runs now: its own model, harness, effort and speed (its role's where it has none), as its turns run.
  const threadTarget = (): Target => {
    const model = str(props.row?.model) || str(role()?.model) || null;
    const harness = str(props.row?.harness) || str(role()?.harness) || null;
    // Its source, on a harness on several: its own with the model it chose, else its role's with the role's model
    // (`pinned_source`). None: the first of them that runs the model.
    // Not read where several sources are not offered: nothing is said of it, so the hub keeps what it has.
    const source = !sourcesOn() ? "" : props.row?.chosen === true ? str(props.row.source) : model && str(role()?.model) === model ? str(role()?.source) : "";
    return { model, harness, effort: threadEffort(model), speed: threadSpeed(model, harness), ...(source ? { source } : {}) };
  };
  // A model, harness or effort picked while a turn runs (NH-4): the turn is never switched under itself, so the pick
  // waits here for what is sent next (stamped `execution_target`), and the picker shows it. Kept while follow-ups are
  // queued for it; gone once the thread runs there, on another thread, or picked back.
  const [staged, setStaged] = createSignal<Target | null>(null, { ownedWrite: true });
  createEffect(
    () => props.thread,
    () => void setStaged(null),
  );
  // The whole queue, in the order it runs (some rows drawn elsewhere still run in it), and where it leaves the thread.
  const allQueued = () => (props.row?.queued as Row[] | undefined) ?? [];
  const plan = createMemo(() => new Map(queuePlan(threadTarget(), allQueued()).map((s) => [s.id, s])));
  const queueTail = () => tailTarget(threadTarget(), allQueued());
  // What a message sent now is stamped with, and whether Send gives it to the running turn or queues it for its own.
  const stamp = (): ExecutionTarget | null => (props.thread ? stampOf(staged(), threadTarget(), queueTail()) : null);
  const queuesInstead = () => steers() && !steersInto(staged(), threadTarget());
  const current = (): Choice => {
    // The source the picker shows, and a change of anything else keeps; none where several are not offered.
    const on = (source: string | null | undefined) => (sourcesOn() ? { source: source ?? null } : {});
    if (!props.thread) {
      const { source, ...c } = shownChoice(choice(), picked(), inProject(), defaultChoice());
      return { ...c, ...on(source) };
    }
    const s = staged();
    const own = threadTarget();
    return {
      model: s ? s.model : own.model,
      harness: s ? s.harness : own.harness,
      effort: s ? s.effort : own.effort,
      speed: s ? (s.speed ?? null) : (own.speed ?? null),
      ...on(s ? s.source : own.source),
      place: str(props.row?.pinned_place ?? props.row?.place) || null,
      target: str(props.row?.target) || null,
    };
  };
  // A project's thread with no model, said over the composer and picked there: Hive's all along (but not on a hub that has
  // no model to offer and runs it on a harness of its own), any other once Send found nothing to run it on.
  const noModel = (): boolean => {
    if (!inProject()) return false;
    // A project's setup starts by itself on what new work runs on: once there is some, nothing is missing.
    if (unpicked() === null && props.row?.project_setup === true && start.model()) return false;
    const as = runsAs();
    return unpicked() !== null || (!!as && str(as.project_role) === "hive" && !str(as.model) && !(start.bare() && !start.model()));
  };
  // Whether what is sent has something to run on, as the hub resolves it (`model_for`), by which button sends it
  // (`sendRuns`). Not known yet counts as yes: the hub has the last word, and nothing typed waits on a read.
  const canRun = (how: SendHow): boolean => {
    const anything = !start.settled() || start.bare();
    if (!props.thread && !inProject()) return anything || !!current().model;
    if (props.thread && !props.row) return true;
    if (inProject() && !runsAs() && !rolesRead.loaded()) return true;
    const as = runsAs();
    // Picked, and on its way there: what is sent waits for it (`handingOff.ts`), and runs there.
    const at = (props.thread && headedTo(props.thread)) || threadTarget();
    return sendRuns(how, {
      running: steers(),
      staged: staged(),
      thread: at,
      tail: tailTarget(at, allQueued()),
      by: {
        role: as ? { model: str(as.model) || null, harness: str(as.harness) || null } : null,
        assistant: props.row?.follows_assistant === true ? start.assistant(str(props.row.model)) : null,
        anything,
        start: !!start.model(),
        runsAlone: start.runsAlone,
      },
    });
  };
  // What was pressed with nothing to run it on (Send or Queue): said until that would go.
  const [unpicked, setUnpicked] = createSignal<SendHow | null>(null, { ownedWrite: true });
  createEffect(
    () => {
      const how = unpicked();
      return how !== null && canRun(how);
    },
    (goes) => {
      if (goes) setUnpicked(null);
    },
  );
  // Tags (@): in a project's thread its roles, outside any its models, and in either the projects it can see. The text
  // decides what is tagged; a pick from the list says which of two with one name (a model two harnesses run, a role
  // and a project) it is.
  const harnesses = useSharedRows("harness").rows;
  const accountsRead = useSharedRows("account");
  const tagAccounts = accountsRead.rows;
  // Once read they stay known while they read again (a reconnect, a phone resumed), as the roles do above: the list is
  // not loaded then, but holds what it had. With any of them or the workspace row gone, they are not known until all are
  // in again (null; none at all is known, as 0). All in is the engine's own word too (`lineReady`): the list's `loaded`
  // stays true while a resume's redial is held back from the page, or while what changed comes on a line fallen behind.
  const accountsKnown = createMemo((was?: number | null) => accountsKnownOf(was ?? null, accountsRead.loaded() && lineReady(), tagAccounts().length, !!m.workspace()));
  const tagPillRouter = () => (m.workspace()?.pill_router as Row | undefined) ?? null;
  const tagRouting = () => routingRead(m.workspace()?.routing);
  const { authOf: tagAuthOf } = useAuthOf(tagAccounts, tagRouting, tagPillRouter);
  // The draft's files the turn is handed by their path rather than shown, for their chips to say (`turnInput.ts`), by
  // where it goes as picked now: a new discussion in a project runs as its Hive. Nothing where the hub does not offer
  // it, while where it runs is not known, or before the accounts that say what its model takes are read.
  const [files, setFiles] = createSignal<CarriedFile[]>([], { ownedWrite: true });
  const sentByPath = createMemo(() => {
    if (!hasFeature("multimodal_input_controls") || !files().length || editing() || accountsKnown() === null) return undefined;
    const lead = !props.thread && inProject() ? runsAs() : null;
    const model = lead ? str(lead.model) : current().model;
    const harness = lead ? str(lead.harness) : current().harness;
    if (!model || !harness) return undefined;
    const row = m.models().find((x) => x.name === model);
    return byPath(
      files(),
      turnInput({
        model: row,
        harness,
        accounts: tagAccounts(),
        // On a harness on several sources, the one it is sent to there: the source picked, else the first that runs it.
        auth: authOn(row, harness, lead ? str(lead.source) : (current().source ?? null), tagAccounts(), tagAuthOf(harness), tagPillRouter(), tagRouting()),
        pillRouter: tagPillRouter(),
        routing: tagRouting(),
        bound: str((props.row?.account as Row | null | undefined)?.name) || null,
      }),
    );
  });
  const { rows: compartments, loaded: compartmentsLoaded } = useSharedRows("compartment");
  const firstCandidates = createMemo(() =>
    inProject()
      ? roleCandidates(roles(), projectId())
      : modelCandidates(m.models(), harnesses(), tagAccounts(), tagAuthOf, tagPillRouter(), tagRouting()),
  );
  const projectTags = createMemo(() => projectCandidates(m.projects(), compartments(), projectId()));
  const candidates = createMemo(() => [...firstCandidates(), ...projectTags()]);
  // The @ list in its groups: Roles (or Models), then Projects. A group with nothing listed is not drawn; one the
  // words typed filter empty is hidden by the menu.
  const tagGroups = createMemo(() =>
    [
      { label: t(inProject() ? "composer.picker.roles" : "composer.picker.models"), items: firstCandidates() },
      { label: t("composer.picker.projects"), items: projectTags() },
    ].filter((g) => g.items.length > 0),
  );
  const [tagPicks, setTagPicks] = createSignal<string[]>([], { ownedWrite: true });
  const tags = createMemo(() => mentionsIn(text(), candidates(), tagPicks()));
  const mentions = (): Mention[] => tags().map((t) => t.mention);
  // Where the tags stand in the words, drawn there (`RichEditor` `tagsIn`): a new reader whenever what makes a tag changes.
  const tagsIn = createMemo(() => {
    const all = candidates();
    const picks = tagPicks();
    return (words: string) => tagPlaces(words, all, picks);
  });
  /** The words to send, with the tags they carry when they carry any. */
  const said = (thread: string, words: string): Record<string, Json> => {
    const out: Record<string, Json> = { thread, text: words };
    const ms = mentions();
    if (ms.length) out.mentions = ms as unknown as Json;
    return out;
  };
  const [listingSig, setListing] = createSignal(false, { ownedWrite: true });
  const menu = createTriggerMenuController();
  // Whether the @ list is open: its own word first (`onOpenChange` is not told of every open the list makes itself
  // as words are typed), else as last said.
  const listing = () => menu.isOpen() || listingSig();
  const draftKey = () => props.thread ?? newDraftKey(props.project ?? null);
  // Whether this hub offers what the redesigned composer is lived with first (`feat:composer_ux_v2`): the @ list's
  // threads, outcomes, tasks and Views with a finger's button for it, and a long draft expanded. Followed as each welcome says it.
  const uxV2 = createMemo(() => hasFeature("composer_ux_v2"));
  // What the @ list can put in the words beside a tag: a thread, an outcome, a task or a View, as the chip a drag makes. Read
  // only while the list is up, and offered only where the hub lets this thread carry it (`refScope`), as
  // the Attach window is (asks/NoteAttach.tsx).
  // For the @ list alone: a `/` list cites nothing. Which list it is, the menu says (read again as words are typed: one
  // may take the other's place without closing).
  const citing = createMemo(() => (text(), uxV2() && listing() && menu.getMatch()?.trigger === "@" && !editing()));
  // Every thread, though only the latest are offered: a helper's sealed work is found up its parents, however old.
  const citeThreads = useRowsLoaded("thread", () => (citing() ? { kind: "thread", order: [{ field: "last_at", desc: true }] } : null));
  const citeOutcomes = useRowsLoaded("outcome", () => (citing() ? { kind: "outcome", order: [{ field: "rank" }, { field: "created_rev" }] } : null));
  // Every open task too, and never only the latest: those this thread may cite (a sealed compartment's, its own project's)
  // may all be older than sixty of the others'. `citeGroupsOf` keeps the most offered, once it knows which may be.
  const citeItems = usePicksLoaded(() => (citing() ? { kind: "item", where: { state: "open" }, order: [{ field: "created_rev", desc: true }] } : null), ["title", "project", "state"]);
  usePage("items", () => (citing() ? {} : null));
  // The Views, on a hub that takes a reference to one: never offered to another, and never waited for there.
  const citeViews = useRowsLoaded("sidebar_page", () => (citing() && viewRefOffered() ? { kind: "sidebar_page" } : null));
  // Nothing before the sealed compartments, the threads and the thread written to are known (one offered across a seal,
  // then taken back); then ready until the list shuts, so a row that comes in meanwhile never empties it.
  let citeLatched = false;
  const citeReady = createMemo(() => (citeLatched = citing() && (citeLatched || (compartmentsLoaded() && citeThreads.loaded() && (!props.thread || !!props.row)))));
  // Every kind read, and from then on until the list shuts: what matches nothing by now matches nothing.
  // Taken with the Views or without them: a hub that starts to offer them (or stops) while the list is up is read anew.
  let readLatched = false;
  let readWithViews = false;
  const citeRead = createMemo(() => {
    const views = viewRefOffered();
    if (views !== readWithViews) [readWithViews, readLatched] = [views, false];
    return (readLatched = citeReady() && (readLatched || (citeOutcomes.loaded() && citeItems.loaded() && (!views || citeViews.loaded()))));
  });
  // Those last offered, for the one chosen (`onSelect`, as the list shuts).
  let citeShown: Cite[] = [];
  const citeGroups = createMemo((was?: CiteGroup[]): CiteGroup[] => {
    // A kind once it is read whole, and from then on: one more of it, not read yet, never takes the rest away.
    const whole = (kind: string, read: { rows: () => Row[]; loaded: () => boolean }) => (was?.some((g) => g.label === kind) || read.loaded() ? read.rows() : []);
    if (!citeReady()) return (citeShown = []);
    const groups = citeGroupsOf(
      { project: projectId(), row: props.row ?? null, self: props.thread },
      { threads: citeThreads.rows(), outcomes: whole("Outcomes", citeOutcomes), items: whole("Tasks", citeItems), views: viewRefOffered() ? whole("Views", citeViews) : [], projects: m.projects(), compartments: compartments(), ownAssistant: str(m.workspace()?.assistant_thread) || null },
    );
    // In the order the list opened with.
    const held = heldOrder(was ?? [], groups);
    citeShown = held.flatMap((g) => g.items);
    return held;
  });
  /** How many rows this composer's open list shows (the field names its list while it is open). */
  const rowsShown = () => document.getElementById(field?.element()?.getAttribute("aria-controls") ?? "")?.querySelectorAll("[role=option]:not([hidden], .mni-more)").length ?? 0;
  // The list says how many it holds as it opens and as a name is typed, never as these come in under it: said here. One
  // held open for them (`status`) that still shows nothing shuts: the menu looks again only at the next key. Held until
  // the rows are drawn, not only read: the menu shuts itself on a list it finds empty, and they come in after the word.
  const [citeDrawn, setCiteDrawn] = createSignal(false);
  createEffect(citeRead, (read) => {
    if (!read) return void setCiteDrawn(false);
    const f = requestAnimationFrame(() => {
      const n = rowsShown();
      if (n) announce(n === 1 ? t("composer.picker.found.one") : t("composer.picker.found.many", { n: String(n) }));
      else if (menu.isOpen()) menu.close();
      setCiteDrawn(true);
    });
    return () => cancelAnimationFrame(f);
  });
  /** The keys the menu takes for its rows while it is open: Enter, and those that step through them (Ctrl+N and Ctrl+P on
   *  Apple's alone, as the menu has it: elsewhere Ctrl+N is a new thread's). */
  const isListKey = (e: KeyboardEvent) =>
    ["Enter", "ArrowUp", "ArrowDown", "PageUp", "PageDown"].includes(e.key) || (isApplePlatform() && e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey && (e.key === "n" || e.key === "p"));
  // It takes them even with no row to put in or step to: one held open for what is still read, which nobody sees, shuts
  // first, so Enter sends (or starts a line under a finger) and the rest move the caret. Heard on the window, before the
  // menu's own on the document.
  const enterPast = (e: KeyboardEvent) => {
    if (!isListKey(e) || e.isComposing || e.keyCode === 229 || !menu.isOpen()) return;
    if (field?.element()?.contains(e.target as Node) && !rowsShown()) menu.close();
  };
  /** Whether the list keeps this key. By the menu's own word for its own keys: `enterPast` may have shut it in this same press. */
  const listKeeps = (e: KeyboardEvent) => (isListKey(e) ? menu.isOpen() : listing());
  whileShown(parked, () => {
    window.addEventListener("keydown", enterPast, true);
    return () => window.removeEventListener("keydown", enterPast, true);
  });
  /**
   * The list's own keys stop on every row it holds, those that wait for a name (`citeWaits`) too, which nobody sees: a
   * step that ended on one (the list has moved by now, `data-highlighted`) is taken again, the same way, until it ends on
   * a row that is seen. To the very last is to the last one seen. Heard on the box, past the list: the field's own keys
   * (`RichEditor` `onKeyDown`) never hear one the list took.
   */
  let stepping = false;
  const pastWaiting = (e: KeyboardEvent) => {
    const onWaiting = () => !!document.querySelector(".mnp-c .mni-more[data-highlighted]");
    if (stepping || !uxV2() || !onWaiting()) return;
    const down = e.key === "ArrowDown" ? !e.metaKey : e.key === "PageDown" || (e.ctrlKey && e.key === "n");
    const up = e.key === "ArrowUp" || e.key === "PageUp" || (e.key === "ArrowDown" && e.metaKey) || (e.ctrlKey && e.key === "p");
    if (!down && !up) return;
    // One after another, never one inside the last: a browser stops scripts called some forty deep, short of a long kind's end.
    stepping = true;
    try {
      for (let left = document.querySelectorAll(".mnp-c .mni-more").length; left > 0 && onWaiting(); left--)
        e.target?.dispatchEvent(new KeyboardEvent("keydown", { key: down ? "ArrowDown" : "ArrowUp", bubbles: true, cancelable: true }));
    } finally {
      stepping = false;
    }
  };
  // Counted as shown while it is (`draftShown`): one more for each composer showing it, one less as it goes or moves on.
  // Not while its pane is kept out of sight: the draft is then one of a thread not on screen.
  createEffect(createMemo(() => (parked() ? null : draftKey())), (key) => {
    if (key === null) return;
    shownDrafts.set(key, (shownDrafts.get(key) ?? 0) + 1);
    return () => {
      const n = (shownDrafts.get(key) ?? 1) - 1;
      if (n > 0) shownDrafts.set(key, n);
      else shownDrafts.delete(key);
    };
  });
  // The draft the field holds the words of: the key on screen until the next one's words are given back, so what is
  // typed or kept in between goes to the thread or place it was typed for, not one opened since.
  let shownKey = untrack(draftKey);
  // The words this composer last kept or was given back (see `flush`).
  let lastKept = "";
  // What the store said of them then: not always the same (blank words and ones held as a secret are kept as none). The
  // store saying anything else since was told so elsewhere: Discard, another tab, an older copy put right (`drafts.ts`).
  let lastStored = "";
  const noteStored = () => void (lastStored = untrack(() => draftOf(shownKey)));
  // Words given back to the shown draft while the member was in the middle of theirs (`waitingWords.ts`), and whether they
  // were spoken: kept in the store before what the field holds, whatever is typed there, and drawn once they pause.
  let returned = "";
  let returnedSpoken = false;
  /** The draft whole, the field holding `words`. */
  const withReturned = (words: string) => [returned, words].filter((w) => w.trim()).join("\n\n");
  /** Takes in what was given back to the shown draft since this composer last kept it. */
  const takeReturned = () => {
    const stored = untrack(() => draftOf(shownKey));
    if (stored === lastStored) return;
    const more = givenBefore(shownKey, lastStored, stored);
    if (more) {
      returned = withReturned("") ? `${more}\n\n${returned}` : more;
      returnedSpoken ||= !dictated() && untrack(() => dictatedOf(shownKey));
      lastStored = stored;
    } else if (!stored.trim()) letGoReturned();
  };
  const letGoReturned = () => {
    returned = "";
    returnedSpoken = false;
  };
  // How many times the shown draft had been moved away when it was given back (`draftMoves`): moved since (a new
  // thread's place switched), the field's words are never written back to where it was (m5).
  let movesAt = draftMoves(shownKey);
  // Every keystroke is kept as it is typed. A phone or an installed app can still be closed between an edit and its
  // input event (a word the keyboard was composing): what the field holds is kept once more as the page is hidden or
  // left. Only words changed here are written, so another tab's newer draft of the same thread is never put back.
  // The thread's open secret ask, when it has one: words that look like a secret are held for its guard.
  const openSecretAsk = () => (props.thread ? m.asks().find((a) => str(a.thread) === props.thread && hasOpenSecret(a)) : undefined);
  /** While a secret ask is open here, words that look like a secret are never kept as a draft (`drafts.ts` writes to
   *  the device at once): the composer is that ask's answer in words, and a value pasted here is never put on disk.
   *  Read with each long paste's words in place of its chip, so one inside a paste counts too. */
  const secretLooking = (words: string) => !!props.thread && !!openSecretAsk() && looksSecret(withoutVaultChips(wordsExpanded(words, shownKey)));
  /** Words with each long paste's in place of its chip, as they would go (a snippet saved from them, a command's draft). */
  const wordsExpanded = (words: string, key = draftKey()) => (words.includes("[[pill:paste:") ? expandInlinePastes(words, pastesIn(key, words)).text : words);
  const keepTyped = (typed: string) => {
    takeReturned();
    const words = returned ? withReturned(typed) : typed;
    const wasHeld = heldDraft(shownKey);
    // Spoken if the held words were, or the store's they are joined with (`noteGiven`): never by another tab's they replace.
    const spoken = wasHeld?.dictated || ((!wasHeld || !!lastStored.trim()) && untrack(() => dictatedOf(shownKey)));
    const held = secretLooking(words);
    // Any paste its chips name that the draft lacks (copied in, back by an undo) is kept first, so another tab never reads
    // the words before the pastes they name. Held, its pastes go with the words: this page alone has them (`pastesIn`).
    if (!held && words.includes("[[pill:paste:")) ensurePastesInDraft(shownKey, words);
    keepDraft(shownKey, held ? "" : words);
    if (held) clearPastes(shownKey);
    // A paste whose chip was just taken out may be what made the words look like the secret asked for: off the device at
    // once, not when the draft is next opened. This page's copy stays, so Undo brings its chip back whole.
    else if (openSecretAsk()) pruneOrphanPastes(shownKey, words);
    // Held words are this page's alone, so opening another thread and coming back gives them back (`givenWords`).
    holdDraft(shownKey, held ? words : "", spoken);
    if (!held && wasHeld && words.trim()) keepDictated(shownKey, spoken);
    noteStored();
    lastKept = typed;
    // Emptied: the words are gone, and the mark that they were spoken with them (`keepDraft` drops it as kept).
    if (!typed.trim()) setDictatedSig(false);
  };
  /** The words are marked as spoken, or the mark taken off: kept with the draft unless a queued message is edited. */
  const setDictated = (spoken: boolean) => {
    setDictatedSig(spoken);
    if (editing()) return;
    const on = spoken || returnedSpoken;
    // A held draft's mark is held with its words: on the device it would say one was there, and outlive a reload.
    const held = heldDraft(shownKey);
    if (held) holdDraft(shownKey, held.words, on);
    if (!held || !on) keepDictated(shownKey, on);
  };
  /** The words a draft is given back with: those this page holds off the device, before any the store was given since
   *  (another tab's); else the store's. */
  const givenWords = (key: string) => {
    const held = heldDraft(key)?.words;
    const stored = draftOf(key);
    if (!held) return stored;
    return stored.trim() ? `${held.trimEnd()}\n\n${stored}` : held;
  };
  const givenDictated = (key: string) => !!heldDraft(key)?.dictated || dictatedOf(key);
  /** Notes the shown draft as given back with `words`; held words joined with the store's are held as one again. Once no
   *  secret is asked for, they are only shown: the device is given them as the member writes on, never by coming back,
   *  and until then they are joined again as the store changes. */
  const noteGiven = (words: string) => {
    letGoReturned();
    lastKept = words;
    noteStored();
    if (heldDraft(shownKey) && lastStored.trim() && untrack(() => secretLooking(words))) untrack(() => keepTyped(words));
  };
  // Whether this hub offers the `/` list and Smart Paste (`feat:composer_superpowers`), followed as each welcome says it.
  // It gates the two ways in alone: the `/` trigger and a long paste made a chip. A chip already in the words is still
  // drawn, opened, checked for secrets and sent with its words whatever the hub says, so no draft loses its text.
  const superpowers = createMemo(() => hasFeature("composer_superpowers"));
  // The `/` list (waves/active #45451): the app's commands, those a feature registered, and this place's snippets.
  // Drawn again when a command comes or goes (`onSlashRegistryChange`).
  const [slashTick, setSlashTick] = createSignal(0, { ownedWrite: true });
  onCleanup(onSlashRegistryChange(() => setSlashTick((n) => n + 1)));
  const slashContext = (draft: string): SlashContext => ({
    thread: props.thread ?? null,
    project: projectId(),
    inProject: inProject(),
    pinned: props.row?.pinned === true,
    settled: str(props.row?.state) === "archived",
    draft,
    chips: !editing(),
  });
  const slashList = createMemo((): SlashCommand[] => (slashTick(), slashCommands(slashContext(""))));
  // Whether the list open is the `/` one (its name follows it).
  const [slashListing, setSlashListing] = createSignal(false, { ownedWrite: true });
  const snippetsScope = () => snippetScope(projectId());
  const snippets = () => snippetsOf(snippetsScope());
  // Words in the composer besides the `/query` being typed: the snippet row reads Save draft as snippet.
  const hasDraftWords = () => !!text().trim().replace(chineseOffered() ? /(^|\s)\/[a-z0-9\u3400-\u9fff-]*$/i : /(^|\s)\/[a-z0-9-]*$/i, "").trim();
  // The `/` list as data: the menu filters and counts it as typed, before a row is drawn (rows drawn only for the
  // open trigger would be counted too late, and the list would close on its first letter).
  const slashData = createMemo((): SlashData => [
    { type: "group", label: t("composer.slash.commands"), items: slashList().map((c) => ({ value: `cmd:${c.id}`, label: c.slug, keywords: [slashSaid(c.title), c.title, ...(c.keywords ?? [])] })) },
    {
      type: "group",
      label: t("composer.snippet.names"),
      items: [
        ...snippets().map((sn) => ({ value: `snip:${sn.id}`, label: sn.slug || sn.title.toLowerCase(), keywords: [sn.title, "snippet"] })),
        // Always a row (the menu takes its rows as the `/` is typed, before the words beside it may be read): drawn as
        // Save draft as snippet while the composer holds words, else New snippet.
        { value: SLASH_SAVE_DRAFT, label: "snippet", keywords: [t("composer.snippet.saveDraftAs"), t("composer.snippet.new"), "Save draft as snippet", "save", "draft", "new"] },
        { value: SLASH_SNIPPETS, label: "snippet", keywords: [t("composer.snippet.manage"), "Manage snippets", "snippets", "manage", "edit"] },
      ],
    },
  ]);
  /**
   * Whether a `/` row is offered for what follows the `/`, and how well: never inside an open fence. What starts a slug
   * offers only the rows whose slug it starts (`/bri` is `/brief`, never a command with "brief" in its name); with no
   * slug of that start, a row's name and keywords find it.
   */
  const slashOffered = (item: { label?: string; keywords?: readonly string[] }, query: string): number => {
    if (field?.inOpenFence()) return 0;
    const score = slashFilter(item, query);
    if (!score) return 0;
    const q = query.trim().toLowerCase();
    const slugLed = !!q && slashData().some((g) => g.items.some((i) => i.label.startsWith(q)));
    return slugLed && !(item.label ?? "").toLowerCase().startsWith(q) ? 0 : score;
  };
  /** What a `/` row draws: its icon, its name and its tokens. */
  const slashRow = (value: string): { icon: string; title: string; meta?: string; slug?: string } => {
    if (value === SLASH_SAVE_DRAFT) return hasDraftWords() ? { icon: "i-save", title: t("composer.snippet.saveDraftAs") } : { icon: "i-plus", title: t("composer.snippet.new") };
    if (value === SLASH_SNIPPETS) return { icon: "i-list", title: t("composer.snippet.manage"), meta: snippets().length ? String(snippets().length) : undefined, slug: "snippet" };
    if (value.startsWith("snip:")) {
      const sn = snippets().find((x) => `snip:${x.id}` === value);
      return { icon: "i-words", title: sn?.title ?? t("composer.snippet.name"), meta: sn ? linesWord(sn.body) : undefined, slug: sn?.slug || undefined };
    }
    const c = slashList().find((x) => `cmd:${x.id}` === value);
    return { icon: c?.icon ?? "i-cmd", title: c ? slashSaid(c.title) : value, meta: c?.meta && slashSaid(c.meta), slug: c?.slug };
  };
  // The snippets' modal: shut, or open on the list or on the draft saved as a new one.
  const [snippetsOpen, setSnippetsOpen] = createSignal<SnippetStart | null>(null, { ownedWrite: true });
  /** Asked for on every press: a load that failed is tried again, though it stands open already. */
  const showSnippets = (start: SnippetStart) => {
    void SnippetModal.preload().catch(() => undefined);
    setSnippetsOpen(start);
  };
  // The vault's picker (`/vault`), over the composer.
  const [vaultOpen, setVaultOpen] = createSignal(false, { ownedWrite: true });
  // This composer, for what is opened over it and puts a chip back (`composerHold.ts`).
  const held: HeldComposer = {
    field: () => field?.element(),
    draft: () => untrack(draftKey),
    takesChips: () => !!field && !untrack(editing),
    words: () => field?.value ?? "",
    caret: () => field?.caret() ?? null,
    insert: (chip, at) => field?.insertChip(chip, at),
    focus: (at) => field?.focus(true, at),
  };
  whileShown(parked, () => registerComposer(held));
  // Another draft shown under it (a new thread's place switched): the picker was the last one's.
  createEffect(draftKey, () => void setVaultOpen(false));
  // The model picker's own open (`Picker` `opener`), and whether the composer opened it from the words (`/model`, or a send
  // with no model): they get the focus back as it closes, here alone (`backFromPicker`), never by ui-sdk, which gives it
  // back however it closed, and a phone's keyboard with it.
  let openPicker: ((mine?: boolean) => boolean) | null = null;
  let pickerFromWords = false;
  const inWords = (el: Element | null | undefined) => !!el && !!field?.element()?.contains(el);
  /** Opens it with no press on its chip. Opened from elsewhere than the words (a button), ui-sdk gives that the focus back. */
  const pickModel = (fromWords = inWords(document.activeElement)): boolean => {
    pickerFromWords = fromWords;
    if (openPicker?.(fromWords)) return true;
    pickerFromWords = false;
    return false;
  };
  /** The words given the focus back, their caret where it was, with no software keyboard raised for it. */
  const wordsBack = () => {
    const el = field?.element();
    if (el) focusQuietly(el, () => field?.focus(true));
  };
  /**
   * The words take the focus back from a picker that closes, their caret where it was: never from what has it meanwhile.
   * `away`: its chip had stepped out, so ui-sdk gave the focus to what is drawn nearest it, the microphone: nobody went there.
   */
  const wordsFromPicker = (away: boolean) => {
    const el = field?.element(), at = document.activeElement;
    if (!el?.getClientRects().length || el.closest("[inert]") || untrack(parked) || inWords(at)) return;
    // A finger's own screen gets here only where the keyboard is wanted up again (`backFromPicker`).
    if (away || focusLost() || at?.closest(".u-mp, .pkp")) touchOnly() ? field?.focus(true) : wordsBack();
  };
  /** The open picker closed (`Picker` `onClose`). */
  const backFromPicker = (away: boolean, left?: boolean, to?: Element | null) => {
    const mine = pickerFromWords;
    pickerFromWords = false;
    // Not from the bar that took the row over, nor from another control a person went to.
    if (untrack(voiceOn) || (to && !inWords(to))) return;
    // On a finger's screen the focus brings the keyboard up: only for one opened from the words that a person closed, not one
    // that went with the address or its chip (`left`). Anywhere else it is a person's place in the page, kept however it
    // closed, and given too where its chip stepped out under it (`away`): never to the microphone beside it.
    if (touchOnly() ? left || !mine : !mine && !away) return;
    // A finger's, within the press that closed it, once the picker has let the page go: iOS raises no keyboard for a focus
    // given a frame later. Else a frame on, so the key that closed it is never typed into the words.
    if (touchOnly() && !openedByKey()) queueMicrotask(() => wordsFromPicker(away));
    requestAnimationFrame(() => wordsFromPicker(away));
  };
  const slashEffects: SlashEffects = {
    insert: (words) => field?.insertBlock(words),
    // Chips only where the field takes them (`RichEditor` `chips`): never into a queued message's edit.
    insertChip: (chip) => void (!editing() && field?.insertChip(chip)),
    insertRef: (kind, id, title) => void (!editing() && field?.insertChip(refChip(kind, id, title ?? id))),
    openModelPicker: () => {
      // Only a picker drawn now: one gone with the composer's row (a thread whose roles are still read) opens nothing.
      if (!openPicker || !box?.querySelector(".comp-r")?.getClientRects().length) return false;
      return pickModel(true);
    },
    pin: (thread, on) => void import("../shell/settle").then((s) => s.pinSaidToast(thread, on)),
    settle: (thread) => void import("../shell/settle").then((s) => s.settleSaid(thread)),
    restore: (thread) =>
      void import("../shell/settle").then((s) =>
        s.restore(thread).answer.then(
          (a) => void (a.ok ? toast(t("composer.box.restored")) : toast({ text: t("composer.box.notRestored"), subtitle: plainReason((a as { reason?: unknown }).reason, t("composer.box.tryAgain")), tone: "fault" })),
          () => toast({ text: t("composer.box.notRestored"), subtitle: t("composer.box.tryAgain"), tone: "fault" }),
        ),
      ),
    // Never the thread shown, nor one with a draft waiting (as Search's Settle idle threads).
    settleIdle: (project) => void import("../shell/settle").then((s) => s.settleIdleSaid(project, [...(props.thread ? [props.thread] : []), ...draftedThreads()])),
    openSnippets: (o) => showSnippets(o?.saveDraft ? "save-draft" : "list"),
    openVaultPicker: () => void (!editing() && setVaultOpen(true)),
    toast: (words) => void toast(words),
    focus: () => field?.focus(true),
  };
  /** A `/` row chosen: its `/query` already taken out of the words (the menu's `insert`). */
  const runSlash = (key: string) => {
    // No stray space left where the `/query` was (what a command puts in spaces itself).
    field?.dropSpaceBeforeCaret();
    if (key === SLASH_SNIPPETS || key === SLASH_SAVE_DRAFT) return showSnippets(key === SLASH_SAVE_DRAFT ? "save-draft" : "list");
    if (key.startsWith("snip:")) {
      const sn = snippets().find((x) => `snip:${x.id}` === key);
      if (sn) field?.insertBlock(sn.body);
      return;
    }
    const cmd = slashList().find((c) => `cmd:${c.id}` === key);
    if (!cmd) return;
    const draft = wordsExpanded(field?.value ?? text()).trim();
    try {
      cmd.run(slashContext(draft), slashEffects);
    } catch (err) {
      console.error("composer: a / command", err);
      toast({ text: t("composer.slash.failed"), subtitle: `/${cmd.slug}`, tone: "fault" });
    }
  };
  // No longer offered (a welcome from a hub that does not say it): a `/` list or the snippets left open go with it. The
  // menu alone would keep its list up until the next key.
  createEffect(superpowers, (on) => {
    if (on) return;
    if (menu.getMatch()?.trigger === "/") menu.close();
    if (untrack(snippetsOpen)) setSnippetsOpen(null);
    setVaultOpen(false);
  });
  /** A snippet put in from its modal: at the caret, the modal shut. */
  const insertSnippet = (sn: Snippet) => {
    // Read while the modal has the focus: given back as it closes, the browser puts the caret where it likes. None (a
    // draft put in meanwhile): the end.
    const at = field?.caret() ?? null;
    setSnippetsOpen(null);
    requestAnimationFrame(() => {
      field?.focus(!!at, at);
      field?.insertBlock(sn.body);
    });
  };
  // Smart Paste: a long paste is a chip in the words where it was pasted, its words kept with the draft
  // (`smartPaste.ts`); while a queued message is edited, by this page alone, as the edit itself. The draft's pastes are
  // read before its words are drawn, so each chip in them is drawn as one.
  untrack(() => pastesFor(draftKey()));
  /** Words pasted with no file: more than 40 lines become a chip at the caret, not words in the field. */
  const takePaste = (words: string): boolean => {
    // Not offered here: a long paste is words in the field, as any paste.
    if (!superpowers()) return false;
    // Words that look like a secret while a secret ask is open are never kept on the device (`secretLooking`): the
    // field takes them, and the draft holds nothing of them.
    if (!field || !isSmartPaste(words) || secretLooking(words)) return false;
    if (editing() && !editPastes) return false;
    const p = editing() ? makePaste(words) : addPaste(draftKey(), words);
    field.insertPaste(pasteChipFor(p));
    unmark?.();
    calmSecretGuard(props.thread ?? null);
    announce(t("composer.paste.kept", { what: pasteMetrics(words) }));
    return true;
  };
  // The paste open in its editor (`PasteModal`): its id, and its chip's own (one paste may have two chips).
  // `text`: edits given back after they were let go (`Edits discarded`, Undo).
  const [pasteOpen, setPasteOpen] = createSignal<{ id: string; tokenId?: string; text?: string } | null>(null, { ownedWrite: true });
  // Kept in a plain variable too: Enter can come in the same task as the press that opened it.
  let pasteOpenNow = false;
  // Whether a key opened it: on a finger's screen, only then do the words take the focus back (no keyboard raised).
  let pasteByKey = false;
  const openPaste = (id: string, tokenId?: string, text?: string) => {
    if (!pasteOf(id)) return;
    pasteOpenNow = true;
    pasteByKey = openedByKey();
    setPasteOpen({ id, tokenId, ...(text !== undefined ? { text } : {}) });
  };
  /** Let go of the open paste: edits not saved are offered back once (`Edits discarded`, Undo), never asked about. */
  const dismissPaste = (unsaved: string | null) => {
    const at = pasteOpen();
    closePaste();
    if (!at || unsaved === null) return;
    // Let go of by leaving the thread: said, with no Undo, which would open this thread's paste over the next one.
    if (untrack(parked)) return void toast({ text: t("composer.paste.discarded"), subtitle: pasteMetrics(unsaved) });
    discarded = toast({ text: t("composer.paste.discarded"), subtitle: pasteMetrics(unsaved), actions: [{ label: t("composer.box.undo"), run: () => openPaste(at.id, at.tokenId, unsaved) }], undoShortcut: true });
  };
  let discarded: string | undefined;
  onPark(parked, () => {
    if (discarded !== undefined) dismissToast(discarded);
    discarded = undefined;
  });
  /** The words, where they take the focus back as the paste's editor closes; null where that would raise the keyboard. */
  const pasteBack = () => ((!touchOnly() || pasteByKey) && field?.element()) || null;
  const closePaste = () => {
    pasteOpenNow = false;
    setPasteOpen(null);
    // As soon as the sheet has let the page go, the caret with it: before any key can come. The sheet hands it the focus
    // too (`returnTo`), and goes on trying where the page was not let go yet. A frame on where a press closed it on a
    // phone or a tablet: a focus given within the press is what raises Safari's software keyboard.
    const back = pasteBack();
    if (!back) return;
    if (pressRaisesKeyboard(back)) requestAnimationFrame(wordsBack);
    else queueMicrotask(wordsBack);
  };
  /**
   * A paste's change taken back from its toast. The button pressed goes with the toast, so the words take the focus in
   * its place: never from anything else that has it, nor where that would raise the software keyboard (on a tablet with a
   * mouse, a frame on: `pressRaisesKeyboard`).
   */
  const undoPaste = (undo: () => boolean) => () => {
    if (undo()) sync();
    else toast(t("composer.paste.noUndo"));
    if (touchOnly() && !openedByKey()) return;
    const back = () => {
      if (focusLost() || document.activeElement?.closest(TOAST_HOST)) wordsBack();
    };
    const to = field?.element();
    if (!to || !pressRaisesKeyboard(to)) return back();
    const letGo = holdUndo(() => to);
    requestAnimationFrame(() => {
      letGo();
      back();
    });
  };
  /** The words as the field holds them now, kept as the draft (a chip changed in place: replaced, taken out, put back). */
  const sync = () => {
    if (!field) return;
    setText(field.value);
    if (!editing()) keepTyped(field.value);
  };
  /** A paste's words changed in its editor: kept with the draft, or by this page alone once the message looks like a secret. */
  const rewritePaste = (id: string, words: string) => {
    const was = pasteOf(id);
    if (!was) return;
    const all = field?.value ?? text();
    const now = { ...was, text: normalizeLines(words) };
    // A queued message's edit is no draft: its pastes are this page's alone.
    if (editing()) return takePastes([now]);
    const held = secretLooking(expandInlinePastes(all, pastesIn(draftKey(), all).map((p) => (p.id === id ? now : p))).text);
    // Off the device before this page takes the new words: what the draft keeps is read over this page's copy.
    if (held) clearPastes(draftKey());
    takePastes([now]);
    if (held) return;
    ensurePastesInDraft(draftKey(), all);
    changePaste(draftKey(), id, words);
  };
  const pasteActions = {
    save: (words: string) => {
      const at = pasteOpen();
      if (!at) return;
      // Emptied whole: taken out, as Remove does.
      if (!words.trim()) {
        removeOpenPaste();
        return;
      }
      rewritePaste(at.id, words);
      // The words naming it are kept again too: thrown away elsewhere while its editor was open, they are the member's now.
      sync();
      closePaste();
    },
    expand: (words: string) => {
      const at = pasteOpen();
      if (!at || !field) return;
      // Nothing to put in its place: taken out, as Remove does.
      if (!words.trim()) {
        removeOpenPaste();
        return;
      }
      // Its words as edited are its own from here: an Undo brings the chip back with them.
      if (pasteOf(at.id)?.text !== words) rewritePaste(at.id, words);
      closePaste();
      const undo = field.replacePasteChip(at.id, words, at.tokenId);
      sync();
      toast({ text: t("composer.paste.expanded"), subtitle: pasteMetrics(words), actions: [{ label: t("composer.box.undo"), run: undoPaste(undo) }], undoShortcut: true });
    },
    remove: () => removeOpenPaste(),
  };
  /** The open paste's chip taken out of the words, with Undo. */
  function removeOpenPaste() {
    const at = pasteOpen();
    if (!at || !field) return;
    const p = pasteOf(at.id);
    closePaste();
    const undo = field.removePasteChip(at.id, at.tokenId);
    sync();
    toast({ text: t("composer.paste.removed"), subtitle: p ? pasteMetrics(p.text) : undefined, actions: [{ label: t("composer.box.undo"), run: undoPaste(undo) }], undoShortcut: true });
  }
  // Stepping through the member's past messages (Up and Down, `composerHistory.ts`): read as keys come, never drawn.
  // While a past message is shown, the draft is the one stashed as the history was entered, not what the field holds.
  let hist: HistoryState = IDLE;
  // Whether a past message is shown (Up), as a signal too: the Dictated pill is the draft's, never a past message's.
  const [browsingNow, setBrowsingNow] = createSignal(false, { ownedWrite: true });
  // How many messages back the one shown is (1: the last one sent), for the row to say.
  const [histBack, setHistBack] = createSignal(0, { ownedWrite: true });
  const setHist = (h: HistoryState) => {
    hist = h;
    setBrowsingNow(browsing(h));
    setHistBack(browsing(h) ? h.snapshot.length - h.index : 0);
  };
  // Counts what may make an answer the hub gives the history late stale: any key but a modifier, an edit, another
  // draft, a send, a press in the words. An answer is used only if nothing counted since it was asked for.
  let histGen = 0;
  // The long pastes the past messages' chips name, as each page of them came: held as one is shown (`recall`).
  let histPastes: readonly PasteWords[] = [];
  const draftNow = () => (browsing(hist) ? (hist.stash?.text ?? "") : (field?.value ?? text()));
  const flush = () => {
    // A citation's or a note's comment open above the box: what it holds is kept with this draft too (left open).
    persistNoteEdits(shownKey);
    if (!field || editing() || draftMoves(shownKey) !== movesAt) return;
    const words = draftNow();
    if (words !== lastKept) keepTyped(words);
  };
  /** A past message, or the draft given back: in the field with the caret at its end. */
  const recall = (load: NonNullable<Step["load"]>, opts: { focus?: boolean } = {}) => {
    if (!field) return;
    // The words held by the secret guard (a past message that looks like one) are no longer the ones shown.
    calmSecretGuard(props.thread ?? null);
    field.load(browsing(hist) ? holdSentPastes(load.text, histPastes) : load.text);
    setText(field.value);
    setTagPicks(load.tagPicks ?? []);
    if (opts.focus !== false) field.focus();
  };
  /** Whether the words have the focus: a late answer is put in only while they still do, and never takes it. */
  const wordsFocused = () => {
    const el = field?.element();
    return !!el && typeof document !== "undefined" && !!document.activeElement && el.contains(document.activeElement);
  };
  /** The history as Up enters it. */
  const readHistory = (): PastMessages => (props.historyPage ? props.historyPage() : { items: props.history?.() ?? [], oldestSeq: null });
  /** Up with nothing to step to yet (a long thread whose page from the hub is on its way): entered once it comes, if nothing moved since. */
  const enterLate = (asked: Promise<PastMessages | null>) => {
    const gen = histGen;
    void asked.then(
      (got) => {
        if (!got?.items.length || gen !== histGen || !field || editing() || browsing(hist) || !wordsFocused()) return;
        histPastes = got.pastes ?? [];
        const step = historyKey(hist, "ArrowUp", field.caretPosition(), { history: got.items, draft: field.value, tagPicks: tagPicks(), oldestSeq: got.oldestSeq });
        setHist(step.state);
        if (step.load) recall(step.load, { focus: false });
      },
      () => {},
    );
  };
  /** Up at the oldest message shown: the hub's older ones, if it has any, put before it and stepped onto. */
  const olderLate = () => {
    const asked = props.moreHistory?.(hist.oldestSeq ?? Number.MAX_SAFE_INTEGER);
    if (!asked) return;
    const gen = histGen;
    void asked.then(
      (got) => {
        if (!got || gen !== histGen || !field || editing() || !browsing(hist) || hist.index !== 0 || !wordsFocused()) return;
        histPastes = [...(got.pastes ?? []), ...histPastes];
        const step = prependOlder(hist, got.items, got.oldestSeq);
        setHist(step.state);
        if (step.load) recall(step.load, { focus: false });
      },
      () => {},
    );
  };
  // The draft of the thread or place on screen, given back when it is opened
  // (and after a reload); the one left is kept first.
  createEffect(draftKey, (key) => {
    if (key !== shownKey) (flush(), flushDraftSync(shownKey));
    openDraft(key);
  });
  function openDraft(key: string) {
    setHist(IDLE);
    histGen++;
    shownKey = key;
    movesAt = draftMoves(key);
    const words = givenWords(key);
    // Its pastes read before its words are drawn (each chip drawn as one), and those no chip names let go.
    pastesFor(key);
    pruneOrphanPastes(key, words);
    setDictatedSig(untrack(() => givenDictated(key)));
    noteGiven(words);
    setText(words);
    setEditing(null);
    field?.load(words);
  }
  // Back on screen, as opened again: the draft, never a past message left showing, and with what was written in it
  // elsewhere meanwhile. A file still going into it, or a queued message being edited, is no draft yet: as it was left.
  onUnpark(parked, () => {
    if (untrack(editing) || field?.serialized().pending) return;
    untrack(() => openDraft(shownKey));
  });
  // The draft's pastes changed in the store (here, in another tab, or an older copy put right): their chips follow.
  createEffect(
    () => pastesFor(draftKey()),
    (pastes) => takePastes(pastes),
  );
  // Whether the member is in the middle of the words here: an input method composing one, or a key typed just now. What
  // another device wrote in this draft (`draftSync.ts`) waits until they are not.
  let composingNow = false;
  let typedAt = -Infinity;
  const inTheWords = () => composingNow || performance.now() - typedAt < TYPING_MS;
  onCleanup(holdDraftSync((key) => key === shownKey && inTheWords()));
  const [followTick, setFollowTick] = createSignal(0, { ownedWrite: true });
  let followTimer: ReturnType<typeof setTimeout> | undefined;
  const followSoon = () => {
    clearTimeout(followTimer);
    followTimer = setTimeout(() => setFollowTick((n) => n + 1), TYPING_MS / 3);
  };
  onCleanup(() => clearTimeout(followTimer));
  // The words the secret guard holds as they stood when it did: nothing is drawn beside them while it asks what becomes of
  // them, or moving them would take that too.
  let guarded: string | null = null;
  const guardedNow = () => guarded !== null && field?.value === guarded;
  /** The words given back put before what the field holds (or the draft stashed under a past message shown), and the whole
   *  of it the draft from here on. */
  const drawReturned = () => {
    if (!field) return;
    // Spoken by the draft's own mark too, where it came after the words.
    const [words, spoken] = [returned, returnedSpoken || untrack(() => dictatedOf(shownKey))];
    pastesFor(shownKey);
    if (browsing(hist)) {
      const text = withReturned(hist.stash?.text ?? "");
      letGoReturned();
      setHist({ ...hist, stash: { text, tagPicks: hist.stash?.tagPicks ?? [] } });
      keepTyped(text);
    } else {
      letGoReturned();
      histGen++;
      field.prepend(words);
      keepTyped(field.value);
      setText(field.value);
    }
    if (spoken) setDictated(true);
  };
  // The draft on screen changed elsewhere: the field follows, so words thrown away are not kept again from here. Never
  // over what the member has here that the store does not hold (typed since, held as a secret, a file still uploading), nor
  // under a queued message being edited (its draft is read again after, `clear`) or a paste open in its editor (read
  // again as it closes), nor for a draft moved away. Words given back to it (`waitingWords.ts`) go before what the member
  // has here instead, once they pause: neither is lost.
  createEffect(
    () => ({ key: draftKey(), words: draftOf(draftKey()), paste: pasteOpen(), again: followTick() }),
    ({ key, words, paste }) => {
      if (key !== shownKey || (words === lastStored && !returned) || editing() || paste || draftMoves(key) !== movesAt) return;
      // Held words no secret is asked for any more are shown, not kept (`noteGiven`): untouched, they are joined again with
      // what the store says now, so the next key never writes older words over another tab's newer ones or its send.
      const shown = untrack(() => givenWords(key));
      const joined = !returned && !!heldDraft(key) && !untrack(() => secretLooking(shown));
      if (!joined) takeReturned();
      if (returned && lastStored === untrack(() => draftOf(key))) return inTheWords() || guardedNow() ? followSoon() : drawReturned();
      // Another device's words (taken in by another tab, say) wait for the word being composed, and for a pause.
      if (hasFeature("synced_drafts") && inTheWords()) return followSoon();
      const kept = returned ? withReturned(lastKept) : lastKept;
      if (draftNow() !== lastKept || (!joined && kept.trim() && kept !== lastStored) || field?.serialized().pending) return;
      letGoReturned();
      lastKept = shown;
      lastStored = words;
      // Its pastes read before its words are drawn, as a draft opened. One these words name and the draft no longer holds
      // (let go with an older copy's words, `pruneOrphanPastes`, before the journal gave these back) is held again.
      pastesFor(key);
      if (!secretLooking(words)) ensurePastesInDraft(key, words);
      setDictatedSig(untrack(() => givenDictated(key)));
      if (!shown) dropKeptTail(props.thread);
      if (browsing(hist)) {
        // A past message is shown (Up): the draft is the one stashed under it, given back by Down or Escape.
        setHist({ ...hist, stash: { text: shown, tagPicks: shown ? (hist.stash?.tagPicks ?? []) : [] } });
        return;
      }
      histGen++;
      setText(shown);
      if (!shown) setTagPicks([]);
      if (!shown || joined) calmSecretGuard(props.thread ?? null);
      // The caret stays where it stood, as far as the new words go.
      const caret = hasFeature("synced_drafts") && wordsFocused() ? field?.caret() : null;
      field?.load(shown);
      if (caret && shown) field?.focus(true, caret);
    },
  );
  const onHidden = () => document.visibilityState === "hidden" && flush();
  // Kept at once before a draft is moved (`transferDraft`), a word still being composed included (m5).
  onCleanup(onDraftFlush(flush));
  // Kept as its thread goes out of sight, as when it closes; what the composer had opened over the page goes with it.
  const putAway = () => {
    histGen++;
    flush();
    flushDraftSync(shownKey);
  };
  whileShown(parked, () => {
    window.addEventListener("pagehide", flush);
    document.addEventListener("visibilitychange", onHidden);
    return () => {
      window.removeEventListener("pagehide", flush);
      document.removeEventListener("visibilitychange", onHidden);
    };
  });
  onPark(parked, () => {
    putAway();
    clearTimeout(restTimer);
    setWriting(false);
    setVaultOpen(false);
    setSnippetsOpen(null);
    if (untrack(listing)) menu.close();
  });
  onCleanup(putAway);
  const cites = () => citesFor(draftKey());
  // Passages quoted for this draft (`cites.ts`: from a selection in the thread, or a deliverable read beside it, maybe
  // while this composer was not drawn): each goes into the words at the caret, on its own line, the reply typed under
  // it, and off the list. Not while a queued message is edited in the field, nor while Up shows a past message there
  // (the draft is stashed meanwhile): they wait for the draft to come back.
  const [fieldOn, setFieldOn] = createSignal(false, { ownedWrite: true });
  createEffect(
    // Nor out of sight: they go in, and the caret after them, as the thread is back.
    () => ({ list: cites(), key: draftKey(), on: fieldOn() && !parked(), busy: !!editing() || browsingNow() }),
    ({ list, key, on, busy }) => {
      if (!list.length || !on || busy || !field) return;
      let took = 0;
      for (const c of list) {
        if (!field.insertQuote(c.excerpt, c.comment)) break;
        dropCite(key, c.id);
        took++;
      }
      // With a keyboard the caret waits under the quote; a phone's keyboard is not raised for it.
      if (took && !touchOnly()) field.focus(true);
    },
  );
  // Comments and references waiting in the draft: sent with the words as one message.
  const extras = () => (editing() ? { notes: [], refs: [] } : { notes: notesFor(draftKey()), refs: refsFor(draftKey()) });
  const hasExtras = () => extras().notes.length + extras().refs.length > 0;
  // A long draft: whether its words are past what the box shows, and whether the box was opened up to the thread's own
  // height to write it. Closed again by Escape, the same button, or the words going; neither on a hub that does not
  // offer it.
  const [longDraft, setTall] = createSignal(false, { ownedWrite: true });
  const [opened, setExpanded] = createSignal(false, { ownedWrite: true });
  const tall = () => uxV2() && longDraft();
  const expanded = () => uxV2() && opened();
  // Measured against the box's own cap, so never while it is opened (the cap is the thread's then): as its words change,
  // as it is closed again, and as the box is resized (`measureSoon`, from its observer).
  let measureFrame = 0;
  onCleanup(() => cancelAnimationFrame(measureFrame));
  const measureSoon = () => {
    cancelAnimationFrame(measureFrame);
    measureFrame = requestAnimationFrame(() => {
      const el = field?.element();
      if (!el || !uxV2() || opened() || !text()) return;
      // Against its cap, not its own height: a chip's edge stands a few px past a short draft's lines.
      setTall(el.scrollHeight > parseFloat(getComputedStyle(el).maxHeight) + 1);
    });
  };
  createEffect(
    () => [text(), expanded()] as const,
    ([words]) => {
      if (!words) (setTall(false), setExpanded(false));
      measureSoon();
    },
  );
  const toggleTall = () => {
    setExpanded(!expanded());
    field?.focus(true);
    // A project's page scrolls, with the composer at its end: kept in view as it grows.
    const page = box?.closest(".main.dk");
    if (page) requestAnimationFrame(() => (page.scrollTop = page.scrollHeight));
  };
  /** A phone's thread nobody writes in now (nor picks a vault item or a snippet for), nothing in its words and its model known (or its
   *  project's to pick). */
  const rests = () => phone() && !!props.thread && !writing() && !over() && !text().trim() && !hasExtras() && !editing() && !vaultOpen() && !snippetsOpen() && !voiceOn() && !whySent() && !openSecretAsk() && (inProject() || !!current().model);
  // Attach is the system file chooser itself: each chosen file goes up at the caret, and the input is cleared for the next pick.
  const fileInput = createFileInputController();
  const [over, setOver] = createSignal(false);
  // Why a message with comments or references was not taken, until the next send.
  const [whySent, setWhySent] = createSignal("");
  // Another message shown over a slow send (an upload's refusal) cleared while the send still waits: what the watch says
  // of it (still sending, or the hub out of reach) is shown again at once (`slowSend.ts` never says over another).
  createEffect(
    () => whySent() === "",
    (empty) => {
      if (empty) slowSend?.line(status()?.line === "open");
    },
  );
  // A refusal that stands until the next try is not cleared first (an upload still on its way, the hub out of reach):
  // the same words again draw nothing new, so they are said again here (`sayNote` says each new appearance).
  const refuseAgain = (words: string) => (untrack(whySent) === words ? announce(sentSaid(words), { urgent: true }) : setWhySent(words));
  // Why a new thread's first message was not taken, said where its draft is once the screen is back on it.
  createEffect(
    () => sendErrorFor(draftKey()),
    (why) => {
      if (!why) return;
      setWhySent(why);
      tookSendError(untrack(draftKey));
    },
  );
  // The threads the draft references, watched (on a working set asked for by id: `useChosenThreads`), so a refusal that
  // names one reads its row even when no other view watches it. What came is kept for the draft (`seenRefThreads`, let
  // go when the draft changes, `keptRows`): a send clears its references at once, before a refusal of them comes back.
  const refThreadIds = createMemo(() => [...new Set(extras().refs.filter((r) => r.kind === "thread" && r.id).map((r) => r.id))].sort(), {
    equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]),
  });
  const refThreadsById = useChosenThreads(refThreadIds);
  const seenRefThreads = keptRows();
  createEffect(
    () => [draftKey(), refThreadsById()] as const,
    ([key, rows]) => seenRefThreads.take(key, rows),
  );
  // Whether a thread a refusal names is one of the assistant's conversations, by the rows this device has.
  const isAssistant = (tid: string) =>
    isAssistantThread((seenRefThreads.get(tid) ?? refThreadsById().get(tid) ?? peek("thread", tid)) as Row | null | undefined, str(m.workspace()?.assistant_thread) || null, tid);
  // The draft's tags while a queued message is edited in its place.
  let draftTags: string[] = [];
  // Set by a send that waits on its files, for the `clear` that follows it.
  let keepPasteCopies = false;
  const clear = () => {
    const was = draftNow();
    setHist(IDLE);
    histGen++;
    if (editing()) {
      // A queued message's edit done or let go: the draft it stood in for comes back, as kept.
      const words = givenWords(shownKey);
      setDictatedSig(givenDictated(shownKey));
      noteGiven(words);
      setEditing(null);
      // The edit's pastes were this page's alone: let go with it, but any the draft names.
      forgetPastes(was, words);
      pastesFor(shownKey);
      setText(words);
      setTagPicks(draftTags);
      draftTags = [];
      field?.load(words);
      return;
    }
    clearCites(draftKey());
    clearAttached(draftKey());
    // Let go first, or its own words would keep this page's copy of the pastes sent with them (`forget`).
    holdDraft(draftKey(), "");
    // Given back and not drawn yet, words were no part of it: they stay, and the pastes they name.
    takeReturned();
    // A send waiting on its files keeps this page's copy of its pastes: an Edit back brings their chips back with them.
    pruneOrphanPastes(draftKey(), returned, { forget: !keepPasteCopies });
    if (!keepPasteCopies) forgetPastes(was, returned);
    keepPasteCopies = false;
    keepTyped("");
    setText("");
    setDictated(false);
    setTagPicks([]);
    // Sent: an undo never gives the words back as a draft.
    field?.clearSent();
  };
  /**
   * A refused message's words, back in the field its send emptied. A file put in since and still uploading is no words yet
   * (`serialize`), so that field reads as empty: the words go before its chip, never in its place (`load` would stop it).
   */
  const putBack = (words: string) => {
    if (!field?.serialized().pending) field?.load(words);
    else if (words) field.prepend(words);
  };
  // Words taken back from this thread's queue (its wait cancelled): after what the draft holds, with their tags,
  // comments and references, to be sent again.
  createEffect(givenBack, (g) => {
    if (!g || !props.thread || g.thread !== props.thread) return;
    tookBack();
    if (editing()) clear();
    // A quote's comment open in the field: kept in its words first, so the draft read here carries it.
    flushNoteEdits(draftKey());
    const had = draftNow().trim();
    const picks = browsing(hist) ? (hist.stash?.tagPicks ?? []) : tagPicks();
    setHist(IDLE);
    histGen++;
    const back = holdSentPastes(g.words, g.pastes);
    // A file still uploading here stays, as in `putBack`: the words given back go before all the field holds.
    const uploading = !!field?.serialized().pending;
    if (uploading && back) field?.prepend(back);
    const words = uploading ? (field?.value ?? "") : [had, back].filter(Boolean).join("\n\n");
    keepTyped(words);
    setText(words);
    if (g.dictated) setDictated(true);
    setTagPicks([...picks, ...g.picks.filter((k) => !picks.includes(k))]);
    if (g.notes.length || g.refs.length) restoreAttached(draftKey(), g.notes, g.refs);
    if (!uploading) field?.load(words);
  });
  /**
   * The hub refused a new thread's first message: the thread is left with nothing in it and goes, so no empty "New
   * thread" stays behind. Only ever on the hub's explicit no, never on an error of the page's own; and only while it
   * still holds nothing else (`untouched`), nor a message sent into it waits here on its files (`outgoing`; a new
   * discussion's own, sent behind its first message, waits for no thread yet): a refusal come late, after the member
   * wrote in it again or anything else happened there, leaves it. The hub removes it only if it is empty then
   * (`only_if_empty`): one written in from another device meanwhile stays. The one place a composer removes a thread;
   * says whether it asked for the removal (the hub may still keep it, written in elsewhere since: then the caller has
   * rolled back as if it went, and the thread stays with what was written in it).
   */
  const removeEmptyThread = (tid: string, refused: { pending?: string; cmd?: string } = {}): boolean => {
    const p = the();
    let row: Row | null | undefined;
    try {
      row = p.row("thread", tid);
    } catch {
      row = undefined;
    }
    if (!untouched(tid, row, refused)) return false;
    if (outgoing().some((i) => i.thread === tid)) return false;
    void p.send("thread.remove", { thread: tid, only_if_empty: true }).answer.catch(() => {});
    return true;
  };
  /**
   * A message that waited on its files, just sent (`thread.send_attached`): queued in the device's copy under the
   * command's id until the hub's row holds it (`predict.ts`), its entry there never listed as queued nor drawn as sent
   * while the upload's own bubble or strip row still draws it (`sentForUpload`), which goes once the answer is in: taken,
   * the queue's entry is drawn in the same beat (`gone`, `dispatchNow`), never a frame after it with neither drawn.
   * Refused, it was never on its way to a turn.
   */
  const heldUntilAnswered = (sent: { id: string; answer: Promise<{ ok: boolean }> }, gone: (run: () => void) => void) => {
    predictedHere(sent.id);
    const release = sentForUpload(sent.id);
    // The upload's own keeps drawing one refused: let go once the answer's callers are done.
    const refused = () => (droppedHere(sent.id), void setTimeout(release, 0));
    sent.answer.then((a) => (a.ok ? gone(release) : refused()), refused);
  };
  /**
   * A new thread's row as it is sent (`pendingCreate.ts`): what `thread.create` draws of `args`, on the model, harness,
   * effort and speed this composer shows (a default is not said to the hub, but the thread runs on it), called what the
   * hub will call it by its first message. The thread's pane draws with it from its first frame.
   */
  const rowSent = (args: Record<string, unknown>, c: Choice, first: FirstMessage): Row => {
    const made = newThreadRow(args as Row, { member: str(status()?.member), now: Date.now(), discussionTarget: discussionTarget(), bumpedRev: 0 });
    const runs = args.project ? {} : { model: c.model ?? null, harness: c.harness ?? null, ...(c.effort ? { effort: c.effort } : {}), ...(c.speed ? { speed: c.speed } : {}) };
    return { ...made, ...runs, title: str(made.title) || firstTitle(first, titleNow) };
  };
  /**
   * Send while a file uploads (`uploadSend.ts`): the field's words and chips, its uploads and what goes with them are
   * taken as they are now, the composer empties as for any send, and the message is sent once its files are kept. What
   * sends it reads nothing of the screen later (the member may be elsewhere by then): only what is taken here.
   */
  const sendLater = (
    how: "send" | "queue",
    at: { spoken: boolean; citedNow: Citation[]; x: { notes: PendingNote[]; refs: PendingRef[] }; b: Brief | null; pasted: SmartPaste[]; dictation?: DictationHandle | null },
  ) => {
    if (!field) return;
    const { citedNow, x, b, pasted } = at;
    const dictation = at.dictation ?? null;
    // Spoken words still being written down go signed as dictated once they come (`uploadSend.ts` splices them in).
    const spoken = at.spoken || !!dictation;
    const thread = props.thread ?? null;
    const key = draftKey();
    // The draft it was written in, for the hub to let go with it (`draftSync.ts`): as it is now, never one begun since.
    const sentIn = sentDraft(key, { waits: true });
    const tagged = mentions() as unknown as Json[];
    const picks = tagPicks();
    // The words as they go once the files are kept: signed if spoken, the citations above them, as Send writes them.
    // Each long paste's words in place of its chip, marked as one, from the pastes as they were at Send.
    // Each vault chip as the link a message carries, before the pastes: a token in a pasted text is that text's own.
    const compose = (text: string) => withCitations(citedNow, signedIf(pastesToSend(vaultsAsLinks(text.trim()), pasted).text, spoken));
    let dispatch: OutgoingInput["dispatch"];
    let placement: "bubble" | "strip";
    // A new discussion's: the thread its first waiting message makes (`leadFor`), else one of its own.
    let lead: ReturnType<typeof newThread> | null = null;
    if (thread) {
      // Queued for a staged target: stamped with it, and never steered into a turn running elsewhere.
      const target = stamp();
      const steerIntent = how === "send" && steers() && !queuesInstead();
      placement = how === "send" && !queuesInstead() ? "bubble" : "strip";
      // The member's reply in an agent's or the hub's discussion moves it into their Discussions, once it was taken.
      const pinOnOk = pinOnReply(thread, props.row);
      const inProj = inProject();
      const reason = (a: unknown) => attachReason(a, { inProject: inProj, isAssistant, receiver: thread });
      dispatch = (text, inline, gone) => {
        // A secret asked for in this thread since Send (its words were still being written down then): words that look
        // like one are held, never sent as a message; the bubble offers Edit, so they can go where the secret is asked.
        // Read with each long paste's words in place of its chip, as they would go.
        if (dictation && looksSecret(withoutVaultChips(expandInlinePastes(text, pasted).text)) && untrack(m.asks).some((a) => str(a.thread) === thread && hasOpenSecret(a))) return Promise.resolve(HELD_AS_SECRET);
        const words = withKeptTail(thread, compose(text));
        const attached = (steer: boolean) => {
          const args = { ...sendArgs(thread, words, x.notes, x.refs, steer, tagged, inline), ...sentIn };
          sentHere(thread);
          return send("thread.send_attached", !steer && target ? { ...args, execution_target: target as unknown as Json } : args);
        };
        // Sent as a message (never a steer, which is queued nowhere): drawn by the upload's own until answered.
        const go = (steer: boolean) => {
          const sent = attached(steer);
          if (!steer) heldUntilAnswered(sent, gone);
          return sent;
        };
        return new Promise<string | null>((done) => {
          // Still running as it goes: given to that turn (a turn that ended meanwhile takes it as a message).
          if (steerIntent && str(the().row("thread", thread)?.state) === "running")
            return void steerAttached((steer) => (go(steer).answer as unknown as Promise<SteerAnswer>).then(pinOnOk), null, (a) => done(a ? reason(a) : t("composer.box.notSent"))).then(() => done(null));
          go(false).answer.then(
            (a) => done(pinOnOk(a).ok ? null : reason(a)),
            () => done(t("composer.box.notSent")),
          );
        });
      };
    } else {
      placement = "strip";
      const p = the();
      const lane = leadFor(key) ?? newThread(p.newId("thr_"));
      lead = lane;
      const c = current();
      const model = createdOn(c, says(), inProject());
      rememberModel(model);
      const project = props.project ?? null;
      const from = place();
      const createArgs = (id: string) => ({
        id,
        project,
        title: b ? b.title : "",
        ...model,
        ...(c.place ? { place: c.place } : {}),
        ...(c.target ? { target: c.target } : picked() && !c.place && discussionTarget() ? { anywhere: true } : {}),
      });
      const carry = b?.deliverableCarry ?? null;
      const inProj = !!props.project;
      /** Said by this draft's composer while it shows; elsewhere the message's own failed state says it. */
      const here = () => mounted && draftKey() === key;
      dispatch = async (text, inline, gone) => {
        const words = compose(text);
        const body = b ? withBrief(words, b) : words;
        // Sent behind a message that already made the thread: into it, never a second one. Opened once, by the first of
        // its messages the hub takes (`landed`).
        const makes = !lane.made();
        const opens = !lane.landed();
        const id = lane.id;
        if (makes) {
          const args = createArgs(id);
          notePendingCreate(id, { project, row: rowSent(args, c, { text: body, refs: x.refs, notes: x.notes.length }) });
          let a: Awaited<ReturnType<typeof p.send>["answer"]> | null;
          try {
            a = await p.send("thread.create", args).answer;
          } catch {
            a = null;
          }
          // Thrown by the page: nothing waits on a row it may never get, so Retry starts clean.
          if (!a) {
            forgetPendingCreate(id);
            return t("composer.box.notSent");
          }
          if (!a.ok) {
            forgetPendingCreate(id);
            const r = (a as { rejected?: { why?: unknown; needs?: unknown; reason?: unknown } }).rejected;
            if (str(r?.why) === "not_set_up") {
              hub.refresh();
              const why = str(r?.reason) || t("composer.box.connectWhy");
              // What to connect, shown where it was sent from, as any new discussion refused for it shows it.
              if (here()) {
                setWhySent("");
                setSetup({ reason: why, needs: ((r?.needs as string[] | undefined) ?? []).map(str) });
              }
              return why;
            }
            return plainReason((a as { reason?: unknown }).reason, t("composer.box.notSent"));
          }
          lane.setMade(true);
        } else sentHere(id);
        const sent = p.send("thread.send_attached", { ...sendArgs(id, body, x.notes, x.refs, false, tagged, inline), ...sentIn });
        heldUntilAnswered(sent, gone);
        const s = await sent.answer.catch(() => null);
        // Thrown by the page, not refused by the hub: the thread may hold the message, so it stays.
        if (!s) return null;
        if (!s.ok) {
          // Refused: a thread made for it goes while it holds nothing else (`removeEmptyThread`), and Retry, or what
          // waits behind it, makes a fresh one. One kept (written in meanwhile, here or elsewhere) is never opened from
          // under the member. This message, failed, and the new discussion's own messages behind it stay in this
          // draft's strip (not `landed`); while a message sent from that thread itself waits behind it there, they are
          // drawn in the thread too (`outgoingBubbles`), so its Retry is in reach from both. Retry sends into that
          // thread, never a second.
          if (makes && removeEmptyThread(id, { cmd: sent.id })) {
            lane.id = p.newId("thr_");
            lane.setMade(false);
          }
          return attachReason(s, { inProject: inProj, isAssistant, receiver: id });
        }
        lane.setLanded(true);
        if (carry)
          void import("../deliverables/carry")
            .then((m) => m.flushDeliverableCarry(carry, id))
            .then((r) => void (r.failed && toast(notesNotSent())))
            .catch((err) => (console.error("new thread: the notes that waited on the deliverable", err), toast(notesNotSent())));
        // Opened once, by the first message it took, and only while the member is still where it was sent from with
        // nothing typed since: never taken from under them elsewhere, nor from words they started.
        const now = place();
        if (opens && now.screen.kind === from.screen.kind && now.project === from.project && !draftOf(key).trim()) go({ project, screen: { kind: "thread", id } }, { replace: true });
        return null;
      };
    }
    const { value, handles, caret } = field.detachForSend();
    // A handoff picked before it, not answered yet: sent once the thread moved, never on what it ran before. Refused, it is
    // not sent: its bubble says why, with Retry and Edit. Until then its words are on the device, unless they look like a
    // secret asked for here.
    const words = thread ? waitingWords(thread) : null;
    const behind = words && {
      waitsFor: () => onceHandedOff(thread!),
      kept: {
        put: (text: string, dictated: boolean) =>
          looksSecret(withoutVaultChips(expandInlinePastes(text, pasted).text)) && untrack(m.asks).some((a) => str(a.thread) === thread && hasOpenSecret(a))
            ? words.drop()
            : words.put({ words: text, dictated, cites: citedNow, notes: x.notes, refs: x.refs, pastes: pasted }),
        drop: words.drop,
      },
    };
    // Told where the member may no longer be: a dictation that failed, or came back as spoken, after they went on.
    const here = () => draftShown(key);
    sendWhenUploaded({
      thread,
      key,
      placement,
      how,
      newThread: lead,
      value,
      handles,
      dictation: dictation ? { handle: dictation, caret } : null,
      tell: (words, failed) => {
        if (failed && here()) return;
        toast(failed ? { text: t("composer.box.notSentWhy", { why: words }), tone: "neutral" } : { text: words, tone: "neutral" });
      },
      cites: citedNow,
      notes: x.notes,
      refs: x.refs,
      tagPicks: picks,
      dictated: at.spoken,
      brief: b,
      carriesMore: citedNow.length + x.notes.length + x.refs.length > 0 || !!b,
      dispatch,
      ...behind,
    });
    if (placement === "bubble") props.onSent?.();
    if (b && brief() === b) setBrief(null);
    setWhySent("");
    setSetup(null);
    keepPasteCopies = true;
    clear();
    if (dictation) announce(t(handles.length ? "composer.upload.onceBoth" : "composer.upload.onceWritten"));
    else if (handles.length) announce(handles.length > 1 ? t("composer.upload.onceMany", { n: String(handles.length) }) : t("composer.upload.once"));
  };
  // Edit on a message waiting on its files: back in this composer, after what it holds, its uploads going on.
  createEffect(
    () => editBackFor(draftKey()),
    (g) => {
      if (!g || !field) return;
      takeEditBack(g.key);
      if (editing()) clear();
      const picks = browsing(hist) ? (hist.stash?.tagPicks ?? []) : tagPicks();
      // A past message shown (Up) is not the draft: the draft stashed under it comes back first, and the message after it.
      if (browsing(hist)) field.load(hist.stash?.text ?? "");
      setHist(IDLE);
      histGen++;
      field.restore(g.value, g.handles);
      const words = field.value;
      // Its pastes' chips come back with it: their words with them, from what this page holds, kept as the words are.
      keepTyped(words);
      setText(words);
      if (g.dictated) setDictated(true);
      setTagPicks([...picks, ...g.tagPicks.filter((k) => !picks.includes(k))]);
      if (g.notes.length || g.refs.length) restoreAttached(g.key, g.notes, g.refs);
      if (g.cites.length) restoreCites(g.key, g.cites);
      if (g.brief) setBrief(g.brief);
      field.focus();
    },
  );
  // "Send as words" pressed: the next send goes past the guard once.
  let pastGuard = false;
  /** What is missing outside a project, in words: the model its picker shows cannot run, or none is picked. */
  const unpickedWords = () => t(current().model ? "composer.model.gone" : "composer.model.none");
  /** Nothing to run on: what to do about it, in reach of the words, which stay. Nothing is sent. */
  const askForModel = (how: SendHow) => {
    setWhySent("");
    // Said over the composer already, with what to connect: said again for whoever cannot see it.
    if (!m.models().length && noModel()) return void announce(noModelWords(runsAs()));
    // No model to pick from yet: what to connect first.
    if (!m.models().length) return void setSetup({ reason: t("composer.box.connectWhy"), needs: hub.setup().needs });
    setUnpicked(how);
    // In a project the composer's own picker chooses where it runs alone: the model is picked in the row (`NoModel`).
    if (inProject()) return void announce(noModelWords(runsAs()));
    announce(unpickedWords());
    pickModel();
  };
  // When Send, Steer or Queue was last pressed: Stop takes Steer's seat once the words are gone, so a second tap of the
  // same press must never stop the turn it was just sent into. Told by when the tap was made, not by when it is heard: one
  // kept waiting while a slow phone draws what was sent is no later press. That is its `pointerdown`'s time: iOS stamps
  // the click itself when the page gets to it. A key's click, or a script's, has no press before it and is its own time.
  let pressedAt = -Infinity;
  let stopDownAt: number | null = null;
  /**
   * `take`: Send pressed on this composer's own recording (the bar's Send while it is written down, or the tick swiped
   * up while it records): the recording is taken from the mic (`detach`, `stopAndDetach`) only once nothing else holds
   * the send back, and the message waits on it as on a file (`sendLater`), the composer free at once.
   */
  const submit = (how: "send" | "queue", take?: () => DictationHandle | null): boolean | void => {
    histGen++;
    // The hub is swapping its binary: what was typed stays, and goes once it is back.
    if (hubUpdating()) return;
    // While this composer's mic records, Enter or Send belong to the bar (Done): nothing is sent from under it.
    if (voiceOn() && !take) return;
    // A queued message being edited goes back into the queue as typed: never with words still to come. A secret asked
    // for in this thread: the words land in the field first, so the secret guard reads them before anything goes.
    if (take && (editing() || openSecretAsk())) return false;
    clearSaid(mic);
    // A mic recording anywhere in this composer (a note's comment above the box included): nothing goes from under it.
    if (!take && dictatingIn(field?.element()?.closest(".cmp"))) return;
    // A paste open in its editor: Enter and Send are its own until it is saved or let go.
    if (pasteOpenNow) return;
    // A quote's or a note's comment still open: its words go with the message, never lost to it. Kept first, so the
    // field's words read below carry it (a quote's comment is kept in its chip, in the words).
    if (!editing() && !flushNoteEdits(draftKey())) return;
    const typed = (field?.value ?? text()).trim();
    // The field's own words (`typed`), each long paste's chip among them (`[[pill:paste:<id>]]`), and the words the
    // message goes with (`going`): each paste's in place of its chip (`expandInlinePastes`). A queued message's edit
    // carries its words alone. Each vault chip goes as a link (`vaultsAsLinks`); a token in a pasted text is that text's own.
    const expanded = editing() ? { text: typed, used: [] as SmartPaste[] } : expandInlinePastes(vaultsAsLinks(typed), pastesIn(draftKey(), typed));
    const pasted = expanded.used;
    const going = expanded.text;
    // As they are sent: each paste marked as one, so the message draws its chip again (`pastesToSend`); never what the
    // secret guard reads or moves. An edit's pastes too, but in a message that may draw no chip (`editPastes`).
    const marked = editing() && !editPastes ? typed : pastesToSend(editing() ? typed : vaultsAsLinks(typed), pastesIn(draftKey(), typed)).text;
    const sure = pastGuard;
    pastGuard = false;
    // Read before the guard empties the store: words given back and not drawn yet are held with the rest.
    if (!sure && !editing()) takeReturned();
    if (!sure && !editing() && guardSecretWords(props.thread, going, !!openSecretAsk())) {
      // Held: whatever was kept of it as a draft goes (from before the secret was asked for, say); its chips stay whole here.
      keepDraft(shownKey, "");
      clearPastes(shownKey);
      guarded = field?.value ?? null;
      noteStored();
      // A past message shown was never the draft: the draft stashed under it is kept as it was (`keepTyped` holds back
      // one that looks like a secret itself), so Escape or Down, a reload or a close, give it back.
      if (browsing(hist)) keepTyped(hist.stash?.text ?? "");
      else holdDraft(shownKey, withReturned(field?.value ?? text()), dictated() || returnedSpoken);
      return;
    }
    // What the words carry in place (entities, uploads, files on a node): sent beside them, each once.
    // Read from the field's own chips (a name or a path may hold `]`, which no reading of the words gets back exactly).
    const inline: InlineCarried = field ? field.serialized() : carriedBy(typed);
    const inPlace = (inline.refs?.length ?? 0) + (inline.attachments?.length ?? 0) + (inline.files?.length ?? 0);
    // Spoken words go signed (`dictation/signature.ts`): the signature at the end of the member's own words, before
    // anything sent after them (a brief, the comments and references the hub lists after them).
    // A past message shown from the history (Up) is not the draft: never signed for the draft's mark.
    const spoken = dictated() && !browsing(hist);
    // A queued message's edit read before its brief is signed again there, never after the brief (`resigned`).
    const signed = editing() && editBriefed ? resigned(marked, spoken) : signedIf(marked, spoken);
    // Citations go above the words; an edit of a queued message keeps its own.
    const said0 = editing() ? signed : withCitations(cites(), signed);
    const b = carried();
    const x = extras();
    const citedNow = editing() ? [] : cites();
    // A file still on its way, a message sent before this one still waiting on its own, or the thread's handoff to what
    // was just picked not answered yet (`handingOff.ts`): the composer empties at once and the message waits, drawn where
    // it will land, until every file it carries is kept and the thread has moved (`uploadSend.ts`).
    const uploading = !editing() && !!field?.serialized().pending;
    // A new discussion's send already on its way to the hub: one at a time, deferred or not.
    if (!props.thread && inFlight) return;
    // Nothing it could run on: never a thread or a message that can only fail. An edit of a queued message sends none.
    if (!editing() && (said0 || b || hasExtras() || uploading || take)) {
      if (!canRun(how)) {
        askForModel(how);
        return take ? false : undefined;
      }
      setUnpicked(null);
    }
    // Past every guard: a press that sent nothing never holds Stop back.
    if (take || text().trim() || hasExtras()) pressedAt = performance.now();
    const lane = props.thread ?? leadFor(draftKey())?.id ?? null;
    if (take) {
      if (!field) return;
      const dictation = take();
      if (!dictation) return false;
      sendLater(how, { spoken, citedNow, x, b, pasted, dictation });
      return true;
    }
    if (!editing() && field && (uploading || (lane !== null && (waitsBehind(lane) || handingOff(lane))))) {
      if (!said0 && !b && !hasExtras() && !uploading) return;
      return void sendLater(how, { spoken, citedNow, x, b, pasted });
    }
    // Sent now: a brief put back in this thread's draft (`keptThread`) goes with what of it is unseen, once
    // (`withKeptTail`); sent once its files are kept, `sendLater` adds it then.
    const words = editing() ? said0 : withKeptTail(props.thread, said0);
    if (!words && !b && !hasExtras()) return;
    // The draft these words were written in, for the hub to let go with the message (`draftSync.ts`): as it is at Send, so
    // one begun since stays however often it is sent again. A queued message's edit is none.
    const sentIn = editing() ? {} : sentDraft(draftKey());
    if (!props.thread) {
      if (inFlight) return;
      const p = the();
      const c = current();
      const model = createdOn(c, says(), inProject());
      rememberModel(model);
      // A Home thread that names nothing to run on is refused while nothing is set up. When the hub said it is set up
      // (the usual case) it opens at once, as any other; otherwise its word is waited for, so a refused one leaves
      // the draft where it is and no dead thread behind.
      // A model nobody picked (the one last used, shown and sent) is no such word: it may be set up no more.
      const named = Object.keys(createdOn(choice(), picked(), inProject())).length > 0;
      const atOnce = !!(props.project || named || hub.setup().ready === true);
      if (!atOnce && status()?.line !== "open") return void refuseAgain(UNREACHED);
      const id = p.newId("thr_");
      const key = draftKey();
      const from = place();
      // The project it was written in, as at Send: `props.project` follows the screen, which may be another's by the
      // time the hub answers.
      const project = props.project ?? null;
      const body = b ? withBrief(words, b) : words;
      const createArgs = {
        id,
        project,
        title: b ? b.title : "",
        ...model,
        // Not picked: the hub starts it where the project's discussions run, if that can take it.
        // Picked "Default" in a project whose discussions run elsewhere: where its tasks run instead.
        ...(c.place ? { place: c.place } : {}),
        ...(c.target ? { target: c.target } : picked() && !c.place && discussionTarget() ? { anywhere: true } : {}),
      };
      // Started here: its pane draws with the row it was sent as until its own comes (where it was sent to run, the
      // discussion target included, is on that row and on the device's drawn one: predict.ts).
      notePendingCreate(id, { project, row: rowSent(createArgs, c, { text: body, refs: x.refs, notes: x.notes.length }) });
      const created = p.send("thread.create", createArgs);
      // Refused, the thread is never made: nothing waits on its row.
      void created.answer.then((a) => void (!a.ok && forgetPendingCreate(id)), () => {});
      // The tags as they are now, at Send: a late answer sends these, whatever the field holds by then.
      const tagged = mentions();
      const picks = tagPicks();
      // Carries references, comments or files: opened at once where words alone are (`atOnce`), drawn with what it
      // carries; otherwise only once the hub took the message whole.
      const withAttached = x.notes.length + x.refs.length + inPlace > 0;
      const notSetUp = (a: unknown) => {
        const r = (a as { rejected?: { why?: unknown; needs?: unknown; reason?: unknown } }).rejected;
        return str(r?.why) === "not_set_up" ? { reason: str(r?.reason) || t("composer.box.connectWhy"), needs: ((r?.needs as string[] | undefined) ?? []).map(str) } : null;
      };
      // Said by the composer of the draft, wherever it is now: here at once, or once the draft shows again.
      const say = (why: string) => {
        if (mounted && draftKey() === key) setWhySent(why);
        else noteSendError(key, why);
      };
      // What a brief about a deliverable carries (its draft notes, the replies that wait) goes to the new thread only
      // once the hub made it and took its first message: never before Start, never on a refusal, and at most once.
      const carry = b?.deliverableCarry ?? null;
      let carriedOver = false;
      const flushCarry = () => {
        if (!carry || carriedOver) return;
        carriedOver = true;
        void import("../deliverables/carry")
          .then((m) => m.flushDeliverableCarry(carry, id))
          .then((r) => void (r.failed && toast(notesNotSent())))
          .catch((err) => (console.error("new thread: the notes that waited on the deliverable", err), toast(notesNotSent())));
      };
      // The hub refused the new thread's first message: it goes while it holds nothing else (`removeEmptyThread`).
      const removeEmpty = (refused: { pending?: string; cmd?: string } = {}) => void removeEmptyThread(id, refused);
      /**
       * The first message of a thread opened at once was refused: the bubble goes, the words, citations and tags come
       * back to the draft they were written in (unless something was written there since), with the comments and
       * references listed under them (ahead of any added since; parts placed among the words come back in them), the
       * screen goes back there from the empty thread, that thread goes, and why is said there. Once, whichever answer
       * says it first.
       *
       * Whether the thread goes is settled first (`removeEmptyThread`): one kept, written in meanwhile (here or
       * elsewhere), is where the member stays (`keptThread`), never taken back to the new discussion with the
       * brief open again there to make a second thread.
       */
      let rolledBack = false;
      const rollBack = (why: string, made: boolean, refused: { pending?: string; cmd?: string } = {}) => {
        if (rolledBack) return;
        rolledBack = true;
        forgetPendingCreate(id);
        if (made && !removeEmptyThread(id, refused)) return keptThread(why);
        // The pastes first: the words' chips are drawn from them, here and in another tab reading the draft.
        restorePastes(key, pasted);
        // The composer they were written in may still be drawn (the screen waits a moment for the new thread's rows,
        // `useShown`): its emptied field takes them back too, unless something was typed in it since.
        const here = mounted && shownKey === key;
        const empty = !draftOf(key).trim() && (!here || (!editing() && !(field?.value ?? "").trim()));
        if (empty) {
          keepDraft(key, typed);
          if (spoken) keepDictated(key, true);
          if (shownKey === key) lastKept = lastStored = typed;
          if (here) {
            setText(typed);
            if (spoken) setDictatedSig(true);
            setTagPicks(picks);
            putBack(typed);
          }
        }
        // After the words: a citation goes into the field as it is given back, and loading them would drop it.
        if (citedNow.length) restoreCites(key, citedNow);
        if (x.notes.length || x.refs.length) restoreAttached(key, x.notes, x.refs);
        const at = place().screen;
        const back = at.kind === "thread" && at.id === id;
        if (back) go(from, { replace: true });
        // The brief it carried comes back with it (Send let it go), once on the new discussion it was written in, and
        // only while no other brief was opened there since. Set after `go()`: under Solid 2.0 a set is read back only
        // once it settles, so `go()` would clear one set before it.
        const now = back ? from : place();
        if (now.screen.kind === "new" && (now.project ?? null) === project && b && !brief()) setBrief(b);
        say(why);
      };
      /**
       * The refused first message's thread was kept (`rollBack`): the screen stays where it is, and the message comes
       * back to that thread's own draft, only while it holds none (never over what the member is typing there): the
       * words, with the brief written after them as drawn, and the citations, comments, references and tags sent with
       * them; what goes unseen (a brief's rest) is kept apart (`keepBriefTail`) to go with the next words sent from
       * there; why is said there. A draft not empty takes the comments, references and citations alone, and why says
       * the brief did not come back.
       */
      const keptThread = (why: string) => {
        const here = mounted && shownKey === id;
        const empty = here ? !editing() && !(field?.value ?? "").trim() : !draftOf(id).trim();
        const { shown: back, tail } = stripBriefContext(b ? withBrief(typed, b) : typed);
        // The pastes first: the words' chips are drawn from them as the field loads (a sent clear let them go). Held by this
        // page: `keepTyped` keeps them with the words, unless those look like a secret asked for.
        if (empty) takePastes(pasted);
        if (here && empty) {
          keepTyped(back);
          setText(back);
          if (spoken) setDictated(true);
          setTagPicks(picks);
          putBack(back);
        }
        // Shown by the thread's own composer (or once it is): handed to it, as words taken back from its queue are.
        if (!here && empty) giveBack({ thread: id, words: back, picks, notes: x.notes, refs: x.refs, ...(spoken ? { dictated: true } : {}) });
        else if (x.notes.length || x.refs.length) restoreAttached(id, x.notes, x.refs);
        if (citedNow.length) restoreCites(id, citedNow);
        // Kept once the draft holds the words, so its own loading never lets them go (`dropKeptTail`).
        if (empty && b) keepBriefTail(id, briefHead(b), tail);
        const told = empty || !b ? why : why ? t("composer.box.briefLostWhy", { why }) : t("composer.box.briefLost");
        if (mounted && draftKey() === id) setWhySent(told);
        else noteSendError(id, told);
      };
      const deliver = () => {
        if (!withAttached) {
          // Drawn as sent at once, not as queued while the hub hands it to the new thread's first turn. Queued in the
          // device's copy under this command's id until the hub's row holds it under its own (pending.ts).
          const shown = sentFirst(id, body, tagged as unknown as Row[]);
          const sent = p.send("thread.send", { ...(tagged.length ? { thread: id, text: body, mentions: tagged as unknown as Json } : { thread: id, text: body }), ...sentIn });
          predictedHere(sent.id);
          const refused = (why: string) => {
            droppedHere(sent.id);
            unsent(shown);
            // Made, and only its message refused: back to the draft. Not made, the hub's no to the thread says why.
            void created.answer.then(
              (c) => c.ok && rollBack(why, true, { pending: shown, cmd: sent.id }),
              () => rollBack(why, true, { pending: shown, cmd: sent.id }),
            );
          };
          // Only the hub's own no takes the thread back: a send's answer never fails on a dropped line (the outbox sends
          // it again), so anything thrown here is the page's, and the hub may well have the message.
          sent.answer
            .then((a) => (a.ok ? void created.answer.then((c) => void (c.ok && flushCarry()), () => {}) : refused(plainReason((a as { reason?: unknown }).reason, t("composer.box.notSent")))))
            .catch((err) => console.error("new thread: its first message", err));
        }
        // Only the brief it carried: one opened since for another discussion stays.
        if (b && brief() === b) setBrief(null);
      };
      const go_ = () => {
        // Where this composer stands, for the thread's own to start from (`composerTravel.ts`).
        if (!phone()) composerLeft(box?.closest(".cmp"), id);
        deliver();
        clear();
        setSetup(null);
        setWhySent("");
        // The new discussion becomes its thread: the same entry in the history, so Back never lands on an empty composer.
        go({ project, screen: { kind: "thread", id } }, { replace: true });
      };
      /**
       * The hub's late yes to a Home send: the thread is made, so the words still go to it. It opens only if the
       * member is still here with the same words in the field; edited since, or gone elsewhere, nothing they have
       * now is cleared or taken from under them (a draft left exactly as sent is cleared, and what was sent with the
       * words comes off the draft either way, so nothing is sent twice).
       */
      const landed = () => {
        const here = mounted && place().screen.kind === from.screen.kind && place().project === from.project && draftKey() === key;
        const same = (here ? (field?.value ?? text()) : draftOf(key)).trim() === typed;
        if (here && same) return go_();
        deliver();
        // What went with the words is not left on the draft to go again: the comments, references and citations
        // sent come off it, and whatever was added since stays.
        dropSent(key, x.notes, x.refs);
        for (const c of citedNow) dropCite(key, c.id);
        if (same) keepDraft(key, "");
        // The pastes sent go with the words they were in; those a chip still names (written since) stay.
        pruneOrphanPastes(key, same ? "" : draftOf(key), { forget: true });
      };
      if (withAttached && atOnce) {
        // Opened at once, as words alone are: drawn as sent, with what it carries over its words (`sentCarrying`), while
        // the hub makes the thread and takes the message, sent right behind `thread.create` (in order, as `thread.send`
        // is). Refused (the thread, or the message: a reference this thread may not read, a comment too long, nothing
        // set up), the bubble goes and the draft comes back whole where it was written, chips and all, with why
        // (`rollBack`), and a thread made for it goes.
        // Sent first, so its bubble knows its queued row by the command's id (the hub names it, `sent_with`): drawn in
        // the same beat, before anything the hub answers can be read.
        const sent = p.send("thread.send_attached", { ...sendArgs(id, body, x.notes, x.refs, false, tagged as unknown as Json[], inline), ...sentIn });
        const shown = sentCarrying(id, body, previewAttached(body, x.notes, x.refs, !!project), tagged as unknown as Row[], sent.id);
        // Only the hub's own no takes the thread back: anything thrown here is the page's, and the hub may well have it.
        sent.answer
          .then((s) => {
            if (s.ok) return void created.answer.then((c) => void (c.ok && flushCarry()), () => {});
            // Its copy in the queue goes with it: never drawn as handed to a turn once the rows let go of it.
            droppedHere(sent.id);
            unsent(shown);
            // (`not_set_up` is the hub's answer to a Home `thread.create` only: said there, below.)
            const why = attachReason(s, { inProject: !!project, isAssistant, receiver: id });
            // Made, and only its message refused: back to the draft. Not made, the hub's no to the thread says why.
            void created.answer.then(
              (c) => void (c.ok && rollBack(why, true, { pending: shown, cmd: sent.id })),
              () => rollBack(why, true, { pending: shown, cmd: sent.id }),
            );
          })
          .catch((err) => console.error("new thread: its first message", err));
        go_();
        // Refused, the thread is never made: as for words alone, the draft comes back, and set up no more, the hub is
        // asked again.
        void created.answer.then((a) => {
          if (a.ok) return;
          droppedHere(sent.id);
          unsent(shown);
          if (notSetUp(a)) {
            hub.refresh();
            return rollBack("", false);
          }
          rollBack(plainReason((a as { reason?: unknown }).reason, t("composer.box.notSent")), false);
        }, () => {});
        return;
      }
      if (withAttached) {
        // Not known to be set up (a Home thread naming nothing to run on): nothing is cleared and nothing opens until
        // the hub took the message: refused (a reference this thread may not
        // read, a comment too long), the draft stays whole where it was written, chips and all, with why, and the
        // thread made for it goes.
        inFlight = true;
        setSending(true);
        setWhySent("");
        setSetup(null);
        const slow = watchSend();
        let made = false;
        created.answer
          .then((a) => {
            // Its message still goes over (`thread.send_attached`): the watch runs on until that answers too.
            if (!a.ok) {
              slow.done();
              const needs = notSetUp(a);
              if (needs) {
                hub.refresh();
                setWhySent("");
                return void setSetup(needs);
              }
              return say(plainReason((a as { reason?: unknown }).reason, t("composer.box.notSent")));
            }
            made = true;
            const sent = p.send("thread.send_attached", { ...sendArgs(id, body, x.notes, x.refs, false, tagged as unknown as Json[], inline), ...sentIn });
            return sent.answer.then((s) => {
              slow.done();
              if (s.ok) {
                setWhySent("");
                flushCarry();
                return landed();
              }
              droppedHere(sent.id);
              removeEmpty({ cmd: sent.id });
              say(attachReason(s, { inProject: !!project, isAssistant, receiver: id }));
            });
          })
          .catch((err) => {
            slow.done();
            // Thrown by the page, not refused by the hub (an answer never fails on a dropped line): the thread may hold
            // the message, so it is never removed here. Said only while nothing was made.
            console.error("new thread: its first message", err);
            if (!made) say(t("composer.box.notSent"));
          })
          .finally(() => (slow.done(), slowSend === slow && (slowSend = null), (inFlight = false), setSending(false)));
        return;
      }
      if (atOnce) {
        go_();
        // Set up no more since the hub last said so (an account removed elsewhere): the words come back to where
        // they were written, and the hub is asked again. Refused for any other reason, the same, with why.
        void created.answer.then((a) => {
          if (a.ok) return;
          if (notSetUp(a)) {
            hub.refresh();
            return rollBack("", false);
          }
          rollBack(plainReason((a as { reason?: unknown }).reason, t("composer.box.notSent")), false);
        }, () => {});
        return;
      }
      inFlight = true;
      setSending(true);
      setWhySent("");
      setSetup(null);
      // No word for a while: still sending while the line is open, else (or after a long while) out of reach; the
      // draft stays either way. The send is not made again; its answer still opens the thread or says what is missing.
      const slow = watchSend();
      created.answer
        .then((a) => {
          slow.done();
          if (a.ok) return landed();
          const needs = notSetUp(a);
          if (needs) {
            hub.refresh();
            setWhySent("");
            return void setSetup(needs);
          }
          setWhySent(plainReason((a as { reason?: unknown }).reason, t("composer.box.notSent")));
        })
        .catch(() => (slow.done(), setWhySent(UNREACHED)))
        .finally(() => (slow.done(), slowSend === slow && (slowSend = null), (inFlight = false), setSending(false)));
      return;
    }
    const was = editing();
    // Whether a message to the thread goes to a turn at once (drawn as sent from Send), or waits in its queue.
    const takesHere = (thread: string) =>
      takesNow(
        str(props.row?.state),
        thread,
        // A settled thread's open asks are kept apart from the rest (`asksAway`): one of them that blocks still
        // holds the message it comes back with.
        [...m.asks(), ...m.asksAway().settled],
        awayOf(props.row, props.row?.place ? the().row("place", str(props.row.place)) : null, health()),
        projectArchivedOf(props.row, m.projects()),
        ((props.row?.queued as Row[] | undefined) ?? []).length,
      );
    // Until the roles or models are read, no tag can be read from the words: the message keeps the ones it has. The
    // projects alone stand for them only once the copy is caught up (so a role tag is never read away).
    const readable = firstCandidates().length > 0 || (projectTags().length > 0 && status()?.caughtUp === true);
    if (was) {
      // What went unseen with a brief (`stripBriefContext`) was never in the field: it goes on as it was queued, after the words.
      // One that may carry no brief (`mayCarryBrief`) was edited whole: nothing went unseen.
      const q = ((props.row?.queued as Row[] | undefined) ?? []).find((q) => str(q.id) === was);
      const tail = q && mayCarryBrief(q) ? stripBriefContext(str(q.text)).tail : "";
      sendSaid("thread.queued_edit", { thread: props.thread, message: was, text: plainViewChips(plainNoticeChips(`${words}${tail}`)), ...(readable ? { mentions: mentions() as unknown as Json } : {}) }, t("composer.box.editLost"));
    }
    else if (x.notes.length + x.refs.length + inPlace) {
      const key = draftKey();
      const picks = tagPicks();
      setWhySent("");
      const fallback = t("composer.box.notSent");
      const back = (why: string) => {
        // Refused: the words, the tags and what they carried come back, with why.
        restoreAttached(key, x.notes, x.refs);
        if (shownKey === key && !editing() && !(field?.value ?? "").trim()) {
          // Held by this page first: `keepTyped` keeps them with the words, unless those look like a secret asked for.
          takePastes(pasted);
          keepTyped(typed);
          setText(typed);
          if (spoken) setDictated(true);
          setTagPicks(picks);
          putBack(typed);
        }
        setWhySent(why);
      };
      const thread = props.thread;
      const tagged = mentions() as unknown as Json[];
      // The member's reply in an agent's or the hub's discussion moves it into their Discussions, once it was taken.
      const pinOnOk = pinOnReply(thread, props.row);
      // Queued for a staged target: stamped with it, and never steered into a turn running elsewhere.
      const target = stamp();
      const steerNow = steers() && how === "send" && !queuesInstead();
      const attached = (steer: boolean) => {
        const args = { ...sendArgs(thread, words, x.notes, x.refs, steer, tagged, inline), ...sentIn };
        sentHere(thread);
        return send("thread.send_attached", !steer && target ? { ...args, execution_target: target as unknown as Json } : args);
      };
      // A reference refused as nothing is said as what could not be reached, never by its id.
      const reason = (a: unknown) => attachReason(a, { inProject: inProject(), isAssistant, receiver: thread });
      // As a message: it waits for the thread's turn, or starts one. Drawn as sent at Send when a turn takes it now, in
      // the composer's words, chips and all, and known in the hub's once queued (`carriedKey`): never a cleared
      // composer with nothing in the thread while the hub's answer is on its way (#24966). Waiting, the queue lists it
      // from Send (the device's own copy, `predict.ts`). Refused, the bubble goes and the words come back.
      // `steered`: the bubble a refused steer already drew, which stands for the message now (or goes, if it waits).
      const message = (steered?: string | null): Promise<SteerAnswer> => {
        // Behind another message still waiting, it is the queue's from the start: that one's turn comes first.
        const waiting = (props.row?.queued as Row[] | undefined) ?? [];
        const now = takesHere(thread) && !behindQueued(waiting, props.ahead?.(waiting) ?? null);
        let shown: string | null = null;
        if (steered) (steerResent(steered, now), (shown = now ? steered : null));
        // Its comments and references listed under the words from the start, as its copy will list them.
        else if (now && words.trim()) shown = sentNow(thread, words, tagged as unknown as Row[], true, x.notes.length + x.refs.length ? previewAttached(words, x.notes, x.refs, inProject()) : undefined);
        // Its bubble tells the thread its reader sent it. With none (no words, or one the queue holds), it is told here
        // and goes to its end, as for a plain Send below; a steer resent is told it waits for a turn of its own.
        if (steered !== undefined) props.onSent?.(true);
        else if (!shown && how === "send" && !queuesInstead()) props.onSent?.();
        // Queued in the device's copy under this command's id until the hub's row holds it; refused, it was never on its
        // way to a turn.
        const sent = attached(false);
        predictedHere(sent.id);
        const drop = () => (droppedHere(sent.id), shown && unsent(shown));
        return (sent.answer as unknown as Promise<SteerAnswer>).then(
          (a) => {
            if (!pinOnOk(a).ok) drop();
            return a;
          },
          (err) => {
            drop();
            throw err;
          },
        );
      };
      if (steerNow) {
        // Given to the running turn, drawn as sent at once, as a plain steer is, chips placed among the words too: its
        // copy is known by what it names, wherever the hub writes them in (`carriedKey`).
        // Refused as a conflict (the turn ended or went back to wait while the page showed it running), it is sent as a
        // message instead, the same bubble standing for it while a turn takes it at once.
        const shown = words.trim() ? steeredNow(thread, words, tagged as unknown as Row[], true) : null;
        // One of no words is drawn by no bubble: the thread is told here, and goes to its end.
        if (!shown) props.onSent?.();
        void steerAttached(
          (steer) => (attached(steer).answer as unknown as Promise<SteerAnswer>).then(pinOnOk),
          shown,
          (a) => back(a ? reason(a) : fallback),
          (steered) => message(steered),
        );
      } else
        message()
          .then((a) => (a.ok ? undefined : back(reason(a))))
          .catch(() => back(fallback));
    }
    else {
      const thread = props.thread;
      const args: Record<string, Json> = { ...said(thread, words), ...sentIn };
      // Queued for a staged target: stamped with it, and never steered into a turn running elsewhere.
      const target = stamp();
      const queuedArgs: Record<string, Json> = target ? { ...args, execution_target: target as unknown as Json } : args;
      const key = draftKey();
      const picks = tagPicks();
      const cited = citedNow;
      setWhySent("");
      // Refused: the words and their tags come back to the composer, unless something was typed there since, with why.
      const back = (why: string) => {
        if (shownKey === key && !editing() && !(field?.value ?? "").trim()) {
          // Held by this page first: `keepTyped` keeps them with the words, unless those look like a secret asked for.
          takePastes(pasted);
          if (cited.length) restoreCites(key, cited);
          keepTyped(typed);
          setText(typed);
          if (spoken) setDictated(true);
          setTagPicks(picks);
          putBack(typed);
        }
        setWhySent(why);
      };
      const reason = (a: unknown, fallback: string) => plainReason((a as { reason?: unknown } | null)?.reason, fallback);
      const tagged = (args.mentions as unknown as Row[] | undefined) ?? [];
      // The member's reply in an agent's or the hub's discussion moves it into their Discussions, once it was taken.
      const pinOnOk = pinOnReply(thread, props.row);
      const takes = () => takesHere(thread);
      // As a message: it waits for the thread's turn, or starts one (drawn as sent at once when it takes it now).
      // `steered`: the bubble a refused steer already drew, which stands for the message now (or goes, if it waits).
      const message = (steered?: string) => {
        // Behind another message still waiting, it is the queue's from the start: that one's turn comes first.
        const waiting = (props.row?.queued as Row[] | undefined) ?? [];
        const now = takes() && !behindQueued(waiting, props.ahead?.(waiting) ?? null);
        let shown: string | null;
        if (steered) (steerResent(steered, now), (shown = now ? steered : null));
        else shown = now ? sentNow(thread, words, tagged) : null;
        // Sent, but the thread takes no message now (pending.ts `takesNow`: waiting for a slot, parked, its machine away,
        // a blocking ask, settled with a queue; a running turn is steered instead): no `pnd` bubble tells the thread its
        // reader sent it, so it is told here and goes to its end, as for any Send of theirs (`thread.send_attached`
        // above). Queue, or a pick staged elsewhere, is no Send: it stays where the reader is.
        // A steer resent had one: the thread is told it waits for a turn of its own now.
        if (steered) props.onSent?.(true);
        else if (!shown && how === "send" && !queuesInstead()) props.onSent?.();
        // Queued in the device's copy under this command's id until the hub's row holds it; refused, it was never on its
        // way to a turn.
        sentHere(thread);
        const sent = send("thread.send", queuedArgs);
        predictedHere(sent.id);
        const refused = (why: string) => (droppedHere(sent.id), shown && unsent(shown), back(why));
        sent.answer.then((a) => (pinOnOk(a).ok ? undefined : refused(reason(a, t("composer.box.notSent"))))).catch(() => refused(UNREACHED));
      };
      // Send while a turn runs gives the words to it, drawn as sent at once; Queue holds them for the next turn. A pick
      // staged for another target queues them for it instead.
      if (steers() && how === "send" && !queuesInstead()) {
        const shown = steeredNow(thread, words, tagged);
        sentHere(thread);
        send("thread.steer", args)
          .answer.then((a) => {
            if (pinOnOk(a).ok) return;
            // The turn ended or went back to wait while the page showed it running: sent as a message instead.
            if (steerFallsBack(a as { ok: boolean; rejected?: { why?: string } })) return message(shown);
            unsent(shown);
            back(reason(a, t("composer.box.notSent")));
          })
          .catch(() => (unsent(shown), back(UNREACHED)));
      } else message();
    }
    clear();
  };
  // Why where it runs did not change, until the next change. The picker shows the thread's row again on its own.
  const [whyTarget, setWhyTarget] = createSignal("");
  // Why its model, harness or effort did not change (a thread that has run keeps its harness), until the next change.
  // Only the latest handoff's answer is said.
  const [whyHandoff, setWhyHandoff] = createSignal("", { ownedWrite: true });
  let handoffs = 0;
  // Counts the handoffs refused: an open picker goes back to what the thread runs on.
  const [handoffsRefused, setHandoffsRefused] = createSignal(0);
  // Another thread shown: what was said of the last one's goes with it, and no answer still to come is said here.
  createEffect(
    () => props.thread,
    () => (handoffs++, void setWhyHandoff("")),
  );
  /** Says why the handoff `sent` of `thread` did not happen, while that thread shows and no later one was picked. */
  const sayHandoff = (thread: string, sent: number, why: string): boolean => {
    if (!mounted || props.thread !== thread || sent !== handoffs) return false;
    setWhyHandoff(why);
    return true;
  };
  /** Where a pick takes the thread. */
  const targetPicked = (c: Choice): Target => ({ harness: c.harness ?? null, model: c.model ?? null, effort: c.effort ?? null, speed: c.speed ?? null, ...(c.source ? { source: c.source } : {}) });
  /**
   * The handoff `c` asks of a thread that runs at `from`. With one on its way (`headedTo`), it is a change of where that
   * takes the thread: picked back to where it runs, it is sent back. Whether that one is taken is not known yet, so what
   * differs from either is said.
   */
  const handoffNow = (thread: string, c: Choice, from: Choice): ReturnType<typeof handoffOf> => {
    const kept = handoffOf(thread, c, from, inProject());
    const going = inProject() ? null : headedTo(thread);
    if (!going) return kept;
    const moved = handoffOf(thread, c, { ...from, ...going, source: going.source ?? null }, false);
    if (!moved) return null;
    // None picked where that one names an effort: said, or the hub would carry it over to the model picked.
    return { ...kept, ...moved, ...(!c.effort && going.effort ? { effort: "" } : {}) };
  };
  const change = (c: Choice) => {
    if (!props.thread) {
      // The default's speed shown until a model is picked is never carried onto the new thread unasked: a pick that
      // only carries it (as far as the picked model and harness offer it) starts at Standard. Only a speed the member
      // picks is sent (`createdOn`).
      const shown = (picked() || inProject() ? {} : defaultChoice()) as { model?: string | null; harness?: string | null; speed?: string | null };
      // A default saved with no harness runs as the row it is shown on.
      const from = shown.speed ? shownHarness(pickerData.index(), { model: shown.model ?? null, harness: shown.harness ?? null, effort: null }) : null;
      setPicked(true);
      const offered = speedsOf(m.models().find((x) => x.name === c.model));
      return setChoice({ ...c, speed: unaskedSpeed(c.speed, shown.speed, offered, c.harness, from) });
    }
    const was = current();
    // While a turn runs (`runsNow`; a thread waiting for a slot is handed off as one at rest is, its refusal said) a
    // new model, harness or effort is staged for what is sent next, never handed off under the turn: picked back to
    // where the thread and its queue run, nothing is staged.
    if (props.running && !inProject()) {
      const pick = targetPicked(c);
      if (!sameTarget(pick, { harness: was.harness, model: was.model, effort: was.effort, speed: was.speed ?? null, source: was.source ?? null })) {
        // A queued message names no source (`ExecutionTarget`): the pick's takes hold after them, and is said to.
        setWhyHandoff(sourceWaits(pick, threadTarget()) ? t("composer.model.sourceLater") : "");
        setStaged(sameTarget(pick, threadTarget()) && sameTarget(pick, queueTail()) ? null : pick);
      }
      // Its place and where it runs still go as they always do.
      return movePlace(c, was);
    }
    // Measured from where the thread runs, never from a pick still staged from a turn that has ended.
    const own = threadTarget();
    const from: Choice = { ...was, model: own.model, harness: own.harness, effort: own.effort, speed: own.speed ?? null, source: own.source ?? null };
    setStaged(null);
    // An effort alone is a handoff too; none goes back to the model's own default.
    const handoff = handoffNow(props.thread, c, from);
    if (handoff) {
      const remembers = !inProject();
      const thread = props.thread;
      const sent = ++handoffs;
      setWhyHandoff("");
      const fallback = t("composer.model.unchanged");
      const answer = send("thread.handoff", handoff).answer.then(
        (a) => {
          if (!a.ok) return cap(str((a as { reason?: unknown }).reason)) || fallback;
          // What new work starts on (`startModel.ts`): only a model the hub took.
          if (remembers) rememberModel(c);
          return null;
        },
        () => fallback,
      );
      const same = (a: Target, b: Target) => handoff.place === undefined && sameTarget(a, b);
      void handOff(thread, answer, remembers ? { from: own, to: targetPicked(c), same } : null).then((why) => {
        if (why !== null && sayHandoff(thread, sent, why)) setHandoffsRefused((n) => n + 1);
      });
    }
    setTarget(c, was);
  };
  /** Only the place of a pick made while a turn runs: its model, harness and effort are staged. */
  const movePlace = (c: Choice, was: Choice) => {
    if (!props.thread) return;
    const moved = (c.place ?? null) !== (was.place ?? null) ? handoffOf(props.thread, { ...was, place: c.place }, was, inProject()) : null;
    if (moved) {
      const thread = props.thread;
      const sent = ++handoffs;
      setWhyHandoff("");
      const fallback = t("composer.model.placeSame");
      send("thread.handoff", moved)
        .answer.then((a) => {
          if (!a.ok) sayHandoff(thread, sent, cap(str((a as { reason?: unknown }).reason)) || fallback);
        })
        .catch(() => void sayHandoff(thread, sent, fallback));
    }
    setTarget(c, was);
  };
  /** Where it runs (`thread.set_target`), when the pick changed it. */
  const setTarget = (c: Choice, was: Choice) => {
    if (!props.thread) return;
    if ((c.target ?? null) !== (was.target ?? null)) {
      setWhyTarget("");
      const fallback = t("composer.model.whereSame");
      send("thread.set_target", { thread: props.thread, target: c.target ?? null })
        .answer.then((a) => {
          if (!a.ok) setWhyTarget(cap(str((a as { reason?: unknown }).reason)) || fallback);
        })
        .catch(() => setWhyTarget(fallback));
    }
  };
  // A staged pick, once the thread runs there and nothing queued leads elsewhere, is the thread's own: nothing is staged.
  // The turn ended with the pick still staged and nothing queued to carry it: the thread is handed off to it, as a pick
  // on a thread at rest is.
  createEffect(
    () => {
      const s = staged();
      return { s, running: !!props.running, here: !!s && sameTarget(s, threadTarget()) && sameTarget(s, queueTail()), queued: allQueued().length };
    },
    (now, was) => {
      if (!now.s) return;
      if (now.here) return void setStaged(null);
      if (!now.running && was?.running && !now.queued) {
        const pick = now.s;
        change({ ...current(), model: pick.model, harness: pick.harness, effort: pick.effort, speed: pick.speed ?? null, ...(sourcesOn() ? { source: pick.source ?? null } : {}) });
      }
    },
  );
  // A reference dragged onto the box (a thread, a project, an outcome, a task, a View): a chip in the words. Never this thread
  // itself, and never while a queued message is edited (its edit carries words only).
  const takesRef = (r: PendingRef) => r.id !== props.thread && !editing();
  const takeRef = (r: PendingRef) => {
    if (takesRef(r)) field?.insertChip(refChip(r.kind, r.id, r.title));
  };
  const dragOver = (e: DragEvent) => {
    // Files from the desktop, anywhere on the box: taken, as on the words themselves.
    if (!editing() && e.dataTransfer && Array.from(e.dataTransfer.types).includes("Files")) {
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy";
      setOver(true);
      return;
    }
    // One of ours that is no reference (or one the box turns away) is still caught: its words never drop in as text.
    if (!carriesOurs(e)) return;
    e.preventDefault();
    const r = readRef(e);
    const ok = carriesRef(e) && !editing() && (!r || takesRef(r));
    if (e.dataTransfer) e.dataTransfer.dropEffect = ok ? "copy" : "none";
    setOver(ok);
  };
  // The composer's notes (`.cmpw`) are said by the app's announcer as each appears, a refused send at once: the notes
  // hold no live region, so the composer goes inert whole behind a modal, with whatever is drawn into it meanwhile (the
  // setup banner of a send refused then). Each is said once per appearance: a refusal cleared before its next try is said
  // again when refused again, and one that is not (the hub out of reach, `UNREACHED`) by `refuseAgain`.
  const sayNote = (words: () => string, urgent: (w: string) => boolean = () => false) =>
    // Never for a thread kept out of sight: said as it comes back, with the note it is.
    createEffect(
      () => (parked() ? "" : words()),
      (w, was) => {
        if (w && w !== was) announce(sentSaid(w), urgent(w) ? { urgent: true } : undefined);
      },
    );
  sayNote(whyHandoff);
  sayNote(whyTarget);
  sayNote(whySent, (w) => w !== STILL_SENDING);
  sayNote(() => (!voiceOn() && dictationSaid()?.owner === mic ? dictationSaid()!.why : ""));
  /** A strip or a brief stands over the box (the queued messages, a brief, the chips): the pane's styles make room for it (app.css). */
  const more = createMemo(() => (!!props.thread && queued().length > 0) || !!carried() || carriesChips(draftKey()));
  return (
    <div class={["cmp cmp-one", editing() ? "cmp-editing" : "", expanded() ? "cmp-tall" : ""].filter(Boolean).join(" ")} data-more={more() ? "" : undefined}>
      <Show when={props.thread && queued().length > 0}>
        <Queued
          thread={props.thread!}
          items={queued()}
          all={(props.row?.queued as Row[] | undefined) ?? []}
          editing={editing()}
          running={steers()}
          runningTarget={threadTarget()}
          rev={Number(props.row?.rev) || 0}
          plan={plan()}
          pick={staged() ?? threadTarget()}
          iconOf={pickerData.iconOf}
          onSent={props.onSent}
          onEdit={(m) => {
            // The draft is kept as it stands, and its tags held, until the edit is done.
            if (!editing()) (flush(), (draftTags = browsing(hist) ? [...(hist.stash?.tagPicks ?? [])] : tagPicks()));
            setHist(IDLE);
            histGen++;
            setEditing(str(m.id));
            // Its words without the signature (read before its brief, if it has one, as a sent message's edit reads
            // them): edited as written, and signed again where they were if they were spoken. Never what goes unseen
            // with a brief: kept back, and sent on after the edited words.
            // One that may carry no brief (`mayCarryBrief`: a channel's, another sender's) is edited whole; one that may
            // carry no signature (`mayCarryDictated`) keeps it as its words, never dictated.
            const shownText = mayCarryBrief(m) ? stripBriefContext(str(m.text)).shown : str(m.text);
            const read = mayCarryDictated(m) ? queuedParts(shownText) : { words: shownText, dictated: false, tail: "" };
            // Its long pastes as their chips again, where it may draw them (`mayCarryInline`): else its words as they are.
            editPastes = mayCarryInline(m);
            const chips = editPastes ? sentPastesAsTokens(`${read.words}${read.tail}`) : { text: `${read.words}${read.tail}`, pastes: [] };
            const words = holdSentPastes(chips.text, chips.pastes, true);
            editBriefed = !!read.tail;
            setText(words);
            setDictatedSig(read.dictated);
            setTagPicks(((m.mentions as Row[] | undefined) ?? []).map(pickOf));
            if (field) {
              field.load(words);
              field.focus();
            }
          }}
        />
      </Show>
      <Show when={!noModel() && setup()}>
        {(n) => (
          <div class="sub-setup">
            <span>{n().reason}</span>
            <button type="button" class="btn pri" onClick={() => openSystem("Harnesses", null, true)}>
              {connectWords(n().needs) || t("composer.box.connectHarness")}
            </button>
          </div>
        )}
      </Show>
      <Show when={noModel()}>
        <NoModel role={runsAs()} thread={props.thread ?? null} start={start.model()} setup={hub.setup()} />
      </Show>
      <Show when={unpicked() !== null && !inProject() && !setup()}>
        <div class="cmp-model u-kit u-on-panel" role="group" aria-label={t("composer.model.model")}>
          <span class="cmp-model-w">{unpickedWords()}</span>
          <button type="button" class="u-btn pri" onClick={() => pickModel()}>
            {t("composer.model.pick")}
          </button>
        </div>
      </Show>
      <Show when={carried()}>{(b) => <BriefHeader brief={b()} fallbackTitle={b().title} forHive={!!props.project} />}</Show>
      {/* Messages from this draft waiting on their files: a queued one, or a new discussion's first. */}
      <UploadStrip draft={draftKey()} />
      <AttachedChips draft={draftKey()} />
      <SecretComposerGuard
        thread={props.thread}
        onMove={(words) => {
          // Into the card's covered field when it is drawn here; else handed to the ask's own page (in memory), where its
          // field takes them. Only once they went somewhere is the composer emptied: never lost on the way.
          // A past message moved (one shown from the history): the draft stashed under it comes back, not nothing.
          const empty = () => {
            const was = field?.value ?? text();
            const back = draftAfterMove(hist);
            setHist(IDLE);
            histGen++;
            field?.load(back.text);
            setText(back.text);
            setTagPicks(back.tagPicks);
            keepTyped(back.text);
            // The long pastes were moved with the words (the guard read them as one message): those no chip names go.
            pruneOrphanPastes(draftKey(), withReturned(back.text), { forget: true });
            forgetPastes(was, withReturned(back.text));
          };
          if (props.thread && fillSecretInThread(props.thread, words)) return empty();
          const a = openSecretAsk();
          // No field to take them (no ask, or its asked name is one it cannot save or use): they stay in the composer.
          if (!a || secretAskBlocked(str(a.id))) return;
          handOverToAsk(str(a.id), words);
          empty();
          openAsk(str(a.id));
        }}
        onSend={() => {
          pastGuard = true;
          submit("send");
        }}
      />
      {/* A queued message taken into the words: said over them, with its place in the line and the way out, and the button
          that ends it is Save. The queue itself folds away until then. */}
      <Show when={editing()}>
        <div class="cmp-ed">
          <Ic i="i-edit" class="ic s" />
          <span class="cmp-edt">{t("composer.box.editing")}</span>
          <Show when={queued().length > 1 && editingAt() > 0}>
            <span class="cmp-edn num">
              {t("composer.box.of", { n: String(editingAt()), total: String(queued().length) })}
            </span>
          </Show>
          <button type="button" class="btn cmp-edx" title={t("composer.box.cancelEsc")} onClick={() => (clear(), field?.focus(true))}>
            {t("composer.box.cancel")}
          </button>
        </div>
      </Show>
      <form
        ref={(el: HTMLFormElement) => {
          box = el;
          // Given the focus as a file over the pane goes, with nothing else to give it to: untouched, as when it took it itself.
          marksUntouched(el, () => markAutoFocused(el));
          unbox?.();
          // The ring goes with any drop, also one the words take themselves (their capture-phase handler stops it
          // there, so the box's own `onDrop` never runs), and with a drag let go anywhere or called off.
          const unring = () => setOver(false);
          el.addEventListener("drop", unring, true);
          // Used last (a click, the focus): a paste outside every field comes to this one. A press in the words moves
          // the caret inside a past message shown: Up and Down go between its lines until its edge.
          const used = (e: Event) => {
            usedLast(taker);
            if (e.type === "focusin" || writing()) wrote();
            if (e.type === "pointerdown") restSoon();
            if (e.type === "pointerdown" && field?.element()?.contains(e.target as Node)) (histGen++, setHist(historyMoved(hist)));
          };
          // The focus gone from the words (a press elsewhere, a shortcut, another pane): what the hub gives the history
          // late is no longer wanted.
          const left = (e: FocusEvent) => {
            const words = field?.element();
            if (words?.contains(e.target as Node) && !words.contains(e.relatedTarget as Node | null)) {
              histGen++;
              composingNow = false;
              flushDraftSync(shownKey);
            }
            restSoon();
          };
          const composes = (e: Event) => void (composingNow = e.type === "compositionstart" && !!field?.element()?.contains(e.target as Node));
          // A reference dragged on the pointer (iPadOS, where the sidebar's rows start no drag of their own).
          refDropTarget(el, { accepts: takesRef, over: setOver, drop: takeRef });
          el.addEventListener("keydown", pastWaiting);
          const sized = new ResizeObserver(measureSoon);
          sized.observe(el);
          el.addEventListener("pointerdown", used, true);
          el.addEventListener("focusin", used, true);
          el.addEventListener("focusout", left, true);
          el.addEventListener("compositionstart", composes, true);
          el.addEventListener("compositionend", composes, true);
          ringOff = unring;
          unbox = () => {
            el.removeEventListener("keydown", pastWaiting);
            sized.disconnect();
            el.removeEventListener("pointerdown", used, true);
            el.removeEventListener("focusin", used, true);
            el.removeEventListener("focusout", left, true);
            el.removeEventListener("compositionstart", composes, true);
            el.removeEventListener("compositionend", composes, true);
            el.removeEventListener("drop", unring, true);
          };
        }}
        class={[over() ? "comp drop" : "comp", props.palIn ? "desk-in" : "", voiceOn() ? "comp-rec" : "", steers() || props.ranAhead || stopping() ? "comp-run" : "", hasExtras() ? "comp-has" : "", rests() ? "comp-rest" : "", expanded() ? "comp-tall" : "", tall() || expanded() ? "comp-long" : ""].filter(Boolean).join(" ")}
        data-voice-phase={voiceOn() ? voicePhase() : undefined}
        onDragEnter={dragOver}
        onDragOver={dragOver}
        onDragLeave={(e: DragEvent) => {
          // Only out of the box: from one of its parts to another, it stays ringed.
          if (!(e.currentTarget as Node).contains(e.relatedTarget as Node | null)) setOver(false);
        }}
        onDrop={(e: DragEvent) => {
          setOver(false);
          // Dropped on the words: the field took it where it fell (`RichEditor`).
          if (field?.element()?.contains(e.target as Node)) {
            delete document.documentElement.dataset.dragging;
            clearOwnDrag();
            return;
          }
          const files = filesOf(e.dataTransfer);
          if (files.length) {
            e.preventDefault();
            // Any size, any number: each uploaded into the words.
            if (!editing()) for (const f of files) field?.upload(f);
            return;
          }
          // Anywhere else on the box: at the end, or where the caret last stood.
          if (!carriesOurs(e)) return;
          e.preventDefault();
          const r = readRef(e);
          delete document.documentElement.dataset.dragging;
          clearOwnDrag();
          if (r) takeRef(r);
        }}
        onSubmit={(e) => {
          e.preventDefault();
          submit("send");
        }}
      >
        <Show when={props.palIn}>
          <span class="desk-rest" aria-hidden="true">
            {props.pal}
          </span>
        </Show>
        {/* The words have the composer's whole width; every control stands in the one row under them. */}
        <div class="comp-w">
          {/* Offered once the words are past what the box shows, and while it is open. */}
          <Show when={(tall() || expanded()) && !voiceOn()}>
            <button type="button" class="ib comp-full" aria-label={t("composer.box.expanded")} aria-pressed={expanded() ? "true" : "false"} title={t(expanded() ? "composer.box.smaller" : "composer.box.expanded")} onClick={toggleTall}>
              <Ic i={expanded() ? "i-small" : "i-full"} class="ic s" />
            </button>
          </Show>
          <RichEditor
            // One field on screen by that name: a composer kept out of sight gives it up.
            id={parked() ? undefined : "msg"}
            label={t("composer.box.message", { name: props.name })}
            draft={draftKey()}
            // What a chip opens is shown for this thread, its notes on its draft; a new discussion's, only shown.
            thread={props.thread ?? null}
            messageable={!!props.thread}
            /* Kept for a reload (`drafts.ts`), unless it is a queued message being edited. */
            kept={!editing()}
            initial={untrack(() => givenWords(draftKey()))}
            placeholder={carried() ? t("composer.box.extra") : t("composer.box.message", { name: props.name })}
            api={(a) => {
              field = a;
              // Quotes waiting go in once the field is on the page (its editor made).
              queueMicrotask(() => setFieldOn(true));
              const words = untrack(() => givenWords(draftKey()));
              noteGiven(words);
              if (words) setText(words);
            }}
            onChange={(words) => {
              // Changed by the member, however the editor made it (its own undo and redo, a chip taken off): theirs now.
              unmark?.();
              // Edited: a past message shown is the draft from here on, kept as any. Typed, not spoken: no dictated mark.
              if (browsing(hist) && dictated()) setDictated(false);
              setHist(IDLE);
              histGen++;
              typedAt = performance.now();
              guarded = null;
              setText(words);
              // A picked tag edited or deleted away is no longer picked: a longer name typed where it stood reads as typed.
              // Never one picked just now: `onSelect` adds it, and the words it inserts hold it. Pruned from the picks as
              // they stand, a pick `onSelect` has set but not yet committed included: read as committed, it would be lost.
              setTagPicks((now) => {
                if (!now.length) return now;
                const kept = prunePicks(words, candidates(), now);
                return kept.length === now.length ? now : kept;
              });
              clearSaid(mic);
              if (!words.trim() && dictated()) setDictated(false);
              calmSecretGuard(props.thread ?? null);
              // Emptied by the member: what was kept to go with these words (a refused first message's) goes too.
              if (!editing() && !words.trim() && lastKept.trim()) dropKeptTail(props.thread);
              // A queued message being edited is not a draft: it is in the queue. A paste's chip that came in (copied from
              // another composer, back by an undo) brings its words with it (`keepTyped`).
              if (!editing()) keepTyped(words);
            }}
            onSubmit={() => submit("send")}
            onRefDrop={takesRef}
            onTextPaste={takePaste}
            onOpenPaste={openPaste}
            onPasteRemoved={(undo) => void toast({ text: t("composer.paste.removed"), actions: [{ label: t("composer.box.undo"), run: undoPaste(undo) }], undoShortcut: true })}
            touchOnly={touchOnly()}
            enterkeyhint={touchOnly() ? "enter" : undefined}
            onKeyDown={(e) => {
              // While the @ list is open, its keys are the list's: Enter and Tab take a tag, Escape closes it.
              if (listKeeps(e)) return;
              // Up and Down through the member's past messages here; Escape gives the draft back (`composerHistory.ts`).
              // Any key but a modifier makes what the hub gives the history late stale.
              if (!MODIFIERS.has(e.key)) histGen++;
              if (movesCaret(e.key)) setHist(historyMoved(hist));
              // A file still uploading in the draft is not stashed: its chip would not come back.
              else if (field && (props.history || props.historyPage) && !historyBlocked(e, { listing: listKeeps(e), editing: !!editing(), thread: !!props.thread }) && (browsing(hist) || !field.serialized().pending)) {
                // Read only to enter it, with the caret where it may (never on a line move inside a draft): once in, the
                // history is the one entered (`snapshot`).
                const caret = field.caretPosition();
                const entering = !browsing(hist) && e.key === "ArrowUp" && mayEnter(caret);
                const past: PastMessages = entering ? readHistory() : { items: [], oldestSeq: null };
                if (entering) histPastes = past.pastes ?? [];
                const step = historyKey(hist, e.key, caret, { history: past.items, draft: field.value, tagPicks: tagPicks(), oldestSeq: past.oldestSeq });
                setHist(step.state);
                if (step.handled) {
                  e.preventDefault();
                  if (step.load) recall(step.load);
                  // Up at the oldest shown: the hub may hold older ones.
                  else if (e.key === "ArrowUp" && browsing(hist) && hist.index === 0) olderLate();
                  return;
                }
                // Nothing here yet, in a thread whose earlier messages the hub is still to give: taken, and entered once they come.
                const asked = entering && !past.items.length ? (props.moreHistory?.(null) ?? null) : null;
                if (asked) {
                  e.preventDefault();
                  enterLate(asked);
                  return;
                }
              }
              // Cmd/Ctrl+Shift+Enter: Queue's own key, where a turn runs.
              if (shouldQueueOnEnter(e) && steers() && !editing()) {
                e.preventDefault();
                return void submit("queue");
              }
              // On a phone Enter starts a new line and Send sends; Cmd/Ctrl+Enter sends everywhere (`composerKeys.ts`).
              if (shouldSubmitOnEnter(e, touchOnly())) {
                e.preventDefault();
                // Inside a fenced block still open, a plain Enter is a line of it; Cmd/Ctrl+Enter still sends.
                if (!e.metaKey && !e.ctrlKey && field?.inOpenFence()) return void field.newline();
                submit("send");
              }
              // Never the Escape that ends a composed word (229: one the IME holds).
              if (e.key !== "Escape" || e.isComposing || e.keyCode === 229) return;
              // Taken: the page's own Escape (a sidebar's picked rows let go) is not this press.
              if (expanded()) return void (e.preventDefault(), setExpanded(false));
              if (editing()) clear();
            }}
            onError={setWhySent}
            onFiles={setFiles}
            byPath={sentByPath()}
            chips={!editing()}
            tagsIn={tagsIn()}
          >
            <TriggerMenu
              triggers={[
                // A tag is put in as its words; a thread, an outcome or a task as a chip (`onSelect`), its `@name` taken out.
                { char: "@", spaces: 3, maxLength: 48, insert: (item: { label: string; value: string }) => (isCiteKey(item.value) ? "" : `@${item.label} `) },
                // `/` at the start or after a space (never inside a word, a path or an address), one word long: a
                // command, a snippet or the snippets' actions. What it does takes the `/query` out (`insert`), never a token.
                // Last, and only where the hub offers it: without it a `/` is a character like any other.
                ...(superpowers() ? [{ char: "/", boundary: "word" as const, maxLength: 32, pattern: chineseOffered() ? /[a-z0-9\u3400-\u9fff-]/i : /[a-z0-9-]/i, items: slashData(), filter: slashOffered, insert: () => "" }] : []),
              ]}
              controller={menu}
              // Until every kind is read once and drawn, a name nothing matches yet keeps the list up rather than shut.
              status={(citeRead() && citeDrawn()) || !citing() ? "idle" : "loading"}
              onOpenChange={(open: boolean, details: { trigger: string | null; cancel: () => void }) => {
                // Inside a fenced block still open, a `/` is the code's own.
                if (open && details.trigger === "/" && field?.inOpenFence()) return void details.cancel();
                setListing(open);
              }}
              onSelect={(key: string, details: { trigger: string }) => {
                if (details.trigger === "/") return void queueMicrotask(() => runSlash(key));
                if (isCiteKey(key)) {
                  const ref = citeShown.find((c) => c.key === key)?.ref;
                  if (ref) queueMicrotask(() => field?.insertChip(refChip(ref.kind, ref.id, ref.title)));
                  return;
                }
                setTagPicks((now) => (now.includes(key) ? now : [...now, key]));
              }}
            >
              {/* The count and keys, said from the page's body (kept live behind a modal as the announcer is,
                  `[data-announcer]`): in place it would keep the composer and its pane live behind one. */}
              <Portal>
                <TriggerMenuStatus class="sr" data-announcer="trigger-menu" />
              </Portal>
              {/* Over the composer, its start edge on the composer's: never chasing the caret off the box. */}
              <TriggerMenuContent
                class={(st: { trigger: string | null }) => (st.trigger === "/" ? "mnp upop slp" : uxV2() ? "mnp upop mnp-c" : "mnp upop")}
                container={document.querySelector(".bd > .scr")}
                anchor={boxAnchor}
                side="top"
                align="start"
                sideOffset={8}
                collisionPadding={8}
              >
                <TriggerMenuList class="mnli" aria-label={t(slashListing() ? "composer.slash.list" : inProject() ? (uxV2() ? (viewRefOffered() ? "composer.picker.rolesAllViews" : "composer.picker.rolesAll") : "composer.picker.rolesList") : uxV2() ? (viewRefOffered() ? "composer.picker.modelsAllViews" : "composer.picker.modelsAll") : "composer.picker.modelsList")}>
                  {(st: { trigger: string | null; query: string; items: unknown }) => {
                    // Which list is open, for the list's name: the menu's own state, followed.
                    createEffect(
                      () => st.trigger === "/",
                      (on) => void setSlashListing(on),
                    );
                    return (
                    <Show when={st.trigger === "/"} fallback={
                      <>
                  <For each={tagGroups()} keyed={(g) => g.label}>
                    {(g) => (
                      <TriggerMenuGroup class="mng">
                        <TriggerMenuGroupLabel class="mng-lbl">{g().label}</TriggerMenuGroupLabel>
                        <For each={g().items} keyed={(c) => c.key}>
                          {(c) => (
                            <TriggerMenuItem class="mni" value={c().key} label={c().label} keywords={keywordsOf(c())}>
                              <SuggestionMark c={c()} project={projectId()} />
                              <span class="pkn">{c().label}</span>
                              <Show when={c().hint}>
                                <span class="pka">{hintOf(c())}</span>
                              </Show>
                            </TriggerMenuItem>
                          )}
                        </For>
                      </TriggerMenuGroup>
                    )}
                  </For>
                  <For each={citeGroups()} keyed={(g) => g.label}>
                    {(g) => (
                      <TriggerMenuGroup class="mng">
                        <TriggerMenuGroupLabel class="mng-lbl">{citeSaid(g().label)}</TriggerMenuGroupLabel>
                        <For each={g().items} keyed={(c) => c.key}>
                          {(c, at) => (
                            <TriggerMenuItem class={citeWaits(at(), st.query) ? "mni mni-ref mni-more" : "mni mni-ref"} value={c().key} label={c().ref.title} disabled={citeWaits(at(), st.query)}>
                              <span class="mnm" aria-hidden="true">
                                <RefIcon symbol={c().icon} own={c().own} />
                              </span>
                              <span class="pkn">{c().ref.title}</span>
                              <span class="pka">{c().where}</span>
                              <Show when={c().mark}>
                                <span class="pkm">{c().mark}</span>
                              </Show>
                            </TriggerMenuItem>
                          )}
                        </For>
                      </TriggerMenuGroup>
                    )}
                  </For>
                      </>
                    }>
                      <For each={st.items as SlashData} keyed={(g) => g.label}>
                        {(g) => (
                          <TriggerMenuGroup class="mng">
                            <TriggerMenuGroupLabel class="mng-lbl">{g().label}</TriggerMenuGroupLabel>
                            <For each={g().items} keyed={(it) => it.value}>
                              {(it) => {
                                const row = () => slashRow(it().value);
                                return (
                                  <TriggerMenuItem class="mni sli" value={it().value} label={it().label} keywords={it().keywords}>
                                    <Ic i={row().icon} class="ic s sli-ic" />
                                    <span class="pkn sli-t">{row().title}</span>
                                    <span class="sli-e">
                                      <Show when={row().meta}>
                                        <span class="sli-m num">{row().meta}</span>
                                      </Show>
                                      <Show when={row().slug}>
                                        <code class="sli-s">/{row().slug}</code>
                                      </Show>
                                    </span>
                                  </TriggerMenuItem>
                                );
                              }}
                            </For>
                          </TriggerMenuGroup>
                        )}
                      </For>
                    </Show>
                    );
                  }}
                </TriggerMenuList>
              </TriggerMenuContent>
            </TriggerMenu>
          </RichEditor>
        </div>
        <Show when={whyHandoff()}>
          <p class="why cmpw">
            {whyHandoff()}
          </p>
        </Show>
        <Show when={whyTarget()}>
          <p class="why cmpw">
            {whyTarget()}
          </p>
        </Show>
        <Show when={whySent() === STILL_SENDING}>
          <p class="why cmpw cmpi">
            {sentSaid(whySent())}
          </p>
        </Show>
        <Show when={whySent() && whySent() !== STILL_SENDING}>
          <p class="why cmpw" data-refused="">
            {sentSaid(whySent())}
          </p>
        </Show>
        <Show when={!voiceOn() && dictationSaid()?.owner === mic}>
          <p class="why cmpw vcw">
            {dictationSaid()!.why}
          </p>
        </Show>
        <div class="comp-t comp-bar">
          <span class="tools">
            {/* One Attach at every width: it opens the system file chooser in the same press, many files at once.
                References come in by dragging them onto the composer. */}
            <FileInput
              class="atf"
              controller={fileInput}
              multiple
              disabled={!!editing()}
              onValueChange={(files: File[], d: { cancel: () => void }) => {
                for (const f of files) field?.upload(f);
                d.cancel();
              }}
            >
              <FileInputTrigger class="ib" aria-label={t("composer.box.attach")} title={t("composer.box.uploadFiles")}>
                <Ic i="i-plus" />
              </FileInputTrigger>
            </FileInput>
            {/* A finger's way to the @ list, whose key is two layers down a phone's keyboard. */}
            <Show when={uxV2() && touchOnly() && !editing()}>
              <button type="button" class="ib comp-at" aria-label={t("composer.box.tagOrCite")} title={t("composer.box.tagOrCite")} onClick={() => (field?.focus(true), void menu.open({ trigger: "@" }))}>
                <Ic i="i-at" />
              </button>
            </Show>
          </span>
          <Show when={!props.thread || (props.row && runsAsKnown())}>
            <div class={dictated() && !voiceOn() && !browsingNow() ? "comp-r has-vcd" : "comp-r"}>
              <Picker
                value={current()}
                heading={props.thread && !props.running ? headedTo(props.thread) : null}
                revert={handoffsRefused()}
                onChange={change}
                allowSource={sourcesOn()}
                modelless={inProject()}
                reaching={threadReach().reaching}
                reachingIncomplete={threadReach().incomplete}
                reachingPending={threadReach().pending}
                where={where()}
                opener={(open) => (openPicker = open)}
                // With its chip stepped out of a narrow row: over the whole shape, what is queued and attached with it. Nothing
                // while the row itself is not drawn (dictation has it): the picker is drawn in there, and would be open unseen.
                stand={() => (box?.querySelector(".comp-r")?.getClientRects().length ? [...(box?.parentElement?.children ?? [])].find((el): el is HTMLElement => el.matches(".qs,.brc,.acs,.cmp-up,.cmp-ed,form") && el.getClientRects().length > 0) : undefined)}
                onClose={backFromPicker}
              />
              <Show when={dictated() && !voiceOn() && !browsingNow()}>
                <DictatedPill onRemove={() => (setDictated(false), field?.focus(true))} />
              </Show>
            </div>
          </Show>
          {/* Up brought a past message back: said, with how far back it is and the key that gives the draft back. */}
          <Show when={browsingNow() && !voiceOn()}>
            <span class="comp-hst num">
              <span>{t("composer.box.past")}</span>
              <span class="comp-hsn">{t("composer.box.back", { n: String(histBack()) })}</span>
              <Kbd keys={["esc"]} />
            </span>
          </Show>
          <VoiceButton
            id={mic}
            quiet
            onText={(w) => {
              if (!field) return;
              field.insertText(w);
              setDictated(true);
              field.focus(true);
            }}
            thread={props.thread || undefined}
            project={(props.thread ? str(props.row?.project) : props.project) || undefined}
          />
          {/* While this composer's mic records or writes down, the bar takes the row over: the field stays, hidden. */}
          <Show when={voiceOn()}>
            <VoiceComposerBar
              phase={voicePhase()}
              // Send while it is written down, or the tick swiped up while it records: the message goes once the words
              // are written down, the composer free at once (`sendLater`). Queue where Send queues, Start on a brief.
              sendLabel={t(carried() ? "composer.box.start" : queuesInstead() ? "composer.box.queue" : "composer.box.send")}
              sendDisabled={hubUpdating() || !!editing() || !!openSecretAsk()}
              onSend={() => submit("send", () => detachDictation(mic))}
              // Felt as sent only once it is: any guard that held it back answers false.
              onInstantSend={() => submit("send", () => stopAndDetach(mic)) === true}
              onCancel={() => (cancelDictation(), queueMicrotask(() => field?.focus(true)))}
              // The bar went with the focus in it (nothing heard, a refusal): the words take it back.
              onLeave={() => (!document.activeElement || document.activeElement === document.body) && field?.focus(true)}
            />
          </Show>
          <span class="sendc">
            {/* A turn run ahead of the queue takes no steer (what is sent waits for its admitted turn), but stops; once
                stopped, Stop rests until its end comes, the thread warm or queued again meanwhile. */}
            <Show when={steers() || !!props.ranAhead || stopping()}>
              <button
                type="button"
                class="ib tn stp"
                title={t("composer.box.stop")}
                aria-label={t(stopping() ? "composer.box.stopping" : "composer.box.stop")}
                disabled={stopping()}
                aria-busy={stopping() ? "true" : undefined}
                onPointerDown={(e) => (stopDownAt = e.timeStamp)}
                onPointerCancel={() => (stopDownAt = null)}
                onClick={(e) => {
                  const made = e.detail > 0 ? (stopDownAt ?? e.timeStamp) : e.timeStamp;
                  stopDownAt = null;
                  if (props.thread && made - pressedAt > STOP_AFTER_SEND_MS) requestStop(props.thread, turnId(), send, undefined, props.ranAhead ? (props.openSeq ?? null) : null);
                }}
              >
                <Ic i="i-stop" class="ic sq" />
              </button>
            </Show>
            <Show when={steers() && !queuesInstead() && !editing()}>
              <button type="button" class="btn snd-w" disabled={hubUpdating()} title={t("composer.box.queueNext", { keys: QUEUE_KEYS })} aria-keyshortcuts="Meta+Shift+Enter Control+Shift+Enter" onClick={() => submit("queue")}>
                {t("composer.box.queue")}
              </button>
            </Show>
            <Show
              when={carried()}
              fallback={
                <Show
                  when={!editing()}
                  fallback={
                    <button type="submit" class="btn pri snd-sv" disabled={hubUpdating()} title={t("composer.box.saveEnter")}>
                      {t("composer.box.save")}
                    </button>
                  }
                >
                <Show
                  when={queuesInstead()}
                  fallback={
                    <Show
                      when={steers()}
                      fallback={
                        <button type="submit" class="ib tn snd" aria-label={t("composer.box.send")} data-tip={t("composer.box.send")} data-tip-keys={touchOnly() ? undefined : "Enter"} disabled={hubUpdating()} aria-busy={sending() ? "true" : undefined}>
                          <Ic i="i-up" />
                        </button>
                      }
                    >
                      {/* Into the turn that runs: said by its name, so Queue beside it is the other choice and not a riddle. */}
                      <button type="submit" class="ib tn snd snd-w snd-st" aria-label={t("composer.box.steer")} title={t("composer.box.steerWhat")} disabled={hubUpdating()} aria-busy={sending() ? "true" : undefined}>
                        <Ic i="i-up" />
                        <span class="snd-l">{t("composer.box.steer")}</span>
                      </button>
                    </Show>
                  }
                >
                  {/* A pick staged for another target: what is sent waits for its own turn there, never steered. */}
                  <button type="submit" class="btn pri snd-q snd-w" disabled={hubUpdating()} aria-label={t("composer.box.queueFor", { target: targetLabel(staged() ?? threadTarget()) })} title={t("composer.box.queueFor", { target: targetLabel(staged() ?? threadTarget()) })}>
                    {t("composer.box.queue")}
                  </button>
                </Show>
                </Show>
              }
            >
              <button type="submit" class="btn pri snd-start" disabled={hubUpdating()}>
                {t("composer.box.start")}
              </button>
            </Show>
          </span>
        </div>
      </form>
      <PasteModal
        paste={((at) => (at ? pasteOf(at.id) : null))(pasteOpen())}
        text={pasteOpen()?.text ?? null}
        touch={touchOnly()}
        onSave={pasteActions.save}
        onExpand={pasteActions.expand}
        onRemove={pasteActions.remove}
        onClose={dismissPaste}
        returnTo={pasteBack}
      />
      <Show when={vaultOpen()}>
        <VaultPicker
          open={vaultOpen()}
          anchor={() => box}
          onPick={(e) => {
            setVaultOpen(false);
            field?.insertChip(vaultChip(e.name, e.label, e.kind));
            requestAnimationFrame(() => field?.focus(true));
          }}
          onAdd={() => {
            const hold = holdComposer(held);
            setVaultOpen(false);
            openVaultAdd(hold);
          }}
          onClose={(back) => {
            setVaultOpen(false);
            if (back) requestAnimationFrame(() => field?.focus(true));
          }}
        />
      </Show>
      {/* Mounted once it is asked for or in, so a composer drawn on the first screen fetches nothing for it. */}
      <Show when={snippetsOpen() !== null || SnippetModal.here()}>
        <SnippetModal
          open={snippetsOpen() !== null}
          scope={snippetsScope()}
          scopeLabel={t(projectId() ? "composer.box.kind.project" : "composer.box.home")}
          draft={wordsExpanded(text())}
          start={snippetsOpen() ?? "list"}
          onInsert={insertSnippet}
          onClose={() => setSnippetsOpen(null)}
        />
      </Show>
    </div>
  );
}

export { place };
