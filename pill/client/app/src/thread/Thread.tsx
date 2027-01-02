// A thread, as board 9a draws it: its header, the turns, the live end, the
// queued strip joined to the composer, and the composer.

import { keepBehind } from "../shell/behind";
import { SetupTop } from "../craft/SetupHead";
import { crafted } from "../craft/which";
import { For, Loading, Match, Show, Switch, createEffect, createMemo, createSignal, flush, lazy, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row, Window } from "@pill/sync";
import { currentVersion, resolveMemberUiPrefs, shows, switchers, versionsOf } from "@pill/sync";
import type { Switcher } from "@pill/sync";
import { EditableMessage, MeDictated } from "./Versions";
import { ForkConfirm, ForkedFrom, ReplyActions, forking, requestFork } from "./MessageActions";
import type { ForkAt } from "./MessageActions";
import { forkable, forkedFrom, messageWords, replyForkPoint, replyWords } from "./copyAndFork";
import { MenuCheckboxItem, MenuContent, MenuItem, MenuItemIndicator, MenuTrigger } from "@ui-sdk/solid/menu";
import { PaneMenu as Menu } from "./PaneMenu";
import { AskCard, mayAnswerLate } from "../asks/AskCard";
import { isDismissingAsk } from "../asks/DismissAsk";
import { ShownOnce } from "../asks/ShownOnce";
import { stripAskContext } from "../asks/context";
import { useModel } from "../model";
import { entityOf, openEntity, titleNow } from "../attach/entities";
import { go, go as goPlace, goBack, marks, onLeave, phone, place, replacePlace, settingsAt } from "../route";
import { afterSlide, seedPane } from "../shell/viewport";
import { nameCrumb, sayAbove } from "../shell/breadcrumbs";
import { ScreenTrail, SecondPaneTrail } from "../shell/ScreenTrail";
import { shownPlace, shownScreen } from "../shell/shownPlace";
import { isThreadId } from "../ids";
import { read as hubRead, link, send, status, the, useHealth, useRow, useRows, useRowsLoaded, useRowsOf, usePage, useThread, workingSetActive, takesCuaTakeover } from "../sync";
import { latestGen, threadOrFetched } from "../paging";
import { findThreadOpener, holderName, peek, sameStarted, startedLines, useChildRoles, useTrayRows } from "./threadRows";
import { sendSaid } from "../shell/sendSaid";
import { ASSISTANT_NAME, Ic, Pg, Span, Stamp, cap, clock, dur, fullTime, isoDuration, isoTime, now, ran, spanTitle, str } from "../ui";
import { agoSaid } from "./agoSaid";
import { AssistantAvatar } from "../assistant/AssistantAvatar";
import { dayClock, known as knownAt } from "../times";
import { PromptCacheItems } from "./PromptCacheItems";
import { CACHE_HARNESS, pickOf, runsOnHarness, setPromptCacheSaid } from "./promptCache";
import { usePickerData } from "./pickerData";
import { useSharedRows } from "./sharedRows";
import { ParkedContext, whileShown } from "./parked";
import { threadCache } from "./threadCache";
import { afterPaint } from "../kit/afterPaint";
import { SETUP_WAITING, isSetupOpening, setupUnbegun, setupWaits } from "./setupWaits";
import { useStartModel } from "./startModel";
import { hasFeature } from "../features";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import "../design/advanced.css";
import { presets, restore, setAutoSettleSaid, settleSaid, snooze, snoozeSaid, snoozedUntil, wakeLabel } from "../shell/settle";
import { threadTitle } from "../shell/threadOrder";
import { runsNow } from "../shell/grouping";
import { useSync } from "../shell/hub";
import { announce } from "../shell/Announcer";
import { arriveSent } from "../kit/motion";
import { lessMotion } from "../appearance/motion";
import { LocalImage } from "../md/LocalImage";
import { bodyLang } from "../md/bodyLang";
import { Reply } from "../md/Reply";
import { mayCarryAttached, mayCarryDictated, mayCarryInline, readAttached } from "../attach/format";
import { SentAttached, SentFiles, SentText, inlineIds } from "../attach/Sent";
import type { SentFile } from "../attach/format";
import { EntityChip } from "../attach/EntityChip";
import { createdIds, createdInScript, creatingInside, creatingTool, madeIds } from "../attach/entityIds";
import type { CreatingTool, FoundId } from "../attach/entityIds";
import { sysHeading, systemSaid } from "./systemSaid";
import { PlayAloud } from "../voice/PlayAloud";
import { Changes } from "./Changes";
import { CompactionRow } from "./CompactionRow";
import { Composer, TagMark } from "./Composer";
import { UploadBubbles } from "./UploadBubbles";
import { outgoingBubbles } from "./uploadSend";
import { SlotWait, useSlotWait } from "./SlotWait";
import { heldVerification, listenForVerifications } from "./verification";
import { LeaseWait } from "./LeaseWait";
import { type LeaseWaitInfo, parseLeaseWait } from "./leaseWait";
import { sandboxStatusIcon, sandboxStatusLine } from "./sandboxStatus";
import { hueOf, shownOf, unshown } from "./mentions";
import { SelectionMenu } from "./SelectionMenu";
import { HarnessSubagentCard, cardStateOf, runStateOf, useChildThreadsLoaded, useHydrateChildren } from "./SubagentCard";
import { CrewCard } from "./CrewCard";
import { isWorkBlock, layCrews, receiptOf, restsFolded } from "./crew";
import type { CrewBlock, HelperBlock } from "./crew";
import { ReadingDock } from "./ReadingDock";
import { readAsLeft, retakeSeam, seamOf, withSeam, wroteSince } from "./reading";
import type { Seam } from "./reading";
import { readBefore, readElsewhere, useHubMarks } from "../seen";
import type { Folds } from "./SubagentCard";
import { copyEntityId } from "../clipboard";
import { ExecWhere } from "./ExecBadge";
import { canMessageThread, joinedHere, movedIn } from "./messageable";
import { effectiveThreadRole } from "./execLocation";
import { startedHere } from "./pendingCreate";
import { forgetThread } from "../chat/cardsData";
import { PANEL_WIDTH, controlName, runNode, runState } from "./lineage";
import { pair } from "./pair";
import type { LineageNode, LineageTarget } from "./lineage";
import { LineagePanel, useThreadLineage } from "./Lineage";
import type { ThreadLineage } from "./Lineage";
import { AssetsFrame, FileFrame, LineageFrame, SearchFrame, assetsMode, fileMode, fileWidthSettled, panelWidth, searchMode, useThreadLayout } from "./ThreadLayout";
import { sideCovers } from "./sidePanel";
import { TurnScrubber } from "./TurnScrubber";
import { ThreadAssetsButton, ThreadAssetsDrawer } from "./ThreadAssetsDrawer";
import { KIND_WORD, RAIL_SIZE, buildLandmarks, hopBlockedAt, hopTarget, listedFilter, outlineMode, pickActive, railEnd, railShown, sameLandmarks, scrubberHopDirection, steadyHeight } from "./turnScrubberModel";
import type { Landmark, OutlineFilter, ScrubTurn } from "./turnScrubberModel";
import { buildAssets, sameAssets } from "./threadAssetsModel";
import type { Asset, AssetCache, AssetDeliverable, AssetTurn } from "./threadAssetsModel";
import { useSignatures } from "../deliverables/DeliverableSignatureBadge";
import { signatureToken } from "../deliverables/deliverableSignature";
import { isReleaseDeliverable } from "../deliverables/release/releaseTypes";
import { FindBar, FindButton } from "./search/FindBar";
import { HistoricalJumpBanner } from "./search/HistoricalJumpBanner";
import { OriginReturnStrip } from "./search/OriginReturnStrip";
import { SearchSidePanel } from "./search/SearchSidePanel";
import { useThreadSearch } from "./search/useThreadSearch";
import { blockFor, findKeyLabel, foldFor, foundSteps, freshSince, hitSelectors, jumpSettled, loaded as hitLoaded, onMac, searchableThread, turnFor } from "./search/model";
import type { FindHit, TurnLike } from "./search/model";
import { dropOpener } from "./besideFocus";
import { besideOf, closeBeside, keepReading, leaveBeside, mayLeaveBeside, openBeside, sameTarget, setBesideCheck, setBesideRev, setBesideView, takeReading, type Beside, type Reading } from "./besideStore";
import { targetKey, type DeliverableTarget } from "../deliverables/DeliverableView";
import { SharedSurface, remountSurface } from "../deliverables/sharedSurface";
import { useExpandedFocus } from "../deliverables/expandedFocus";
import { sidebarReturns } from "../shell/SidebarResize";
import { filesInOrder, placementCloses } from "../deliverables/surfaceModel";
import { stepHold, type FileSiblings } from "../deliverables/FileSteps";
import type { Place } from "../route";
import { isPopoutWindow, offersPopout, openInNewWindow, popoutShortcutLabel, threadPopoutTarget } from "../shell/popout";
import type { DeliverablePlacement } from "../deliverables/adapterContract";
import { LooseDeliverables, TurnDeliverables, deliverableRefreshKey, openDeliverable, releaseCardWord, useThreadDeliverables } from "./DeliverableCard";
// Metered media and 3D renders (NI-W7): their cards at the end of the flow, their rows in the background group.
import { MediaRenderCards, useThreadRenders } from "./MediaRenderCard";
import { RENDER_BLOCK_PREFIX, renderTrayItems, settledRenders } from "./mediaRender";
import { QUICK_MOST, keepPlacement, placeDeliverables, quickMeta, settledWrites, threadRevisionSeq, threadTimes } from "./deliverablePlacement";
import type { DeliverablePlacement as FilesPlaced, PlacedDeliverable } from "./deliverablePlacement";
import { LineageScreen } from "./LineageScreen";
import { CuaPreview } from "./CuaPreview";
import { controlSaid, createCuaTakeover } from "./cuaTakeover";
import { HIDDEN_KEY, formFor, hiddenSet, holdOf, isCuaItem, leaseFromNode, readCua, screenLine, stopCuaWord, stopWaitLine, takeoverSupportedFromNode, waitLine, withCua, withHidden } from "./cua";
import { useThisComputer } from "./thisComputer";
import { LiveSessionPreview, useThreadScreens } from "./LiveSessionPreview";
import { SessionScreenshotStrip } from "./SessionScreenshotStrip";
import { SessionChromeSlot } from "../shell/SessionChromePill";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import { canSplitPane, closeSplitPane, detachMiniPill, holdSurface, openSplitPicker, releaseSurface, shownSecondary, splitKeyLabel, splitShown, surfaceHolder, swapSplitPanes } from "../shell/splitPane";
import type { SplitPaneContext } from "../shell/splitPane";
import type { CuaItem } from "./cua";
import { CuaAccessPanel } from "../cua/CuaAccessPanel";
import { accessPhase, recoverable, supersededByAsk } from "../cua/access";
import { sizesDrawn } from "../appearance/active";
import "./cua-preview.css";
import { addCite } from "./cites";
import { readInterleavedCitations, withoutCitations } from "../dictation/cite";
import type { InterleavedPart } from "../dictation/cite";
import { useClamp } from "./useClamp";
import { hidePastes, pastesAsLabels } from "./sentPaste";
import { createPromptReader } from "./promptWords";
import { dictatedMessage, withoutSpoken } from "./spoken";
import {
  agentsDiscussion,
  askHolds,
  askMode,
  trayHolding,
  trayOrder,
  trayReadyOf,
  trayWaitsOn,
  bgJobs,
  consultMode,
  failReason,
  findRun,
  givenOf,
  stepDetailOf,
  stepReadOn,
  dividerSaid,
  headSaid,
  headWord,
  lastActive,
  liveEnd,
  liveEndSays,
  outputClip,
  ownMessage,
  isSeam,
  peerMode,
  readKept as read,
  readTrace,
  runningAbove,
  shownOutput,
  subagentMode,
  taggedModels,
  traceRows,
  turnFailure,
  unlistedLine,
  waitsByAction,
  keepTurns,
  sameData,
  withBackground,
  withDiscussions,
  hasDiscussionAction,
  isLegacyChannelThread,
} from "./blocks";
import type { BgJob, TrayItem } from "./blocks";
import { isCodeModeCall, pictureName, picturesName, pictureSrc, readCodeModeCalls, scriptClip, stripScriptWrapper } from "./codeMode";
import { MindCard } from "./MindCard";
import { antigravityPooled } from "../settings/harnessAuth";
import { routingRead } from "../settings/sourcesOn";
import { ThreadSuggestCard } from "../settings/integrations/ThreadSuggestCard";
import { AccessRequestCard, isOpen as requestOpen, placeRequests } from "../settings/integrations/AccessRequestCard";
import { SetupHost } from "../settings/integrations/SetupSheet";
import { integrationRows, usePluginsAlone } from "../settings/integrations/api";
import type { PluginRow } from "../settings/integrations/types";
import { IconGlyph } from "../settings/integrations/parts";
import { resolveActionIntegrationIcon } from "./integrationIcon";
import type { IconTarget } from "./integrationIcon";
import { ConsultCard, ConsultControls } from "./ConsultCard";
import { PeerAnswerCard, PeerAskCard, peerTitle } from "./PeerCard";
import { BackgroundLine, DiscussionLine } from "./BackgroundLine";
import { DraftViewCards } from "../views/DraftViewCard";
import { useViews } from "../views/data";
import { deliverablePinState, pinOf } from "../views/model";
import { filePin, toggleDeliverablePin, toggleFilePin, unpinRow } from "../views/pins";
import { listedModel, modelWords } from "./modelWords";
// A model's name in words: the cards and the hover read it from here.
export { listedModel, modelWords };
import type { DeliverableRecord } from "../deliverables/types";
import { Tray } from "./Tray";
import { QueuedNext } from "./QueuedNext";
import { createFootRoom } from "./footRoom";
import { JobSheet } from "./JobSheet";
import { MoveTo } from "./MoveTo";
import { toast } from "../kit";
// The unified thread's own rules (T1 to T5, T11, S6), and the second-opinion and peer cards' (T2), loaded with the
// thread: never from the app's sheet or main.tsx.
import "../design/peer-consult.css";
import "../design/thread-unified.css";
import "./discussions.css";
import "./actionUi/action-ui.css";
import { ActionView } from "./actionUi/kit/ActionView";
import { LineChip, Parted } from "./actionUi/kit/parts";
import { chipOf, deltaOf } from "./actionUi/chip";
import { STEP_BYTES, TRACE_BYTES, present } from "./actionUi/registry";
import { turnEstimator } from "./turnHeight";
import { BETWEEN, useVirtual } from "./virtual";
import { OPEN_MS, OPEN_WHOLE_MS, createThreadFollow } from "./follow";
import { leaveOver, watchOver } from "./turnOver";
import { BREATH, IDLE, approach as anchorApproach, awaits as anchorAwaits, copyUnseen, holds, live as anchorLive, measure as anchorMeasure, pendingN, pickPrompt, release as anchorRelease, send as anchorSend, turnOver as anchorTurnOver, unanswered as anchorUnanswered, unheldAt } from "./promptAnchor";
import type { PromptAnchor, SentUnheld } from "./promptAnchor";
import { lastMark } from "./paneMarks";
import { failureNews } from "./failureNews";
import { RETRY_MS } from "./stopping";
import { autoMore, newPager, resetPager } from "./autoMore";
import { aheadOfQueue, awayOf, blockedByAsk, droppedHere, firstInlineKey, forget, heldFailed, hubHolds, idPart, inlinePendingFor, pendingFor, projectArchivedOf, replyEarly, saidBy, sentTurn, sentWait, type SentTurn, takesNow, transcriptRead, turnFailedAt, turnSince, turnTakes, turnUnsaid, waitCancelledAt } from "./pending";
import type { InlineTurn, PendingFeedback } from "./pending";
import { isStopping, requestStop, settleStop } from "./stopping";
import { liveEndOf, openTurnStart } from "./ranAhead";
import { Inline, titled } from "../md/inline";
import { Words } from "../md/Words";
import { markFile, pairedMachine } from "../files/explorer";
import { FILE_HASH, filesPlaceAt, filesPlaceOf, openKeptFile, openThreadFile, parseFileHash, threadNode } from "../files/threadFile";
import type { ActionDetail, Block, HandoffTurn, SubagentRun, SubagentTraceItem, TraceRow, Turn, WorkItem } from "./blocks";
import { HandoffSeam } from "./HandoffSeam";
import { STATE } from "./blocks";
import type { BatchPart, ConsultBlock, PeerAnswerBlock, PeerAskBlock } from "./peerConsultBlocks";
import { batchParts, parseQueuedPeerAnswer } from "./peerConsultBlocks";
import { briefDeliverable, mayCarryBrief, splitBrief, stripBriefContext, type BriefDeliverableTarget } from "./brief";
import { fileIcon, fileKind } from "../attach/fileIcon";
import { actionsTranslated } from "./actionWords";
import { categoryIcon, cleanActionLabel, effectiveCategory, internalStepsWords, isInternalAction, saidLabel, saidStep, saidVerb, shownLabel, summarizeTraceSteps, summarizeWork } from "./actionLanguage";
import { fileActionParts, fileKindIcon, fileTargetOfInput, fileTargetsOfInput, resolveActionNode } from "./actionFile";
import type { ActionFileTarget, FileActionParts } from "./actionFile";
import { collectThreadHistoryPage } from "./composerHistory";
import type { HistoryPage, HistorySource, RemoteHistoryMessage } from "./composerHistory";
import { ENTRANCE_MS, calmClip, openedClip, palClip } from "../board/pillPal/Stage";
import { DESK, Desk, DeskPal, deskCovers, deskState, deskStatus, emptyThread, isMobileViewport, restsIn, threadErrorAtEnd } from "./Desk";
import { StaticAvatar } from "../board/RoleBotAvatar";
import { normalizeRole, palSeedOf } from "../board/pillPal/traits";
import type { OwnerPal } from "./Desk";
import type { PalClip } from "../board/pillPal/Stage";
import { RAW_ID, plainWords } from "../shell/refusals";
import { bindRename, focusRename, holdRestHeight, sendRename } from "../shell/inlineRename";
import type { RenameEnd } from "../shell/inlineRename";
import { giveFocusBack } from "./keysTaken";
import { ProvenanceChips } from "../hive/ProvenanceChips";

/** Asked for by the first thread that needs one: it signs in as Settings does, and no other thread carries that. */
const VerificationCard = lazy(() => import("./VerificationCard"));

/** The way to verify an account from a failed turn's own notice, where no composer has the card: none for a pool's. */
function VerifyHere(props: { thread: string }): JSX.Element {
  const accounts = useSharedRows("account").rows;
  const workspace = useRows("workspace", () => ({ kind: "workspace" }));
  return (
    <Show when={workspace().length > 0 && !antigravityPooled(accounts(), routingRead(workspace()[0]?.routing))}>
      <div class="tfail-a">
        <Show when={heldVerification(props.thread)}>
          {(v) => (
            <a class="u-btn pri" href={v().href} target="_blank" rel="noopener noreferrer">
              {t("thread.verify.complete")}
            </a>
          )}
        </Show>
        <button type="button" class="u-btn" aria-label={t("thread.verify.openSettingsName")} onClick={() => go(settingsAt("models", "antigravity"))}>
          {t("thread.verify.openSettings")}
        </button>
      </div>
    </Show>
  );
}

/** The heights of the messages (px) from which more may lie over them (`msgsRoom`): Jump to latest, the Desk's band and its
 *  fade, the docked question. */
const MSGS_ROOM = [44, 72, 120];

/** A thread opened from a link in this one (the sender, linked find): a jump across the app. */
const openJump = (id: string, project: string | null): void => go({ project, screen: { kind: "thread", id } }, { via: "jump" });

/**
 * A message's words as written: every line break, indent and list kept, fenced code as code, and what it names (an
 * entity, an attachment, a file) as chips in place.
 */
/**
 * A message's words drawn as written. `allowInline` false (`mayCarryInline`): no token, link or id in them is a chip.
 * `cards`: a card it names on its own line drawn in place (PC-3b), only where it may carry blocks (`mayCarryAttached`).
 */
function Paragraphs(props: { text: string; mentions?: Row[]; thread?: string; messageable?: boolean; allowInline?: boolean; cards?: boolean }): JSX.Element {
  return <SentText text={props.text} mentions={props.mentions} thread={props.thread} messageable={props.messageable} allowTokens={props.allowInline !== false} cards={props.cards} tag={(m) => <Tag mention={m} />} />;
}

/**
 * A tag in a sent message: a role's initial in its hue, a model's harness mark, or a project's icon, then its name. A
 * project's tag opens that project.
 */
function Tag(props: { mention: Row }): JSX.Element {
  const m = useModel();
  const name = () => shownOf(props.mention);
  const isRole = () => props.mention.kind === "role";
  const project = () => (props.mention.kind === "project" ? str(props.mention.project) : "");
  const mark = () => (
    <TagMark
      role={isRole()}
      project={!!project()}
      icon={project() ? m.projects().find((p) => str(p.id) === project())?.icon : undefined}
      label={name()}
      harness={str(props.mention.harness) || null}
      hue={hueOf(str(props.mention.role))}
    />
  );
  // A project still there opens; one removed since (or not seen here) reads as words alone.
  const opens = () => (project() && m.projects().some((p) => str(p.id) === project()) ? project() : "");
  return (
    <Show
      when={opens()}
      fallback={
        <span class="mnt" data-kind={str(props.mention.kind)}>
          {mark()}
          <span>@{name()}</span>
        </span>
      }
    >
      {(id) => (
        <button type="button" class="mnt mnt-btn" data-kind="project" title={t("thread.pane.openProject", { name: name() })} onClick={() => void openEntity("project", id())}>
          {mark()}
          <span>@{name()}</span>
        </button>
      )}
    </Show>
  );
}

/**
 * A briefed first message's body (`splitBrief`), drawn the same once its copy is in the transcript as while it is drawn
 * as sent ahead of it: the member's words (if any), then a Deliverable brief as a chip to what it is about
 * (`briefDeliverable`: `target`), opened as its card opens it (`onOpen`); any other brief, or one whose references name
 * nothing to open, folded under them. The chip names it as the member knows it: its id opens it, never drawn. Its name
 * is its words and its label, never a title too, so a screen reader says it once.
 */
function BriefedWords(props: {
  brief: { words: string; head: string; body: string };
  target: BriefDeliverableTarget | null;
  mentions?: Row[];
  thread: string;
  messageable?: boolean;
  files?: SentFile[];
  /** Whether the words' `pill-attached` block is read (`mayCarryAttached`); on by default. */
  allowAttached?: boolean;
  /** Whether the words' inline tokens, links and ids are chips (`mayCarryInline`); on by default. */
  allowInline?: boolean;
  /** Whether the words' dictation signature is read off (`mayCarryDictated`); on by default. */
  allowDictated?: boolean;
  onOpen: (d: BriefDeliverableTarget) => void;
}): JSX.Element {
  return (
    <>
      <Show when={props.brief.words}>
        <Said text={props.brief.words} mentions={props.mentions} thread={props.thread} messageable={props.messageable} files={props.files} allowAttached={props.allowAttached} allowInline={props.allowInline} allowDictated={props.allowDictated} />
      </Show>
      <Show
        when={props.target}
        fallback={
          <details class="brs">
            <summary>{props.brief.head}</summary>
            <Paragraphs text={props.brief.body} thread={props.thread} messageable={props.messageable} allowInline={props.allowInline} />
          </details>
        }
      >
        {(d) => (
          <ul class={props.brief.words ? "acs sent brs-c" : "acs sent brs-c brs-c-solo"} aria-label={t("thread.pane.deliverable")}>
            <li class="ach chf">
              <button
                type="button"
                class="acb"
                data-file={fileKind(d().name)}
                aria-label={t(d().kind === "deliverable" ? "thread.pane.openDeliverable" : "thread.pane.openNamed", { name: d().name })}
                onClick={() => props.onOpen(d())}
              >
                <Ic i={fileKind(d().name) === "file" ? "i-doc" : fileIcon(d().name)} class="ic s" />
                <span class="acw">{d().name}</span>
              </button>
            </li>
          </ul>
        )}
      </Show>
    </>
  );
}

let quotesMade = 0;

/**
 * A passage a message quotes, where it stands among its words: three lines of it until opened, its comment under it.
 */
function SaidQuote(props: { excerpt: string; comment: string }): JSX.Element {
  const id = `cte${(++quotesMade).toString(36)}`;
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  const clamp = useClamp(open, () => setOpen(true));
  return (
    <figure class="cte">
      <blockquote>
        <p id={id} ref={clamp.ref} data-clamp={open() ? undefined : ""}>
          {props.excerpt}
        </p>
      </blockquote>
      <Show when={clamp.long() || open()}>
        <button type="button" class="lk cte-more" aria-expanded={open() ? "true" : "false"} aria-controls={id} onClick={() => setOpen((v) => !v)}>
          {t(open() ? "thread.pane.showLess" : "thread.pane.showFullQuote")}
        </button>
      </Show>
      <Show when={props.comment}>
        <figcaption>{props.comment}</figcaption>
      </Show>
    </figure>
  );
}

/**
 * A message of yours: its words and the passages it quotes, each where it was put (a reply under the quote it answers),
 * then the tags it carries. The files
 * it carried open from it; `messageable`: comments on them go on the thread's draft (a thread that takes no messages
 * only shows them). `allowAttached` false: a message that came in on a channel, whose block is never read.
 * `allowInline` false (`mayCarryInline`): no token, link or id in its words is a chip, and none of them stands for a
 * file it carried. `allowDictated` false (`mayCarryDictated`): a dictation signature in it is drawn as its words.
 */
function Said(props: {
  text: string;
  mentions?: Row[];
  thread?: string;
  messageable?: boolean;
  files?: SentFile[];
  filesLast?: boolean;
  allowAttached?: boolean;
  allowInline?: boolean;
  allowDictated?: boolean;
}): JSX.Element {
  // Only a message that may carry a block (`mayCarryAttached`) reads one: in one that came in on a channel it is its
  // sender's words, drawn as written, never chips, comments or view choices, and nothing in it is hidden.
  const attached = createMemo(() => (props.allowAttached !== false ? readAttached(props.text) : null));
  // A dictated message's signature is the agent's to read, never drawn: its bubble carries the mark instead. Only in a
  // message that may carry one (`mayCarryDictated`): elsewhere it is its sender's words.
  // The same parts kept while the words read the same (the message drawn again as its turn takes it): a quote opened
  // stays opened.
  const parts = createMemo(
    (): InterleavedPart[] => {
      const words = attached()?.words ?? props.text;
      return readInterleavedCitations(props.allowDictated !== false ? withoutSpoken(words) : words);
    },
    { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );
  // Its words alone, every part of them: what they name and tag.
  const rest = createMemo(() => parts().flatMap((p) => (p.kind === "text" ? [p.text] : [])).join("\n\n"));
  // Its words as its tags are looked for in them: one named only in a long paste is not shown by its chip.
  const said = createMemo(() => (props.allowInline !== false ? hidePastes(rest()) : rest()));
  // What the words show as chips in place is not listed again under them. In words that may carry no chip
  // (`mayCarryInline`), none is drawn, so a forged `[[pill:att:<id>:…]]` never hides a file it truly carried.
  const inline = createMemo(() => (props.allowInline !== false ? inlineIds(rest()) : new Set<string>()));
  // The files it carried that neither its words nor its block name: a line's photo, or one kept before descriptors
  // went apart from the words.
  const extra = createMemo(() => (props.files ?? []).filter((f) => !inline().has(f.id) && !attached()?.attachments.some((a) => a.id === f.id)));
  // What it carried: over a member's words (their bubble), under the words and the tags in a line of the hub's or
  // another thread's (`filesLast`; the words, then the tags, then the files).
  const carried = () => (
    <>
      <Show when={attached()}>{(a) => <SentAttached attached={a()} inline={inline()} thread={props.thread} messageable={props.messageable} />}</Show>
      <SentFiles files={extra()} thread={props.thread} messageable={props.messageable} />
    </>
  );
  return (
    <>
      <Show when={!props.filesLast}>{carried()}</Show>
      <For each={parts()}>
        {(p) =>
          p.kind === "cite" ? (
            <SaidQuote excerpt={p.excerpt} comment={p.comment} />
          ) : (
            // A card it names drawn in place only where it may carry blocks (`mayCarryAttached`): never an outside sender's words.
            <Paragraphs text={p.text} mentions={props.mentions} thread={props.thread} messageable={props.messageable} allowInline={props.allowInline} cards={props.allowAttached !== false} />
          )
        }
      </For>
      <Show when={props.mentions && unshown(said(), props.mentions).length > 0}>
        <p class="mnr">
          <For each={unshown(said(), props.mentions!)}>{(m) => <Tag mention={m} />}</For>
        </p>
      </Show>
      <Show when={props.filesLast}>{carried()}</Show>
    </>
  );
}

/** A value an action was given, as lines a person reads: words as they are (JSON in words laid out), anything else as its JSON. */
function shownValue(v: unknown): string {
  if (typeof v === "string") return /^\s*[[{]/.test(v) ? shownOutput(v) : v;
  if (typeof v === "number" || typeof v === "boolean") return String(v);
  return JSON.stringify(v, null, 2);
}

/** Presses of Find's "open thread" whose thread no view watched: only the latest one's answer may move the screen. */
const findOpens = latestGen();
const firstLine = (text: string) => text.split("\n").find((l) => l.trim())?.trim() ?? "";

/** A field's key as words ("Question", "Old string"). */
const fieldName = (k: string) => cap(k.replace(/[_-]+/g, " ").replace(/([a-z])([A-Z])/g, "$1 $2").toLowerCase());

/**
 * An action's detail, read from the hub when the line is opened. It is read again when the action's state changes
 * while the line is open (it returned, failed); a closed line forgets it and reads it afresh when opened. A
 * subagent's progress never reads it again. Only the newest answer counts: one that comes after a newer ask is
 * dropped.
 */
function useDetail(thread: () => string, item: () => WorkItem, open: () => boolean) {
  const [detail, setDetail] = createSignal<ActionDetail | null | undefined>(undefined);
  const [failed, setFailed] = createSignal(false);
  let asked = 0;
  // The ask on its way, shared: a file chip pressed and the line opened read the detail once between them.
  let pending: Promise<ActionDetail | null> | null = null;
  const read = (): Promise<ActionDetail | null> => {
    const it = item();
    if (it.kind !== "action" || it.seq === undefined) return Promise.resolve(null);
    const n = ++asked;
    setFailed(false);
    const p = the()
      .detail(thread(), it.seq)
      .then(
        (d) => {
          const got = (d as ActionDetail | null) ?? null;
          if (n === asked) setDetail(got);
          return got;
        },
        (e: unknown) => {
          if (n === asked) setFailed(true);
          throw e;
        },
      );
    pending = p;
    p.then(
      () => pending === p && (pending = null),
      () => pending === p && (pending = null),
    );
    return p;
  };
  const load = (again = false) => {
    const it = item();
    if (it.kind !== "action" || it.seq === undefined || (!again && (detail() !== undefined || pending))) return;
    read().catch(() => {});
  };
  /** The detail now: as held, the ask on its way, or asked for once (a file chip's press). */
  const ensure = (): Promise<ActionDetail | null> => {
    const d = detail();
    if (d !== undefined) return Promise.resolve(d);
    return pending ?? read();
  };
  // What it is read again on: its state, and for a line of a Code Mode script's (a call it made, the pictures it showed)
  // also the script's close (`stepReadOn`): the script's detail is whole only from then, after the line itself settled
  // (Review 2 P2-1). A memo, so a piece that changes neither never reads it again (engineering/solid-2-ui-hazards §1).
  const readOn = createMemo(() => {
    const it = item();
    return `${it.state ?? ""}|${stepReadOn(it)}`;
  });
  createEffect(
    readOn,
    (state, was) => {
      if (was === undefined || state === was) return;
      // Open: what it shows stays until the newer answer replaces it. Closed: forgotten, and any answer on its way dropped.
      if (open()) load(true);
      else {
        asked++;
        pending = null;
        setDetail(undefined);
      }
    },
  );
  return { detail, failed, load, ensure };
}

/** A field of what an action was given, by its name: unique in its call, and the same each time the call is read again. */
const fieldKey = (f: readonly [string, unknown]): string => f[0];

/** Whether a field of what an action was given says the file its bar already shows. */
const sameFile = (v: unknown, path: string | undefined): boolean => !!path && typeof v === "string" && v.trim() === path;

/** The machine a file an action named is on, as the device's copy knows its nodes and places; null: the thread's own. */
function actionNode(t: ActionFileTarget): string | null {
  return resolveActionNode(t, {
    nodes: (() => {
      try {
        return (the().list({ kind: "node" }) ?? []).map((id) => the().row("node", id)).filter((r): r is Row => !!r);
      } catch {
        return [];
      }
    })(),
    place: (id) => {
      try {
        return the().row("place", id);
      } catch {
        return null;
      }
    },
  });
}

/**
 * Opens the file an action read or wrote (2.5, `openThreadFile`): a picture, a recording, a film or a PDF in the
 * Deliverable Overlay over the thread, its notes on the thread's draft when it takes messages; anything else in Files,
 * or beside the thread when its machine or folder is not known.
 */
function openActionFile(thread: string, target: ActionFileTarget, messageable: boolean): Promise<void> {
  const node = actionNode(target);
  return openThreadFile(thread, target.path, messageable, node ? { node } : {});
}

/** Who a message of the member's is from, for who hears it (said apart: `t` is a turn where they are drawn). */
const youSaid = (): string => t("thread.pane.you");

/** Said when a line's file can't be placed: never a press that does nothing. */
const couldNotOpen = (file: string) => toast({ text: t("thread.pane.notOpened", { file }), tone: "fault" });

/**
 * A line's file, as a chip of its own beside its verb: pressed, it opens the file; the rest of the line still opens
 * the line. Its open mark is always drawn (a finger has no hover to find it); a press that waits on the hub over
 * 150ms turns it to a spinner. A second press while the first is on its way does nothing.
 */
function FileChip(props: { file: string; onOpen: () => Promise<void> | void }): JSX.Element {
  const [busy, setBusy] = createSignal(false);
  let going = false;
  let alive = true;
  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => {
    alive = false;
    clearTimeout(timer);
  });
  const press = async (e: MouseEvent) => {
    // The line's own press is the row's: this one is the file's alone.
    e.stopPropagation();
    if (going) return;
    going = true;
    timer = setTimeout(() => alive && setBusy(true), 150);
    try {
      await props.onOpen();
    } catch {
      // Said by the opener: nothing more here.
    } finally {
      clearTimeout(timer);
      going = false;
      if (alive) setBusy(false);
    }
  };
  return (
    <button type="button" class="alf" aria-label={t("thread.pane.openNamed", { name: props.file })} title={t("thread.pane.openNamed", { name: props.file })} aria-busy={busy() ? "true" : undefined} onClick={press}>
      <span class="alft">{props.file}</span>
      <span class="alfi" aria-hidden="true">
        <Show when={busy()} fallback={<Ic i="i-open" />}>
          <span class="run mv">
            <i />
          </span>
        </Show>
      </span>
    </button>
  );
}

/** An opened line's file, its whole path, as a bar that opens it. `bare`: by its open mark alone, as a line's file chip is. */
function FileBar(props: { target: ActionFileTarget; kind: "read" | "edit"; bare?: boolean; onOpen: () => void }): JSX.Element {
  return (
    <button type="button" class="ald-file" aria-label={t("thread.pane.openNamed", { name: props.target.path })} title={props.target.path} onClick={() => props.onOpen()}>
      <Ic i={fileKindIcon(props.target.path, props.kind)} class="ic ald-fi" />
      <span class="ald-fp">
        <Show when={props.bare} fallback={props.target.path}>
          <bdi dir="ltr">
            <Parted text={props.target.path} />
          </bdi>
        </Show>
      </span>
      <span class="ald-fo">
        <Show when={!props.bare}>{t("thread.pane.open")}</Show>
        <Ic i="i-open" />
      </span>
    </button>
  );
}

/** The files a patch of several changed, each a chip that opens it (HM-17 P2-5), where its `paths` were a list. */
function PatchFiles(props: { thread: string; targets: ActionFileTarget[]; messageable: boolean }): JSX.Element {
  return (
    <div class="ald-files">
      <span class="ald-h">{t("thread.pane.files")}</span>
      <div class="ald-chips">
        {/* Keyed by path: read again every RUN_REFRESH_MS in RunStep, each chip keeps its node, focus, and in-flight guard. */}
        <For each={props.targets} keyed={(t) => t.path}>
          {(t) => <FileChip file={t().path} onOpen={() => openActionFile(props.thread, t(), props.messageable)} />}
        </For>
      </div>
    </div>
  );
}

/** What opens the files a call was on, in a native drawer with no path of its own to say: the one it names as a bar, a patch's several as chips. */
function ActionFiles(props: { thread: string; input: unknown; parts: FileActionParts | null; own?: ActionFileTarget; messageable: boolean }): JSX.Element {
  // `own`: the file its view was read from, for one its line cannot name (`Makefile`, `my notes.md`).
  const target = createMemo(() => (props.parts ? fileTargetOfInput(props.input, props.parts) : null) ?? props.own ?? null);
  const several = createMemo(() => (target() ? [] : fileTargetsOfInput(props.input)));
  return (
    <>
      <Show when={target()}>{(t) => <FileBar target={t()} kind={props.parts?.kind ?? "read"} bare onOpen={() => void openActionFile(props.thread, t(), props.messageable)} />}</Show>
      <Show when={several().length > 0}>
        <PatchFiles thread={props.thread} targets={several()} messageable={props.messageable} />
      </Show>
    </>
  );
}

/**
 * What an action did, opened in place: how it ended (why it failed first, apart from what it printed), what it was
 * given (its command or file, then its other fields) and what it returned, laid out and cut to a screen with the
 * rest a tap away.
 */
function ActionBody(props: { item: WorkItem; detail: ActionDetail | null | undefined; failed: boolean; agent?: SubagentRun; id: string; thread: string; parts?: FileActionParts | null; messageable?: boolean }): JSX.Element {
  const [all, setAll] = createSignal(false);
  const d = () => props.detail;
  // The file a line that read or wrote one names, from what it was given: a bar that opens it, in place of its path.
  const target = createMemo(() => {
    const p = props.parts;
    const t = p ? fileTargetOfInput(d()?.input, p) : null;
    return p && t ? { ...t, kind: p.kind } : null;
  });
  const isFailed = () => props.item.state === "failed";
  const running = () => props.item.state === "running";
  // A plain action's own line is its title: a `description` that only says it again is no field.
  // Its own thread's folder as `cwd` says nothing; another's, or a worktree, says where it ran.
  // A Code Mode script drawn as one line (no trace of its calls, or the line that says it failed): its source as code,
  // its output without the wrapper.
  const script = () => !props.agent && isCodeModeCall(props.item.toolId, { input: d()?.input, innerTools: props.item.innerTools, innerCalls: props.item.innerCalls });
  const given = createMemo(() => givenOf(d()?.input, !!props.agent, props.agent ? props.agent.task : props.item.text, props.thread, props.agent ? undefined : props.item.toolId));
  // A patch of several files: each a chip of its own, in place of its `paths` as a list (HM-17 P2-5).
  const patchTargets = createMemo(() => (target() ? [] : fileTargetsOfInput(d()?.input)));
  // What it was given, less what the file bar or the chips already say (a call's `path`, `file_path` or `paths`).
  const fields = createMemo(() => given().fields.filter((f) => !sameFile(f[1], target()?.path) && !(patchTargets().length > 0 && f[0] === "paths")));
  const out = createMemo(() => shownOutput(script() ? stripScriptWrapper(str(d()?.output)) : str(d()?.output)));
  const reason = createMemo(() => (isFailed() ? failReason(d()) : ""));
  // Its reason is the whole of what it returned: said once, as the reason.
  const rest = createMemo(() => (out() && out().trim() !== reason() ? out() : ""));
  const shown = createMemo(() => (all() ? { text: rest(), lines: 0, cut: false } : outputClip(rest(), given().code || isFailed())));
  const exit = () => (typeof d()?.exit_code === "number" ? (d()!.exit_code as number) : null);
  const status = () => {
    if (running()) return t(props.agent ? "thread.pane.working" : "thread.pane.running");
    if (d()?.closed_by_node && !isFailed()) return t("thread.pane.endedWithTurn");
    return exit() !== null && exit() !== 0 ? t("thread.pane.doneExit", { code: String(exit()) }) : t("thread.pane.done");
  };
  return (
    <div class="ald" id={props.id}>
      {/* When it ran, in words, at once: it needs nothing the hub is asked for, and a touch has no hover to show it. */}
      <Show when={spanTitle(props.item.at, props.item.end, running(), now())}>
        {(when) => (
          <p class="ald-at num">
            <time datetime={isoTime(props.item.at)}>{when()}</time>
          </p>
        )}
      </Show>
      <Show when={d() !== undefined || props.failed} fallback={<p class="ald-w" aria-busy="true" />}>
        <Show when={!props.failed} fallback={<p class="ald-n">{t("thread.pane.notLoaded")}</p>}>
          <Show
            when={isFailed()}
            fallback={
              <p class="ald-s">{status()}</p>
            }
          >
            <div class="ald-err">
              <Ic i="i-fault" class="ic s" />
              <div>
                <b>{exit() !== null && exit() !== 0 ? t("thread.pane.failedExit", { code: String(exit()) }) : t("thread.pane.failed")}</b>
                <Show when={reason()}>
                  <p>{reason()}</p>
                </Show>
              </div>
            </div>
          </Show>
          <Show when={target()}>
            {(t) => <FileBar target={t()} kind={t().kind} onOpen={() => void openActionFile(props.thread, t(), props.messageable !== false)} />}
          </Show>
          <Show when={patchTargets().length > 0}>
            <PatchFiles thread={props.thread} targets={patchTargets()} messageable={props.messageable !== false} />
          </Show>
          <Show when={given().lead && !(target() && given().lead.trim() === target()!.path)}>
            <Show when={given().script} fallback={
              <Show when={given().code} fallback={<p class="ald-lead">{given().lead}</p>}>
                <pre class="ald-cmd">
                  <code>{given().lead}</code>
                </pre>
              </Show>
            }>
              <ScriptSource source={given().lead} id={`${props.id}-src`} />
            </Show>
          </Show>
          <Show when={fields().length > 0}>
            <dl class="ald-in">
              {/* Keyed by the field's name: read again as it runs, a field keeps its node and what was selected in it. */}
              <For each={fields()} keyed={fieldKey}>
                {(f) => (
                  <div>
                    <Show when={f()[0]}>
                      <dt>{fieldName(f()[0])}</dt>
                    </Show>
                    <dd>{shownValue(f()[1])}</dd>
                  </div>
                )}
              </For>
            </dl>
          </Show>
          <Show when={rest()}>
            <div class="ald-out">
              <span class="ald-h">{t(props.agent ? "thread.pane.result" : "thread.pane.output")}</span>
              <pre class="ald-o">{shown().text}</pre>
              <Show when={shown().cut || all()}>
                <button type="button" class="lk ald-all" aria-expanded={all() ? "true" : "false"} onClick={() => setAll(!all())}>
                  {all() ? t("thread.pane.showLess") : t("thread.pane.showAllLines", { n: String(shown().lines) })}
                </button>
              </Show>
            </div>
          </Show>
          <Show when={!given().lead && !fields().length && !target() && !patchTargets().length && !rest() && !isFailed() && !running()}>
            <p class="ald-n">{t("thread.pane.nothingReturned")}</p>
          </Show>
        </Show>
      </Show>
    </div>
  );
}

/**
 * A Code Mode script's source (`code`, `script` or `source`), as code: its first lines, and the rest a tap away
 * ("Show all N lines"), never a table of what it was given.
 */
function ScriptSource(props: { source: string; id: string }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const shown = createMemo(() => scriptClip(props.source, open()));
  // Longer than its fold: the one case with a control.
  const long = createMemo(() => scriptClip(props.source, false).cut);
  return (
    <div class="ald-src">
      <pre class="ald-cmd ald-script" id={props.id} data-open={open() ? "" : undefined}>
        <code>{shown().text}</code>
      </pre>
      <Show when={long()}>
        <button type="button" class="lk ald-all" aria-expanded={open() ? "true" : "false"} aria-controls={props.id} onClick={() => setOpen(!open())}>
          {open() ? t("thread.pane.showLess") : t("thread.pane.showAllLines", { n: String(shown().lines) })}
        </button>
      </Show>
    </div>
  );
}

/**
 * What a creating call made or named (an outcome filed, a task, a thread, a page, an ask), as chips under its line:
 * read once it has returned, and only the ones that resolve are drawn. A Code Mode script's are what its entry says
 * its inner calls made (`createdEntities`), drawn at once; a script that called a creating tool and said none is read
 * from its detail's trace once it has returned.
 */
function Made(props: { thread: string; item: WorkItem }): JSX.Element {
  const script = () => props.item.kind === "action" && isCodeModeCall(props.item.toolId, props.item);
  // Plain words, so a piece streamed in with the same ids draws the same chips (never mounted again).
  const saidKey = createMemo(() => (props.item.kind === "action" ? (props.item.createdEntities ?? []).join(" ") : ""));
  const said = createMemo(() => madeIds(saidKey() ? saidKey().split(" ") : []));
  // By its tool id first: a narrated line ("Filed task …") names no tool; an older one is read by its words.
  const tool = () => {
    if (props.item.kind !== "action") return null;
    if (script()) return creatingInside(props.item.innerTools);
    return creatingTool(props.item.text, props.item.toolId);
  };
  const [ids, setIds] = createSignal<FoundId[]>([]);
  // Keyed by plain words, held in a memo: each streamed piece brings a new item object, and an effect never compares
  // (engineering/solid-2-ui-hazards §1), so a bare getter would read the detail again from the hub for every piece.
  // A call a script made (`codeModeStepId`) reads the script's detail and its own call in it (`stepDetailOf`), once
  // the script closed (`stepReadOn`): never again for each piece it streams.
  const readKey = createMemo(() => `${tool() ?? ""}|${props.item.state ?? ""}|${props.item.codeModeStepId ? stepReadOn(props.item) : (props.item.seq ?? "")}|${script() ? "s" : ""}|${saidKey() ? "said" : ""}|${props.item.codeModeStepId ?? ""}`);
  createEffect(
    readKey,
    (key) => {
      const [t, state, seqWords, inside, given, stepId] = key.split("|") as [string, string, string, string, string, string];
      const seq = seqWords === "" ? undefined : Number(seqWords);
      if (!t || given || seq === undefined || state === "running" || state === "failed") return;
      const made = t as CreatingTool;
      let live = true;
      the()
        .detail(props.thread, seq)
        .then((d) => {
          if (!live) return;
          const whole = d as ActionDetail | null;
          if (inside) return void setIds(createdInScript(readCodeModeCalls(whole?.code_mode_calls), str(whole?.output), props.item.innerTools, 4, props.thread));
          const detail = stepId ? stepDetailOf(whole, { codeModeStepId: stepId, stepPath: props.item.stepPath, toolId: props.item.toolId }) : whole;
          setIds(createdIds(made, str(detail?.output), detail?.input));
        })
        .catch(() => {});
      return () => {
        live = false;
      };
    },
  );
  // Never the thread itself: a creating call's answer may echo the thread that called it (`outcome_propose`).
  const shown = createMemo(() => (said().length ? said() : ids()).filter((f) => f.id !== props.thread));
  return (
    <Show when={shown().length > 0}>
      <span class="alx">
        <For each={shown()}>{(f) => <EntityChip kind={f.kind} id={f.id} />}</For>
      </span>
    </Show>
  );
}

/**
 * The pictures a Code Mode script's call returned, or the script showed itself, under its line: each read where the
 * thread runs and opened whole on a tap, as a reply's picture is (`LocalImage`). It is called by its line's words, or
 * by its place where the line has several ("Picture 1 of 2"), on screen and off, never by the file's own name (a hash).
 * Several are a group called by the line's words, for who hears them.
 */
function LinePictures(props: { item: WorkItem; thread: string; messageable?: boolean }): JSX.Element {
  const called = (at: number) => pictureName(saidLabel(props.item), at, props.item.images?.length ?? 0);
  return (
    <Show when={props.item.images?.length}>
      {(n) => (
        <span class="al-pics" data-many={n() > 1 ? "" : undefined} role={n() > 1 ? "group" : undefined} aria-label={picturesName(saidLabel(props.item), n())}>
          {/* Keyed by its file: a piece streamed in with the same pictures never draws one again. */}
          <For each={props.item.images} keyed={(path) => path}>
            {(path, at) => <LocalImage thread={props.thread} src={pictureSrc(path())} alt={called(at())} title={called(at())} messageable={props.messageable} />}
          </For>
        </span>
      )}
    </Show>
  );
}

/** A script's steps past those its entry keeps, counted on a line of their own: nothing of them is kept to open. */
function MoreSteps(props: { item: WorkItem }): JSX.Element {
  return (
    <li class="al al-more" data-state={props.item.state}>
      <span class="alh">
        <span class="alc" aria-hidden="true">
          <Show when={props.item.state === "running"}>
            <span class="run mv">
              <i />
            </span>
          </Show>
        </span>
        <span class="ax">
          <span class="alt one num">{saidLabel(props.item)}</span>
        </span>
      </span>
    </li>
  );
}

/** How far a subagent has got, in words: its steps, and how many failed. */
function stepsSaid(run: SubagentRun): string {
  const steps = run.steps === 1 ? t("thread.pane.steps.one") : t("thread.pane.steps.many", { n: String(run.steps) });
  return run.failed > 0 ? t("thread.pane.stepsFailed", { steps, n: String(run.failed) }) : steps;
}

/**
 * A computer step opened in place (C1): when it ran, the app it acted in, why it failed in plain words, and its kept
 * picture once the node sends one (`thumbnail_ref`, gap G9; it does not today).
 */
function CuaStepBody(props: { item: CuaItem; step: CuaItem["cua"]; id: string }): JSX.Element {
  return (
    <div class="ald cua-sd" id={props.id}>
      <Show when={spanTitle(props.item.at, props.item.end, props.item.state === "running", now())}>
        {(when) => (
          <p class="ald-at num">
            <time datetime={isoTime(props.item.at)}>{when()}</time>
          </p>
        )}
      </Show>
      <Show when={props.step.app}>
        <p class="ald-s">{t("thread.pane.inApp", { app: props.step.app })}</p>
      </Show>
      <Show when={props.step.status === "failed" && props.step.error}>
        <div class="ald-err">
          <Ic i="i-fault" class="ic s" />
          <div>
            <b>{t("thread.pane.failed")}</b>
            <p>{props.step.error}</p>
          </div>
        </div>
      </Show>
      <Show when={props.step.thumb}>{(src) => <img class="cua-thumb" src={src()} alt={props.step.summary} loading="lazy" />}</Show>
    </div>
  );
}

/**
 * The member's own plugins, read (they alone, never the whole catalog) only once an action line needs one's icon (a custom plugin's, or a
 * tool server a transcript from before named): one read for the app, shared with Settings, never one per line.
 */
let pluginRows: (() => PluginRow[]) | null = null;
const pluginIconOf = (matches: (id: string) => boolean): string | undefined => {
  pluginRows ??= usePluginsAlone();
  return pluginRows().find((p) => matches(p.id))?.iconSvg;
};

/** The icon of the integration an action used, when it has one to show (else the line keeps its own). */
const integrationIconOf = (item: IconTarget) => resolveActionIntegrationIcon(item, pluginIconOf);

/**
 * One line of a turn's work, opened in place: an action shows its whole name, what it was given and what it returned
 * (read from the hub when opened: they are kept beside the transcript, not in it); a thought shows all of itself. A
 * subagent's line (`agent`) says its task, what it does now and how far it has got, as it works.
 */
function WorkLine(props: { item: WorkItem; thread: string; agent?: SubagentRun; onOpen?: (open: boolean) => void; messageable?: boolean }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const id = `wd-${props.thread}-${props.item.key}`;
  const isAction = () => props.item.kind === "action";
  const thought = createMemo(() => titled(props.item.text));
  const { detail: read, failed, load, ensure } = useDetail(
    () => props.thread,
    () => props.item,
    open,
  );
  // A call a Code Mode script made reads as any action: the script's detail, projected to that call.
  const detail = createMemo(() => (props.item.codeModeStepId ? stepDetailOf(read(), props.item) : read()));
  const running = () => props.item.state === "running";
  const bad = () => props.item.state === "failed";
  // A computer step (C1): a work line with a laptop, opened for its kept picture and why it failed (no detail to read).
  const step = () => (isCuaItem(props.item) ? props.item.cua : null);
  // A line that read or wrote one file: its verb, and its file as a chip that opens it. Nothing is read for it until
  // the chip is pressed.
  const parts = createMemo(() => (isAction() && !props.agent && !step() ? fileActionParts({ ...props.item, text: shownLabel(props.item) }) : null));
  const toggle = () => {
    const next = !open();
    setOpen(next);
    props.onOpen?.(next);
    if (next) load();
  };
  let alive = true;
  onCleanup(() => (alive = false));
  // The file is placed from what the action was given: the detail as held, or read once (shared with the drawer).
  const openFile = async () => {
    const p = parts();
    if (!p) return;
    let d: ActionDetail | null = null;
    try {
      d = await ensure();
    } catch {
      d = null;
    }
    if (!alive) return;
    const projected = props.item.codeModeStepId ? stepDetailOf(d, props.item) : d;
    // A script's call that kept nothing it was given (OpenCode's) is opened by the file its step named.
    const t = fileTargetOfInput(projected?.input, p) ?? (props.item.stepPath ? { path: props.item.stepPath } : null);
    if (!t) return void couldNotOpen(p.file);
    await openActionFile(props.thread, t, props.messageable !== false);
  };
  // What it is drawn as where the hub offers it (actionUi): its chip on this line, its drawer under it. The chip is the
  // entry's own hint: a folded line never asks the hub for its detail. One from a node that sent none has a chip once its
  // detail was read to open it. A subagent, a computer's step and a script drawn whole keep the line and drawer they have.
  const offered = createMemo(() => hasFeature("native_action_ui"));
  const nativeLine = () => offered() && isAction() && !props.agent && !step() && props.item.more === undefined && !isCodeModeCall(props.item.toolId, props.item);
  const native = createMemo(() => (nativeLine() ? present({ toolId: props.item.toolId, integration: props.item.integration, state: props.item.state, delta: deltaOf(props.item.rowHint) }, detail(), props.item.codeModeStepId ? STEP_BYTES : undefined) : null));
  const chip = createMemo(() => (nativeLine() && !bad() ? (chipOf(props.item.rowHint) ?? native()?.chip ?? null) : null));
  const drawnNative = () => nativeLine() && (!open() || !!native() || (detail() === undefined && !failed()));
  // Opened to why it failed, the fault mark is on the reason and the line has its own again: one of them, never two.
  const toldWhy = () => open() && !!native() && !!failReason(detail());
  const took = () => (props.item.end ?? 0) - (props.item.at ?? props.item.end ?? 0) >= 1000;
  const openNamed = (path: string, node?: string) => void openActionFile(props.thread, { path, ...(node ? { node } : {}) }, props.messageable !== false);
  // The integration it used, drawn in place of the plug (a line that is a subagent, a computer step or a file is not one).
  const brand = createMemo(() => (isAction() && !props.agent && !step() && !parts() ? integrationIconOf(props.item) : null));
  const mark = () => (
    <span class="alc" aria-hidden="true">
      <Show when={isAction()}>
        <Switch fallback={<Ic i={props.agent ? "i-fork" : step() ? "i-laptop" : parts() ? fileKindIcon(parts()!.file, parts()!.kind) : categoryIcon(effectiveCategory(props.item))} />}>
          <Match when={running()}>
            <span class="run mv">
              <i />
            </span>
          </Match>
          <Match when={bad() && !toldWhy()}>
            <Ic i="i-fault" class="ic flt" />
          </Match>
          <Match when={brand()}>{(def) => <IconGlyph def={def()} class="int-ic" />}</Match>
        </Switch>
      </Show>
    </span>
  );
  return (
    <li class={props.agent ? "al sa" : step() ? "al cua-al" : "al"} data-open={open() ? "" : undefined} data-na={drawnNative() ? "" : undefined} data-state={isAction() ? props.item.state || undefined : undefined}>
      <Show
        when={parts()}
        fallback={
          <button type="button" class="alh" data-as={bad() || (props.agent && props.agent.steps > 0) ? "" : undefined} aria-expanded={open() ? "true" : "false"} aria-controls={id} onClick={toggle}>
            {mark()}
            <span class="ax">
              <span class={open() ? "alt" : "alt one"}>
                <Show
                  when={!isAction()}
                  fallback={
                    <Show when={props.agent} fallback={saidLabel(props.item)}>
                      {(a) => (
                        <>
                          <b>{a().task || t("thread.pane.subagent")}</b>
                          <Show when={a().last && (running() || !open())}>
                            {" "}
                            <span class="sal">{saidStep(a().last, running() ? "running" : "done")}</span>
                          </Show>
                        </>
                      )}
                    </Show>
                  }
                >
                  {/* A reasoning summary opens with its subject in bold: that is the line; its asterisks never show. */}
                  <Show when={thought().title} fallback={<><b>{t("thread.pane.thought")}</b> <Inline text={open() ? "" : firstLine(thought().rest)} /></>}>
                    {(t) => (
                      <>
                        <b>{t()}</b>
                        <Show when={!open() && thought().rest}>
                          {" "}
                          <Inline text={firstLine(thought().rest)} />
                        </Show>
                      </>
                    )}
                  </Show>
                </Show>
              </span>
              <Show when={!open() && chip()}>{(c) => <LineChip chip={c()} />}</Show>
            </span>
            <Show when={bad()} fallback={<Show when={props.agent && props.agent.steps > 0}>{<span class="as num">{stepsSaid(props.agent!)}</span>}</Show>}>
              <span class="as st bad">{t("thread.pane.failed")}</span>
            </Show>
            {/* Quiet until hovered, focused or opened; out of the button's name (the opened detail says it in words). */}
            <Span from={props.item.at} to={props.item.end} running={running()} class="alts" hidden />
          </button>
        }
      >
        {(p) => (
          // One row, two presses and no button in a button: the verb's button is stretched over the whole row (its
          // ::after), so a press anywhere but the file chip opens the line; the chip, raised over it, opens the file.
          // A press that reaches the row itself (not the chip) opens the line too.
          <div class="alh alh-file" onClick={(e) => !(e.target as Element | null)?.closest?.(".alf") && toggle()}>
            <span class="ax">
              <span class={open() ? "alt" : "alt one"}>
                <button type="button" class="alh-t" aria-expanded={open() ? "true" : "false"} aria-controls={id} aria-label={saidLabel(props.item)}>
                  {mark()}
                  <span class="alv">{saidVerb(p().verb).verb}</span>
                </button>{" "}
                <FileChip file={p().file} onOpen={openFile} />
                {saidVerb(p().verb).after}
                <Show when={!open() && chip()}>{(c) => <LineChip chip={c()} />}</Show>
              </span>
            </span>
            <Span from={props.item.at} to={props.item.end} running={running()} class="alts" hidden />
          </div>
        )}
      </Show>
      <Show when={isAction() && !props.agent && !step()}>
        <Made thread={props.thread} item={props.item} />
      </Show>
      <Show when={open() && !isAction() && thought().rest}>
        <div class="ald alth" id={id}>
          <Words text={thought().rest} />
        </div>
      </Show>
      <Show when={open() && isAction()}>
        <Show
          when={step()}
          fallback={
            <Show when={native()} fallback={<ActionBody item={props.item} detail={detail()} failed={failed()} agent={props.agent} id={id} thread={props.thread} parts={parts()} messageable={props.messageable} />}>
              {(v) => <ActionView id={id} view={v()} said={shownLabel(props.item)} output={str(detail()?.output)} when={took() ? spanTitle(props.item.at, props.item.end, running(), now()) : ""} failed={bad()} reason={failReason(detail())} files={native()?.subject ? undefined : <ActionFiles thread={props.thread} input={detail()?.input} parts={parts()} own={native()?.file} messageable={props.messageable !== false} />} onOpenFile={openNamed} />}
            </Show>
          }
        >
          {(s) => <CuaStepBody item={props.item as CuaItem} id={id} step={s()} />}
        </Show>
      </Show>
      {/* Under what the line opens, never between the two: a press on the line shows its detail right there, not past a
          picture (off a phone's screen). */}
      <Show when={isAction() && !props.agent && !step()}>
        <LinePictures thread={props.thread} item={props.item} messageable={props.messageable} />
      </Show>
    </li>
  );
}

/**
 * A run of a turn's work, folded to its one line whenever the thread is opened, while the turn runs and after: the
 * line keeps up as the run grows. Its line never says a failure, folded or opened: that is each failed action's own,
 * seen once the run is opened. The reader opens it; opened, it stays open as lines stream in and after the turn ends,
 * until they fold it again or leave the thread. Whether it is open is the pane's (`open`, `onToggle`), so a run drawn
 * again after it was scrolled out of the virtual list keeps it.
 * `end`: the line the live strip draws while it is still being written, left out here so it is drawn once.
 */
function Work(props: { block: Extract<Block, { kind: "work" }>; thread: string; live: boolean; end: string | null; open: boolean; onToggle: () => void; messageable?: boolean }): JSX.Element {
  const listId = () => `wl-${props.thread}-${props.block.key}`;
  // What it did in a line, and how it splits: the lines worth showing, and the harness's own plumbing.
  const s = createMemo(() => summarizeWork(props.block.items));
  const shown = createMemo(() => s().visible.filter((i) => i.key !== props.end));
  const internal = () => s().internal;
  // Plumbing alone: the run's own fold says "N internal steps" and opens to them, never a second fold inside.
  const onlyInternal = () => s().visible.length === 0 && internal().length > 0;
  // One action and nothing else: drawn as its own line, with no fold around it ("Ran 1 action" said nothing).
  const single = () => s().visible.length === 1 && s().visible[0]!.kind === "action" && internal().length === 0;
  const listed = () => (onlyInternal() ? internal() : shown());
  // A lone line the reader opened stays open when the run grows into a fold: the fold opens with it (`carry`), and
  // the list and its keyed lines stay mounted throughout, so the line keeps its drawer. Folding it again lets it go.
  const [carry, setCarry] = createSignal(false);
  const open = () => props.open || carry();
  const toggle = () => {
    if (carry()) {
      setCarry(false);
      if (props.open) props.onToggle();
      return;
    }
    props.onToggle();
  };
  const [intOpen, setIntOpen] = createSignal(false);
  const intId = () => `wli-${props.thread}-${props.block.key}`;
  // Opened to lines that draw a mark of their own (an action's, the internal steps' fold; a thought draws none): the
  // turn's row stands under their column (message-actions.css).
  const marks = () => !single() && open() && listed().length > 0 && (listed().some((x) => x.kind === "action") || (!onlyInternal() && internal().length > 0));
  return (
    // A live run whose one line is the live strip's has nothing of its own yet: no fold that opens nothing.
    <Show when={!(props.live && listed().length === 0)}>
      <div class={single() ? "btw btw-one" : "btw"} data-work={props.block.key} data-marks={marks() ? "" : undefined} data-internal={onlyInternal() ? "" : undefined}>
        <Show when={!single()}>
          <div class="wkh">
            <button type="button" class="fold wk num" aria-expanded={open() ? "true" : "false"} aria-controls={open() && listed().length > 0 ? listId() : undefined} onClick={toggle}>
              <Ic i="i-chev" class="ic s chv" />
              <span class="wkt">{s().line}</span>
            </button>
            <time class="rt num" datetime={isoDuration(props.block.to - props.block.from)} title={spanTitle(props.block.from, props.block.to, props.block.open && props.live, now())}>
              {dur(props.block.to - props.block.from)}
            </time>
          </div>
        </Show>
        <Show when={(single() || open()) && listed().length > 0}>
          <ul class={single() ? "wl wl-one" : "wl"} id={listId()}>
            {/* Keyed by the action's block (a thought by its own): the items are read afresh with every piece that
                streams in, an action's piece is replaced as it returns, and a line opened must stay open. */}
            <For each={listed()} keyed={(x) => x.key}>
              {(x) => (
                <Show when={!x().more} fallback={<MoreSteps item={x()} />}>
                  <WorkLine item={x()} thread={props.thread} messageable={props.messageable} onOpen={(o) => single() && setCarry(o)} />
                </Show>
              )}
            </For>
            {/* The harness's own plumbing, tucked at the foot of the run, folded until asked for. */}
            <Show when={!single() && !onlyInternal() && internal().length > 0}>
              <li class="al al-int" data-open={intOpen() ? "" : undefined}>
                <button type="button" class="alh" aria-expanded={intOpen() ? "true" : "false"} aria-controls={intOpen() ? intId() : undefined} onClick={() => setIntOpen(!intOpen())}>
                  <span class="alc" aria-hidden="true">
                    <Ic i="i-chev" class="ic s chv" />
                  </span>
                  <span class="ax">
                    <span class="alt one">{internalStepsWords(internal().length)}</span>
                  </span>
                </button>
                <Show when={intOpen()}>
                  <ul class="wl wl-int" id={intId()}>
                    <For each={internal()} keyed={(x) => x.key}>
                      {(x) => <WorkLine item={x()} thread={props.thread} messageable={props.messageable} />}
                    </For>
                  </ul>
                </Show>
              </li>
            </Show>
          </ul>
        </Show>
      </div>
    </Show>
  );
}

/**
 * A subagent of the harness's own: its work card (SubagentCard), live from its start, never folded away, with the
 * subagents it started, in its turn's harness's mark. "Open thread" opens its run as a thread at `…/in/<run>` (T8;
 * `onInspect`, by the block's key and the run in its tree). What the reader opened in its tree is the pane's (`folds`).
 */
/** A sub-agent card's Open (or a nested row's): its block, and the run in its tree (null: the card's own). */
type Inspecting = { key: string; target: string | null };

function Subagent(props: { block: Extract<Block, { kind: "agent" }>; thread: string; harness: string | null; folds: Folds; onInspect: (open: Inspecting) => void; running: boolean }): JSX.Element {
  return (
    <HarnessSubagentCard
      run={props.block.run}
      item={props.block.item}
      harness={props.harness}
      onOpen={(target) => props.onInspect({ key: props.block.key, target })}
      folds={props.folds}
      scope={props.block.key}
      mode={subagentMode(props.block.item, props.block.run, props.running, props.block.background)}
    />
  );
}

/** An ask of this thread, off the list of open ones, whose card stays where it is. */
function staysDrawn(id: string): boolean {
  const r = the().row("ask", id);
  // Its last answer can take it off the list of open asks a moment before its own row says so: a card that may still take
  // a part answered late (a secret its answer unlocked) stays for that moment too, and then decides for itself.
  return isDismissed(id) || (!!r && mayAnswerLate(r));
}

/**
 * An ask a member dismissed (or is dismissing) while its thread is open: its card stays and repaints as dismissed. The
 * copy lets a withdrawn ask go; its row, still read, or the dismissal on its way says which.
 */
function isDismissed(id: string): boolean {
  const r = the().row("ask", id);
  return isDismissingAsk(id) || !r || str(r.state) === "withdrawn";
}

/** A question for the member, in the flow: the ask card (`asks/AskCard.tsx`) on the one shell, with its mode word. */
function AskInThread(props: { id: string; parent: Row | null | undefined; running: boolean }): JSX.Element {
  const ask = useRow("ask", () => props.id);
  // Its last title: the copy lets an answered ask go while its card still takes a part answered late (`AskCard`).
  const title = createMemo((was: string = "") => str(ask()?.title) || was);
  return (
    <MindCard kind="ask" mode={askMode(ask(), props.parent, props.running)} label={title() ? t("thread.pane.askedYou", { title: title() }) : t("thread.pane.askedYouAlone")} scope={`ask:${props.id}`} class="mc-ask">
      <AskCard id={props.id} inThread />
    </MindCard>
  );
}

/**
 * A second opinion, on the shell: "Second opinion: {question}", its mode, and the card as it is (`ConsultCard`). While
 * it runs, waited on or in the background, its foot has Pause (its session kept for a follow-up) and Stop.
 */
function Consult(props: { block: ConsultBlock; running: boolean; modelName?: string; renderAnswer?: (text: string) => JSX.Element }): JSX.Element {
  // Made once and put in the foot only while it runs, so a press's rest is never lost to a redraw.
  const controls = <ConsultControls block={props.block} modelName={props.modelName} send={send} onRefused={(words) => toast({ text: words, icon: "i-warn" })} />;
  return (
    <MindCard kind="consult" mode={consultMode(props.block, props.running)} label={t("thread.pane.secondOpinion", { question: props.block.question })} scope={props.block.key} actions={props.block.state === "running" ? controls : undefined}>
      <ConsultCard block={props.block} modelName={props.modelName} renderAnswer={props.renderAnswer} inMindCard />
    </MindCard>
  );
}

/**
 * A question between threads, on the shell: "Asked {thread}", or "{thread} asked" (never its words). Its question
 * and answer drawn as the turn's words are, as a second opinion's answer is.
 */
function PeerAsk(props: {
  block: PeerAskBlock;
  parent: Row | null | undefined;
  running: boolean;
  renderQuestion?: (text: string) => JSX.Element;
  renderAnswer?: (text: string) => JSX.Element;
}): JSX.Element {
  const peer = useRow("thread", () => props.block.peerThread || null);
  const name = () => peerTitle(peer(), props.block.peerLabel, t("thread.pane.anotherThread"));
  // Who asked whom, never the question's own words: its code and ids would reach a screen reader as backticks and raw ids.
  const label = () => t(props.block.direction === "incoming" ? "thread.pane.peerAsked" : "thread.pane.askedPeer", { name: name() });
  return (
    <MindCard kind="peer" mode={peerMode(props.block, props.parent, props.running)} label={label()} scope={props.block.key}>
      <PeerAskCard block={props.block} renderQuestion={props.renderQuestion} renderAnswer={props.renderAnswer} />
    </MindCard>
  );
}

/** A late reply to a question between threads: a card of its own, "Late reply", its answer drawn as the turn's words are. */
function PeerAnswer(props: { block: PeerAnswerBlock; renderAnswer?: (text: string) => JSX.Element }): JSX.Element {
  const peer = useRow("thread", () => props.block.peerThread || null);
  return (
    <MindCard kind="peer" mode={null} label={t("thread.pane.lateReply", { name: peerTitle(peer(), props.block.peerLabel, t("thread.pane.anotherThread")) })} scope={props.block.key}>
      <PeerAnswerCard block={props.block} renderAnswer={props.renderAnswer} />
    </MindCard>
  );
}


/**
 * Each turn says the harness and model it ran on, as its start was written (the hub writes them into every start). A
 * turn written before that names none: it ran on what the turn before it ran on, as far as is known; only a thread
 * whose turns name nothing at all falls back to the thread's model now (`AgentTurn`).
 */
function withOwnModels(turns: Turn[]): Turn[] {
  let harness: string | null = null;
  let model: string | null = null;
  for (const t of turns) {
    if (t.kind !== "ag") continue;
    if (t.harness) harness = t.harness;
    else if (harness) t.harness = harness;
    if (t.model) model = t.model;
    else if (model) t.model = model;
  }
  return turns;
}

/**
 * Where the thread's session began again in place: a quiet rule across the thread, its label at the centre (`Context
 * cleared`, `Session rotated`). On hover or focus (a tap, where nothing hovers) the time it began takes the label's
 * place, as a turn's header does; the full date is its title. Nothing to press: a context is cleared by the agent or
 * its routine, never from here.
 */
function SessionDivider(props: { turn: Extract<Turn, { kind: "divider" }> }): JSX.Element {
  const label = () => dividerSaid(props.turn.label);
  const at = () => props.turn.at;
  return (
    // The rule is the separator, never focused; the time beside it, outside that role (a separator's children are
    // presentational), is the tab stop and says the label and the full time once, its drawn words hidden from a reader.
    <div class="tdiv" data-k={props.turn.key}>
      <span class="tdiv-r" role="separator" aria-label={label()} />
      <time
        class="tdiv-l num"
        tabindex="0"
        datetime={at() > 0 ? isoTime(at()) : undefined}
        aria-label={at() > 0 ? pair(label(), fullTime(at())) : label()}
        title={at() > 0 ? `${label()} · ${fullTime(at())}` : label()}
      >
        <span class="tdiv-a" aria-hidden="true">{label()}</span>
        <Show when={at() > 0}>
          <span class="tdiv-c" aria-hidden="true">{clock(at(), now())}</span>
        </Show>
      </time>
      <span class="tdiv-r" aria-hidden="true" />
    </div>
  );
}

/** Where the member had read to: a hairline, "New" and how much, under it what came since. */
function FreshSeam(props: { turn: Extract<Turn, { kind: "fresh" }> }): JSX.Element {
  const replies = () => (props.turn.count === 1 ? t("thread.pane.replies.one") : t("thread.pane.replies.many", { n: String(props.turn.count) }));
  return (
    <div class="fsh num" data-k={props.turn.key} role="separator" aria-label={t("thread.pane.newSince", { when: dayClock(props.turn.at, now()), replies: replies() })}>
      <b aria-hidden="true">{t("thread.pane.new")}</b>
      <span aria-hidden="true">{replies()}</span>
      <span class="fsh-r" aria-hidden="true" />
      <time datetime={isoTime(props.turn.at)} title={fullTime(props.turn.at)} aria-hidden="true">
        {t("thread.pane.since", { when: dayClock(props.turn.at, now()) })}
      </time>
    </div>
  );
}

/** A block the turn's `Match` already told is words. */
const textOf = (b: { kind: string }): Extract<Block, { kind: "text" }> => b as Extract<Block, { kind: "text" }>;

/** What a turn's line of counts is opened by, among the pane's open runs. */
const receiptKeyOf = (turn: string) => `rcp:${turn}`;

/** No block of a turn rests folded. */
const NONE_RESTING: ReadonlySet<string> = new Set();

function AgentTurn(props: {
  turn: Extract<Turn, { kind: "ag" }>;
  name: string;
  thread: string;
  harness: string | null;
  model: string | null;
  messageable: boolean;
  tagged: Set<string>;
  workOpen: (key: string) => boolean;
  onToggleWork: (key: string) => void;
  onInspect: (open: Inspecting) => void;
  tellFailure: (ended: number | null) => boolean;
  /** The thread's row, and whether a turn of it runs now: what each card's mode is read from (T3). */
  row: Row | null | undefined;
  /** A Home thread of the workspace's assistant (no project, no role): its turns wear the assistant's picture where one is set. */
  assistant?: boolean;
  running: boolean;
  waitingByAction: boolean;
  /** Opens a tool call's output (the job sheet), from its background line. */
  onJob: (job: string, from: HTMLElement) => void;
  /** Where Fork from here cuts the thread at a piece, when it may be forked; none where it may not. */
  forkAt: ((upto: number) => ForkAt) | null;
  /** The access request a call of `integration_request_access` made, by the call's block (Integrations 8.2). */
  requestAt: (key: string) => string | undefined;
  /** The files this turn made or last changed, drawn after its blocks (deliverablePlacement.ts), and the pane's width. */
  deliverables?: readonly PlacedDeliverable[];
  host?: () => number;
  /** The member reads answers only: a finished turn's work rests folded to one line of counts. */
  answers: boolean;
  /** The thread's newest turn: only its failure is still to be put right. */
  last: boolean;
}): JSX.Element {
  // Its row of actions shows while the pointer or the focus is on the turn (turnOver.ts).
  let turnEl: HTMLElement | undefined;
  onCleanup(() => leaveOver(turnEl));
  const m = useModel();
  // The cards' folds (a subagent's Details, a nested list's) are kept with the pane's open runs, by block key.
  const folds: Folds = { isOpen: (key) => props.workOpen(key), toggle: (key) => props.onToggleWork(key) };
  // A turn on a model the message before it tagged: the guest's key (its harness and model). A turn that ran on
  // the thread's model of its day, before the member switched, is the thread's own: its own model's mark and name.
  const guest = () => {
    const h = props.turn.harness ?? props.harness;
    const mo = props.turn.model;
    if (!mo || !props.tagged.size) return null;
    const words = modelWords(mo, m.models());
    const isTagged = props.tagged.has(mo.toLowerCase()) || props.tagged.has(words.toLowerCase());
    const other = mo !== props.model;
    return isTagged && other ? normalizeRole(`${str(h)}-${words}`) || null : null;
  };
  const end = createMemo(() => liveEnd(props.turn));
  const failure = createMemo(() => turnFailure(props.turn));
  // A finished reply's own row: Copy its words, Fork from where its turn ended.
  const words = createMemo(() => (props.turn.live ? "" : replyWords(props.turn)));
  // The one text block its row can come straight after (thread-tools.css asks which only of this one).
  const lastText = createMemo(() => props.turn.blocks.filter((b) => b.kind === "text").at(-1)?.key);
  const forkHere = createMemo(() => {
    const upto = replyForkPoint(props.turn);
    return upto && props.forkAt ? props.forkAt(upto) : null;
  });
  // Said on the turn too (`data-tl`): one that ends in work leaves its row room under the fold (message-actions.css).
  const hasRow = createMemo(() => !props.turn.live && !failure() && (words().length > 0 || forkHere() !== null));
  const laid = createMemo(() => layCrews(props.turn.blocks));
  // Answers only: a finished turn that said something has its work folded to one line of counts, opened by a press for
  // that turn. A turn at work, one that failed, or one of work alone is drawn whole, and so is what of a finished one
  // still runs, waits or failed (`restsFolded`): it stays in its place, out of the counts.
  const foldsWork = createMemo(() => props.answers && !props.turn.live && !failure() && words().length > 0);
  const helperRows = useRowsOf("thread", () => (foldsWork() ? props.turn.blocks.flatMap((b) => (b.kind === "helper" ? [b.thread] : [])) : []));
  const resting = createMemo<ReadonlySet<string>>(() => {
    if (!foldsWork()) return NONE_RESTING;
    const rows = new Map(helperRows().map((r) => [str(r.id), r] as const));
    const helper = (h: HelperBlock) => cardStateOf(rows.get(h.thread), h.state);
    return new Set(laid().flatMap((b) => (restsFolded(b, { helper, agent: (a) => runStateOf(a.run, a.item) }) ? [b.key] : [])));
  });
  const receipt = createMemo(() => receiptOf(laid().filter((b) => resting().has(b.key)), (items) => summarizeWork(items).visible.filter((i) => i.kind === "action").length));
  const receiptKey = () => receiptKeyOf(props.turn.key);
  const receiptOpen = () => props.workOpen(receiptKey());
  const drawn = createMemo(() => (receipt().length > 0 && !receiptOpen() ? laid().filter((b) => !resting().has(b.key)) : laid()));
  return (
    <article class="ag" data-k={props.turn.key} data-tl={hasRow() ? "" : undefined} ref={(el: HTMLElement) => watchOver((turnEl = el))}>
      <h3 class={guest() ? "hd hd-g" : "hd"}>
        <Show
          when={guest()}
          fallback={
            // A Home thread's own turns are the assistant's: its picture where one is set, else the harness's mark.
            props.assistant ? <AssistantAvatar size={28} fallback={<Pg harness={props.turn.harness ?? props.harness} />} /> : <Pg harness={props.turn.harness ?? props.harness} />
          }
        >
          {/* Another model tagged into the thread: its own pal, small and in the turn's header, never following. */}
          <span class="hd-pal" aria-hidden="true">
            <StaticAvatar role="model" handle={guest() ?? undefined} harness={props.turn.harness ?? props.harness} size={28} facing="right" edge />
          </span>
        </Show>
        {props.name} <span class="role">{modelWords(props.turn.model ?? props.model, m.models())}</span>
        {/* How long ago; on hover or focus (a tap, where nothing hovers) the exact time it ended, in the same place. */}
        <time class="rt num ts hdt" tabindex="0" datetime={isoTime(props.turn.end)} title={fullTime(props.turn.end)}>
          <span class="hdt-a" aria-hidden="true">
            {agoSaid(props.turn.end)}
          </span>
          <span class="hdt-c">{clock(props.turn.end, now())}</span>
        </time>
        {/* Only a turn with words to read: one of cards or work alone (a question to a resting thread) has none. */}
        <Show when={!props.turn.live && spoken(props.turn).trim().length > 0}>
          <PlayAloud text={() => spoken(props.turn)} thread={props.thread} />
        </Show>
      </h3>
      <Show when={receipt().length > 0}>
        <div class="btw rcp" data-work={receiptKey()}>
          <div class="wkh">
            <button type="button" class="fold wk num" aria-expanded={receiptOpen() ? "true" : "false"} aria-label={t(receiptOpen() ? "thread.pane.hideWork" : "thread.pane.showWork", { what: receipt().reduce(pair) })} onClick={() => props.onToggleWork(receiptKey())}>
              <Ic i="i-chev" class="ic s chv" />
              <span class="wkt rcp-t">
                <For each={receipt()}>{(w) => <span>{w}</span>}</For>
              </span>
            </button>
          </div>
        </div>
      </Show>
      <For each={drawn()} keyed={(b) => b.key}>
        {(b) => (
          <Switch>
            <Match when={b().kind === "text"}>
              {/* One box for the words and their time: the time sits in the gap under it, never a row of the turn's own. */}
              <div class="txb" data-b={b().key} data-said={textOf(b()).open ? undefined : ""} data-last-said={!props.turn.live && b().key === lastText() ? "" : undefined}>
                <Reply text={textOf(b()).text} live={props.turn.live && textOf(b()).open} id={`${props.turn.key}-${b().key}`} thread={props.thread} messageable={props.messageable} />
                {/* Every finished run of words says when it was said, quiet until hovered: the turn's last and only
                    words too, whose header may be scrolled away. Words still being written wait until they end. */}
                <Show when={!textOf(b()).open}>
                  <Stamp at={knownAt(textOf(b()).at) ? textOf(b()).at : props.turn.end} class="txs" />
                </Show>
              </div>
            </Match>
            {/* Every run of work stays drawn while the turn runs, its last one too: the live strip draws only the line
                still being written, never the run (liveEnd). */}
            <Match when={b().kind === "work"}>
              <Work
                block={b() as Extract<Block, { kind: "work" }>}
                thread={props.thread}
                live={props.turn.live}
                end={end()?.block === b().key ? end()!.item : null}
                open={props.workOpen(b().key)}
                onToggle={() => props.onToggleWork(b().key)}
                messageable={props.messageable}
              />
            </Match>
            <Match when={b().kind === "agent"}>
              <Subagent block={b() as Extract<Block, { kind: "agent" }>} thread={props.thread} harness={props.turn.harness ?? props.harness} folds={folds} onInspect={props.onInspect} running={props.running} />
            </Match>
            {/* The helpers it started one after another: one card, a row each (CrewCard.tsx). */}
            <Match when={b().kind === "crew"}>
              <CrewCard members={(b() as CrewBlock).members} folds={folds} parent={props.row} waitingByAction={props.waitingByAction} />
            </Match>
            <Match when={b().kind === "ask"}>
              <AskInThread id={(b() as Extract<Block, { kind: "ask" }>).ask} parent={props.row} running={props.running} />
            </Match>
            {/* A second opinion and a question between threads, on the MindCard shell. */}
            <Match when={b().kind === "consult"}>
              {/* The model named as the workspace lists it, its answer drawn as the turn's words are. */}
              <Consult
                block={b() as Extract<Block, { kind: "consult" }>}
                running={props.running}
                modelName={listedModel((b() as ConsultBlock).model, m.models())}
                renderAnswer={(text) => <Reply text={text} live={false} id={untrack(() => `${props.turn.key}-${b().key}`)} thread={props.thread} messageable={props.messageable} />}
              />
            </Match>
            {/* Its question and answer drawn as the turn's words are: code as code, ids as live chips. */}
            <Match when={b().kind === "peer_ask"}>
              <PeerAsk
                block={b() as Extract<Block, { kind: "peer_ask" }>}
                parent={props.row}
                running={props.running}
                renderQuestion={(text) => <Reply text={text} live={false} id={untrack(() => `${props.turn.key}-${b().key}-q`)} thread={props.thread} messageable={props.messageable} />}
                renderAnswer={(text) => <Reply text={text} live={false} id={untrack(() => `${props.turn.key}-${b().key}-a`)} thread={props.thread} messageable={props.messageable} />}
              />
            </Match>
            <Match when={b().kind === "peer_answer"}>
              <PeerAnswer
                block={b() as Extract<Block, { kind: "peer_answer" }>}
                renderAnswer={(text) => <Reply text={text} live={false} id={untrack(() => `${props.turn.key}-${b().key}-a`)} thread={props.thread} messageable={props.messageable} />}
              />
            </Match>
            <Match when={b().kind === "background"}>
              <BackgroundLine block={b() as Extract<Block, { kind: "background" }>} onOpen={props.onJob} />
            </Match>
            <Match when={b().kind === "discussion"}>
              <DiscussionLine block={b() as Extract<Block, { kind: "discussion" }>} />
            </Match>
            <Match when={b().kind === "changes"}>
              <Changes summary={(b() as Extract<Block, { kind: "changes" }>).summary} point={(b() as Extract<Block, { kind: "changes" }>).point} thread={props.thread} messageable={props.messageable} />
            </Match>
            <Match when={b().kind === "note"}>
              <p class="tnote" role="note">{(b() as Extract<Block, { kind: "note" }>).text}</p>
            </Match>
            <Match when={b().kind === "compaction"}>
              <CompactionRow block={b() as Extract<Block, { kind: "compaction" }>} />
            </Match>
            {/* An integration an agent suggests, and a request for one its place cannot use (Integrations 8.1, 8.2). */}
            <Match when={b().kind === "integration_suggest"}>
              <ThreadSuggestCard block={b() as Extract<Block, { kind: "integration_suggest" }>} thread={props.thread} row={props.row} />
            </Match>
            <Match when={b().kind === "integration_request" && props.requestAt(b().key)}>
              {(id) => <AccessRequestCard id={id()} />}
            </Match>
          </Switch>
        )}
      </For>
      {/* The files the turn made or changed, as living cards where it made them (DELIVERABLES_UNIFIED_SPEC 9.1, 11.1). */}
      <TurnDeliverables thread={props.thread} placed={props.deliverables} host={props.host} />
      {/* Why the turn failed, after whatever it said first: the line, then its error as it came behind Details. */}
      <Show when={failure()}>
        {(f) => {
          // Told at once only when it failed while the reader had the thread open, and only once (failureNews.ts):
          // asked as the notice is drawn, so a turn that began and failed in one push is told too.
          // Said by the app's announcer, never by an alert here: the notice holds a control (Error details), and a control
          // in a live region is never made inert behind a modal, nor is the pane that holds it.
          const told = untrack(() => props.tellFailure(props.turn.ended));
          if (told) untrack(() => announce([f().head, f().reason].filter(Boolean).reduce((head, reason) => (head ? t("thread.pane.faultSaid", { head, reason }) : reason), ""), { urgent: true }));
          return (
            <div class="tfail" data-told={told ? "" : undefined}>
              <Ic i="i-fault" class="ic s" />
              <div class="tfail-b">
                <b>{f().head}</b>
                <Show when={f().reason}>
                  <p>{f().reason}</p>
                </Show>
                <Show when={f().detail}>
                  <details class="tfail-d">
                    {/* Named by what failed, so several failed turns' disclosures are told apart by ear. */}
                    <summary aria-label={t("thread.pane.errorDetailsOf", { what: f().reason || f().head })}>{t("thread.pane.errorDetails")}</summary>
                    <pre class="tfail-o">{f().detail}</pre>
                  </details>
                </Show>
                {/* A thread with no composer has no card over it: the way out is here. */}
                <Show when={!props.messageable && props.last && f().verification && hasFeature("antigravity_verification")}>
                  <VerifyHere thread={props.thread} />
                </Show>
              </div>
            </div>
          );
        }}
      </Show>
      <Show when={hasRow()}>
        <ReplyActions words={words} fork={forkHere()} />
      </Show>
    </article>
  );
}

/** What Play reads of a turn: its words, without the blocks the app draws. */
function spoken(turn: Extract<Turn, { kind: "ag" }>): string {
  return turn.blocks
    .filter((b): b is Extract<Block, { kind: "text" }> => b.kind === "text")
    .map((b) => b.text)
    .join("\n\n");
}

/**
 * The live end of a running turn: the thought as it arrives, and the action that runs, with Stop. `stop`: the
 * thread has no composer (a task, a helper, a routine's run), so its Stop is here while it thinks or writes too.
 * `stopping`: Stop was pressed on this turn and its interrupt is on the way: "Stopping" where it said "Thinking", or on
 * a Stop that stands alone, and every Stop rests.
 */
/** What the live end says while a turn's cloud sandbox is made ready (`Thread.sandbox_status`), before it streams. */
export { SANDBOX_WORDS } from "./sandboxStatus";

/** The id for a quiet row's words, opened under it: safe for a queued row's key too (`qy-told:01HUB`). */
const sysBodyId = (thread: string, key: string) => `sy-${idPart(thread)}-${idPart(key)}`;

/** Whether a message has anything to open: words, or files. One with neither is a row that does not open. */
const hasBody = (turn: { text: string; files?: SentFile[] }) => turn.text.trim().length > 0 || (turn.files?.length ?? 0) > 0;

/**
 * A queued inline row's own way off the queue (`onRemove`): a quiet button beside its line, never inside its fold. `all`:
 * how many messages go with it, on a row that holds several agents'.
 */
function RemoveQueued(props: { onRemove?: () => void; all?: number }): JSX.Element {
  const said = () => (props.all ? t("thread.pane.removeAllFromQueue", { n: props.all }) : t("thread.pane.removeFromQueue"));
  return (
    <Show when={!!props.onRemove}>
      <button
        type="button"
        class="ib sys-go"
        aria-label={said()}
        title={said()}
        onClick={(e) => {
          e.stopPropagation();
          props.onRemove?.();
        }}
      >
        <Ic i="i-x" class="ic s" />
      </button>
    </Show>
  );
}

/**
 * A message the hub or the record wrote to the thread (a check-in, an answer to an ask, a wake, a turn taken up again),
 * or one the thread sent itself ("Sent by this thread"): a quiet row inline where it came, folded to its one line, its
 * words, tags and files a tap away. Never the member's bubble, never edited.
 */
function SystemMessage(props: { turn: Extract<Turn, { kind: "sys" }>; thread: string; messageable: boolean; open: boolean; onToggle: () => void; onRemove?: () => void; queued?: boolean; waiting?: boolean; icon?: string }): JSX.Element {
  const body = () => sysBodyId(props.thread, props.turn.key);
  const opens = () => hasBody(props.turn);
  // The row's heading says the line (T5): "System message: Scheduled wake fired", or no more than "System message";
  // one still waiting for a later turn says so first ("Queued system message: …").
  const heading = () => sysHeading(props.turn.summary, props.waiting);
  return (
    <div class="sys act" data-k={props.queued ? undefined : props.turn.key} data-q={props.queued ? props.turn.key : undefined} data-q-wait={props.waiting ? "" : undefined} data-open={props.open && opens() ? "" : undefined}>
      <h3 class="sr">{heading()}</h3>
      <div class="sys-h">
        <Show
          when={opens()}
          fallback={
            <span class="sys-btn sys-still">
              <Ic i={props.icon ?? "i-pulse"} class="ic s act-i" />
              <span class="sys-sum">{systemSaid(props.turn.summary)}</span>
              <Stamp at={props.turn.at} class="sys-ts" />
            </span>
          }
        >
          <button type="button" class="fold sys-btn" aria-label={heading()} aria-describedby={`${body()}-at`} aria-expanded={props.open ? "true" : "false"} aria-controls={props.open ? body() : undefined} onClick={() => props.onToggle()}>
            <Ic i={props.icon ?? "i-pulse"} class="ic s act-i" />
            <span class="sys-sum">{systemSaid(props.turn.summary)}</span>
            <span class="sys-at" id={`${body()}-at`}>
              <Stamp at={props.turn.at} class="sys-ts" />
            </span>
          </button>
        </Show>
        <RemoveQueued onRemove={props.onRemove} />
        {/* The row ends on its chevron in the agent row's own slot, after the Remove, so the two line up (and it stays
            at the row's end where the time hides). */}
        <Show when={opens()}>
          <span class="act-c sys-chv" aria-hidden="true" onClick={() => props.onToggle()}>
            <Ic i="i-chev" class="ic s chv" />
          </span>
        </Show>
      </div>
      <Show when={props.open && opens()}>
        <div class="sys-body" id={body()}>
          {/* Its words as a message's are read (`Said`); its `pill-attached` block is chips under the words only where
              `thread.send_attached` wrote it (a Page's, a routine's, the hub's, this thread's own: `attached`, #44299 N6),
              anywhere else its words, drawn as written. Files after the words, as in another thread's row. */}
          <Said text={props.turn.text} mentions={props.turn.mentions} thread={props.thread} messageable={props.messageable} allowAttached={props.turn.attached === true} allowDictated={false} files={props.turn.files} filesLast />
        </div>
      </Show>
    </div>
  );
}

/**
 * Ids in a line taken out, its markdown marks too, and its spaces made one: what a folded row may show of a message's
 * words. An underscore is a mark only where it opens or closes words ("_this_"); inside one ("network_tag") it stays.
 */
const RAW_IDS = new RegExp(RAW_ID.source, "g");
const MD_UNDERSCORE = /(^|[^\p{L}\p{N}_])_+|_+(?=[^\p{L}\p{N}_]|$)/gu;
/**
 * An agent's message as its folded row reads it: its words, its block read off only where it may carry one
 * (`allowAttached`, `mayCarryAttached`: never an agent's plain `thread.send`, whose block is its words). An agent's
 * words carry no dictation signature (`mayCarryDictated`): one in them is read as written. A long paste is its name
 * where it may be a chip (`allowInline`, `mayCarryInline`), else its sender's words.
 */
const previewOf = (text: string, allowAttached = true, allowInline = true) => {
  const read = withoutCitations((allowAttached ? readAttached(text)?.words : undefined) ?? text);
  const words = allowInline ? pastesAsLabels(read) : read;
  return firstLine(words.replace(RAW_IDS, " ").replace(/[`*#>]+/g, " ").replace(MD_UNDERSCORE, "$1 ")).replace(/\s+/g, " ").trim();
};

/** An agent as a row names it, by its thread (`id`): that thread's title, else its role's name; `known` is "" for neither. */
function useAgentName(id: () => string | null) {
  const row = useRow("thread", id);
  const role = useRow("role", () => str(row()?.role) || null);
  const title = () => {
    const t = str(row()?.title).replace(/\s+/g, " ").trim();
    // Never an id: a title that is only one (a thread not named yet) reads as unnamed.
    return t && !RAW_ID.test(t) ? t : "";
  };
  const roleName = () => cap(str(role()?.name).trim());
  return { row, title, roleName, known: () => title() || roleName() };
}

/** The most agents a row that holds several's messages names. */
const NAMED = 3;

/**
 * Several agents' messages in one queued row, opened (`batchParts`): each under who sent it, a chip that opens that
 * thread, and when, the oldest first. What they tag or carry that no message's own words show comes once, after the last.
 */
function AgentParts(props: { parts: BatchPart[]; mentions: Row[]; files: SentFile[]; allowAttached: boolean; thread: string; messageable: boolean }): JSX.Element {
  // Each as `Said` reads it: its words apart from its block, the quotes in them left out.
  const read = createMemo(() =>
    props.parts.map((p) => {
      const block = props.allowAttached ? readAttached(p.text) : null;
      const words = readInterleavedCitations(block?.words ?? p.text)
        .flatMap((x) => (x.kind === "text" ? [x.text] : []))
        .join("\n\n");
      return { shown: hidePastes(words), files: new Set([...inlineIds(words), ...(block?.attachments ?? []).map((a) => a.id)]) };
    }),
  );
  const tags = (i: number) => props.mentions.filter((m) => !unshown(read()[i]?.shown ?? "", [m]).length);
  const moreTags = () => props.mentions.filter((m) => read().every((p) => unshown(p.shown, [m]).length > 0));
  const moreFiles = () => props.files.filter((f) => !read().some((p) => p.files.has(f.id)));
  return (
    <>
      <For each={props.parts}>
        {(p, i) => (
          <div class="sys-part">
            <div class="sys-part-h">
              <EntityChip kind="thread" id={p.thread} sure label={p.title || t("thread.pane.agent")} />
              <Stamp at={p.at} />
            </div>
            <Said text={p.text} mentions={tags(i())} thread={props.thread} messageable={props.messageable} allowAttached={props.allowAttached} allowDictated={false} />
          </div>
        )}
      </For>
      <Show when={moreTags().length > 0}>
        <p class="mnr">
          <For each={moreTags()}>{(m) => <Tag mention={m} />}</For>
        </p>
      </Show>
      <SentFiles files={moreFiles()} thread={props.thread} messageable={props.messageable} />
    </>
  );
}

/**
 * A message another agent's thread sent this one: a quiet row inline as the hub's own are, tagged as an agent's and
 * named by the thread it came from (its title, else its role's name; never its id), with its first line while folded.
 * Its words open under it; the thread it came from opens from its own button, which never folds the row, and which is
 * not drawn once that thread is known to be gone.
 *
 * A queued one that holds several agents' messages (`batch`) is no one agent's: "Agent messages", how many, and who
 * sent them in place of a first line. Opened, each message is under its own sender (`AgentParts`), whose thread opens
 * from there.
 */
function AgentMessage(props: { turn: Extract<Turn, { kind: "agent" }>; thread: string; messageable: boolean; open: boolean; onToggle: () => void; onRemove?: () => void; queued?: boolean; waiting?: boolean }): JSX.Element {
  const batch = () => props.turn.batch;
  const { row: sender, title, roleName, known } = useAgentName(() => (!batch() && props.turn.senderThread) || null);
  // Who a batch is from, the first to write first: the most a row names, then how many more.
  const first = Array.from({ length: NAMED }, (_, i) => useAgentName(() => batch()?.from[i] || null));
  const names = () => {
    const from = batch()?.from ?? [];
    const said = first.slice(0, from.length).map((agent) => agent.known() || t("thread.pane.agent"));
    return said.join(t("thread.pane.nameSep")) + (from.length > NAMED ? ` +${from.length - NAMED}` : "");
  };
  // The name leads (T5): its title, else its role, else "Agent".
  const name = () => (batch() ? t("thread.pane.agentMessages") : known() || t("thread.pane.agent"));
  // The tag after it: the role where the title is known and does not say it already; "Agent" where a name is known and
  // no role is told beside it; none where neither is known. How many a batch holds.
  const shownRole = () => {
    const several = batch();
    if (several) return String(several.messages);
    if (!known()) return "";
    if (title() && roleName() && !title().toLowerCase().includes(roleName().toLowerCase())) return roleName();
    return t("thread.pane.agent");
  };
  // One still waiting for a later turn says so first ("Queued agent message from …").
  const said = () => {
    const several = batch();
    if (several) return t(props.waiting ? "thread.pane.queuedAgentMessagesFrom" : "thread.pane.agentMessagesFrom", { n: several.messages, names: names() });
    const from = known();
    if (!from) return t(props.waiting ? "thread.pane.queuedAgentMessage" : "thread.pane.agentMessage");
    return t(props.waiting ? "thread.pane.queuedAgentMessageFrom" : "thread.pane.agentMessageFrom", { name: from });
  };
  // A peer's answer that came back as a message: its words alone, drawn as an agent's reply (never the framing the
  // agent is told, with the question's id); any other message an agent sent is drawn as it was.
  const peer = createMemo(() => parseQueuedPeerAnswer(props.turn.text));
  // Whether its block is the hub's (`mayCarryAttached`): an agent's plain `thread.send` (`attached: false`) carries none,
  // so a forged `pill-attached` in it is drawn, and previewed, as its words.
  const attachable = () => mayCarryAttached(props.turn);
  const preview = createMemo(() => previewOf(peer()?.body ?? props.turn.text, attachable(), mayCarryInline(props.turn)));
  // A batch's messages, each its sender's; kept while they read the same, so a quote opened in one stays opened.
  const parts = createMemo(
    () => {
      const several = batch();
      return several ? batchParts(props.turn.text, several.messages, several.from) : null;
    },
    { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );
  const line = () => (batch() ? names() : preview());
  const opens = () => hasBody(props.turn);
  const body = () => sysBodyId(props.thread, props.turn.key);
  // Its project once the row is in; before (or for a row this device cannot see) the one the reader is in.
  // A link in the thread: a jump across the app: Back returns to this thread (the sidebar's on a desktop, #38479).
  const openSender = () => goPlace({ project: sender() ? str(sender()!.project) || null : place().project, screen: { kind: "thread", id: props.turn.senderThread } }, { via: "jump" });
  const head = () => (
    <>
      <Ic i="i-users" class="ic s act-i" />
      <span class="sys-who">{name()}</span>
      <Show when={shownRole()}>
        <span class="sys-tag">{shownRole()}</span>
      </Show>
    </>
  );
  const go = () => (known() ? t("thread.pane.openNamed", { name: known() }) : t("thread.pane.openThread"));
  return (
    <div class="sys sys-ag act" data-k={props.queued ? undefined : props.turn.key} data-q={props.queued ? props.turn.key : undefined} data-q-wait={props.waiting ? "" : undefined} data-open={props.open && opens() ? "" : undefined}>
      <h3 class="sr">{said()}</h3>
      <div class="sys-h">
        <Show
          when={opens()}
          fallback={
            <span class="sys-btn sys-still">
              {head()}
              <Stamp at={props.turn.at} class="sys-ts" />
            </span>
          }
        >
          <button type="button" class="fold sys-btn" aria-label={said()} aria-describedby={`${body()}-at`} aria-expanded={props.open ? "true" : "false"} aria-controls={props.open ? body() : undefined} onClick={() => props.onToggle()}>
            {head()}
            <Show when={!props.open && line()}>
              <span class="sys-pv">{line()}</span>
            </Show>
            <span class="sys-at" id={`${body()}-at`}>
              <Stamp at={props.turn.at} class="sys-ts" />
            </span>
          </button>
        </Show>
        <Show when={!batch() && sender() !== null}>
          <button
            type="button"
            class="ib sys-go"
            aria-label={go()}
            title={go()}
            onClick={(e) => {
              e.stopPropagation();
              openSender();
            }}
          >
            <Ic i="i-go" class="ic s" />
          </button>
        </Show>
        <RemoveQueued onRemove={props.onRemove} all={batch()?.messages} />
        {/* The row ends on its chevron, the fold's own (a press on it folds the row as the line does). */}
        <Show when={opens()}>
          <span class="act-c sys-chv" aria-hidden="true" onClick={() => props.onToggle()}>
            <Ic i="i-chev" class="ic s chv" />
          </span>
        </Show>
      </div>
      <Show when={props.open && opens()}>
        <div class="sys-body" id={body()}>
          <Show
            when={parts()}
            fallback={
              <Show when={peer()} fallback={<Said text={props.turn.text} mentions={props.turn.mentions} thread={props.thread} messageable={props.messageable} allowAttached={attachable()} allowDictated={false} files={props.turn.files} filesLast />}>
                {(p) => (
                  <>
                    <Reply text={p().body} live={false} id={body()} thread={props.thread} messageable={props.messageable} />
                    <SentFiles files={props.turn.files ?? []} thread={props.thread} messageable={props.messageable} />
                  </>
                )}
              </Show>
            }
          >
            {(several) => <AgentParts parts={several()} mentions={props.turn.mentions} files={props.turn.files ?? []} allowAttached={attachable()} thread={props.thread} messageable={props.messageable} />}
          </Show>
        </div>
      </Show>
    </div>
  );
}

function Live(props: {
  thread: string;
  turn: Extract<Turn, { kind: "ag" }> | undefined;
  running: boolean;
  sandbox?: string;
  leaseWait?: LeaseWaitInfo | null;
  /** No turn runs yet: what the message just sent waits on (pending.ts). */
  sent?: PendingFeedback | null;
  /** A reply is on its way and nothing is said of it yet: the line keeps its room, blank. */
  hold?: boolean;
  stop?: boolean;
  stopping: boolean;
  onStop: () => void;
}): JSX.Element {
  // In the turn's own line, so nothing moves as it starts: the words alone change.
  const sent = () => (props.running ? null : (props.sent ?? null));
  const blank = () => !props.running && !sent();
  // The turn that runs: none while a message only waits for one, whatever the last one ended on.
  const turn = () => (props.running ? props.turn : undefined);
  // What the turn does now is its last block that says so (`lastActive`): a quiet line laid after it is passed over.
  const work = createMemo(() => {
    const t = turn();
    const last = t?.live ? lastActive(t) : undefined;
    return last?.kind === "work" ? last : undefined;
  });
  // Its last line worth showing: the harness's own plumbing is never the live end (it says Thinking, or the thought).
  const lastShown = () => {
    const items = work()?.items ?? [];
    for (let i = items.length - 1; i >= 0; i--) if (!isInternalAction(items[i])) return items[i];
    return undefined;
  };
  const thought = () => {
    const last = lastShown();
    return last?.kind === "thought" ? last.text.split("\n").filter(Boolean).slice(-2) : [];
  };
  // A steer held for the action in progress ended the part above it, and nothing came after it yet: what still runs
  // there is the live end, as it was before the steer was drawn.
  const above = createMemo(() => (props.running ? runningAbove(props.turn) : null));
  const action = () => {
    const last = lastShown();
    if (last?.kind === "action" && last.state === "running") return last;
    const held = above();
    return held?.kind === "action" ? held.item : undefined;
  };
  // A subagent at work is its own live line: no "Thinking" under it.
  const agentWorks = () => {
    const t = turn();
    const last = t?.live ? lastActive(t) : undefined;
    return (last?.kind === "agent" && last.item.state === "running") || above()?.kind === "agent";
  };
  // The hub holds it until its harness's account is leased (`Thread.lease_wait`), and nothing of the turn has come
  // yet: said in place of Thinking, with when it asks again, gone the moment the turn streams, is handed on or Stop is
  // pressed ("Stopping" wins).
  const leaseHeld = () => (props.running && !props.stopping && !work() && !action() && !agentWorks() ? (props.leaseWait ?? null) : null);
  // Its cloud sandbox is being made, woken or updated, and nothing of the turn has come yet: said calmly in place of
  // Thinking, gone the moment the turn streams or the hub says the sandbox is ready. A lease wait comes first.
  const readying = () => (props.running && !props.stopping && !work() && !action() && !agentWorks() && !leaseHeld() ? sandboxStatusLine(props.sandbox) : "");
  return (
    <Show when={props.running || !!sent() || !!props.hold}>
      <Show when={!leaseHeld()} fallback={<LeaseWait thread={props.thread} wait={leaseHeld()} stop={props.stop} stopping={props.stopping} onStop={props.onStop} />}>
        <div class="live in">
          {/* Stopped from the composer while a subagent works: "Stopping" over it, so the press shows here too. */}
          <Show when={!!sent() || thought().length > 0 || (!action() && (!agentWorks() || (props.stopping && !props.stop)))}>
            <p class="tk" data-sandbox={readying() ? props.sandbox : undefined} data-sent={sent()?.kind}>
              <Show when={readying()}>
                <Ic i={sandboxStatusIcon(props.sandbox)} class="ic s tk-i" />
              </Show>
              <span class="pls" role={readying() || sent() ? "status" : undefined}>
                <Show when={sent()} fallback={blank() ? "" : props.stopping ? t("thread.pane.stopping") : readying() || t("thread.pane.thinking")}>
                  {(s) => (
                    <>
                      <Show when={s().line}>
                        {(line) => <b>{line()}</b>}
                      </Show>
                      {s().line ? ` · ${s().text}` : s().text}
                    </>
                  )}
                </Show>
              </span>
              <Show when={props.stop && !action() && !sent() && !blank()}>
                <button type="button" class="btn" disabled={props.stopping} aria-busy={props.stopping ? "true" : undefined} onClick={() => props.onStop()}>
                  {t("thread.pane.stop")}
                </button>
              </Show>
            </p>
          </Show>
          {/* A thread with no composer has its Stop here alone: kept while its subagent works too. */}
          <Show when={props.stop && agentWorks() && !thought().length}>
            <p class="tk">
              <button type="button" class="btn" disabled={props.stopping} aria-busy={props.stopping ? "true" : undefined} onClick={() => props.onStop()}>
                {t(props.stopping ? "thread.pane.stopping" : "thread.pane.stop")}
              </button>
            </p>
          </Show>
          <Show when={thought().length > 0}>
            <p class="tkl">
              <For each={thought()}>
                {(line) => (
                  <span class="one">
                    <Inline text={line.replace(/^#{1,6}\s+/, "")} />
                  </span>
                )}
              </For>
            </p>
          </Show>
          <Show when={action()}>
            {(a) => (
              <div class="arun">
                <span class="run mv">
                  <i />
                </span>
                <span class="one">{saidLabel(a())}</span>
                <Span from={a().at} to={a().end} running class="aruns" />
                {/* Its Stop only where the thread has no composer: one with a composer stops from there, a single Stop
                    on screen; pressed there, "Stopping" says so here too, words and no second button. */}
                <Show
                  when={props.stop}
                  fallback={
                    <Show when={props.stopping}>
                      <span class="q" role="status">
                        {t("thread.pane.stopping")}
                      </span>
                    </Show>
                  }
                >
                  <button
                    type="button"
                    class="btn"
                    aria-label={t(props.stopping ? "thread.pane.stoppingNamed" : "thread.pane.stopNamed", { what: saidLabel(a()) })}
                    disabled={props.stopping}
                    aria-busy={props.stopping ? "true" : undefined}
                    onClick={() => props.onStop()}
                  >
                    {t(props.stopping ? "thread.pane.stopping" : "thread.pane.stop")}
                  </button>
                </Show>
              </div>
            )}
          </Show>
        </div>
      </Show>
    </Show>
  );
}

/** The thread's title as a field, in the title's place: its name selected; Enter or leaving it saves, Escape keeps it. */
function TitleRename(props: { id: string; title: string; discussion: boolean; onEnd: (id: string, how: RenameEnd) => void }): JSX.Element {
  const first = untrack(() => props.title);
  // The thread it was opened for, whatever is on screen by the time it ends.
  const id = untrack(() => props.id);
  let unbind: (() => void) | undefined;
  onCleanup(() => unbind?.());
  return (
    <input
      class="th-title-in"
      type="text"
      value={first}
      placeholder={t(props.discussion ? "thread.pane.newDiscussion" : "thread.pane.newThread")}
      aria-label={t(props.discussion ? "thread.pane.renameDiscussion" : "thread.pane.renameThread")}
      autocomplete="off"
      enterkeyhint="done"
      ref={(el: HTMLInputElement) => (unbind = bindRename(el, () => first, (how) => props.onEnd(id, how)))}
    />
  );
}

// ── A sub-agent's run, opened as a thread (UNIFIED_SPEC 7.2, "A run opened as a screen"; T8) ─────────────────────
// At `…/in/<run id>` the thread's own view draws the run: Back named "Back to" and what started it, its task as the
// title, "Asked by" first in the flow, what it ran as one work fold, what it started as cards, and its reply as the
// agent's text. A run is no thread record on the wire (`Action.subagent`), so it is fed from its action's detail, read
// again every 800 ms while it runs. It has no Stop and no composer until a command stops or steers one run (T10, A7),
// and no More (it would hold nothing). A run that failed reads "This turn failed." and why, with no "Try again". The
// inspector dialog this replaces is gone.

/** How often a run open as a thread reads its action's detail again while it runs (ms), as the inspector did. */
export const RUN_REFRESH_MS = 800;
/** The lines of a call's output shown before "Show all". */
const RUN_OUT_LINES = 16;

type AgentBlock = Extract<Block, { kind: "agent" }>;
interface RunAt {
  block: AgentBlock;
  harness: string | null;
  run: SubagentRun;
  /** The runs above it, the card's own first; empty for the card's own run. */
  path: SubagentRun[];
}

/** The address of a card's run (or one in its tree): its id, else the card's block (a call from before runs had ids). */
export function runAddress(block: { key: string; run: { id?: string | null } }, target: string | null): string {
  return target ?? block.run.id ?? `blk:${block.key}`;
}

/** The run an address names in this thread's turns, with the runs above it; null when the thread holds none. */
export function runAt(turns: readonly Turn[], address: string): RunAt | null {
  for (const t of turns) {
    if (t.kind !== "ag") continue;
    for (const b of t.blocks) {
      if (b.kind !== "agent") continue;
      if (address.startsWith("blk:")) {
        if (b.key === address.slice(4)) return { block: b, harness: t.harness ?? null, run: b.run, path: [] };
        continue;
      }
      const f = findRun(b.run, address);
      if (f && (f.path.length > 0 || (b.run.id ?? null) === address)) return { block: b, harness: t.harness ?? null, run: f.run, path: f.path };
    }
  }
  return null;
}

/** The states of a run's tree, in a word: a nested one ending moves it on. */
function treeWords(run: SubagentRun, depth = 0): string {
  if (depth > 12) return "";
  return (run.children ?? []).map((c) => `${c.state ?? ""}${c.steps}(${treeWords(c, depth + 1)})`).join(",");
}

/** Words cut to `most` lines, the rest a press away. */
function RunClipped(props: { text: string; most: number; tail?: boolean; what: string }): JSX.Element {
  const [all, setAll] = createSignal(false, { ownedWrite: true });
  const clip = createMemo(() => outputClip(props.text, !!props.tail, props.most));
  return (
    <>
      <pre class="ald-o">{all() ? props.text : clip().text}</pre>
      <Show when={clip().cut}>
        <button type="button" class="lk ald-all" aria-expanded={all() ? "true" : "false"} aria-label={t(all() ? "thread.pane.lessOfOutput" : "thread.pane.allOfOutput", { what: props.what })} onClick={() => setAll(!all())}>
          {all() ? t("thread.pane.showLess") : t("thread.pane.showAllLines", { n: String(clip().lines) })}
        </button>
      </Show>
    </>
  );
}

/** One step of the run, as a work line: a call opened for what it was given and what came back, or a thought. */
function RunStep(props: { row: TraceRow; running: boolean; thread: string; onOpen?: (open: boolean) => void; found?: string; messageable?: boolean }): JSX.Element {
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  // Words Find found in what the drawer holds (a longer thought, what a call was given or gave back) open it, so they
  // are drawn and stepped onto; the reader can still fold it again (Review 2 P2-1r).
  const found = createMemo(() => !!props.found);
  // Opened by Find: folded again by Find once its words no longer hold the query; the reader's own press makes it theirs.
  let byFind = false;
  createEffect(found, (on) => {
    if (on && !untrack(open)) {
      byFind = true;
      setOpen(true);
    } else if (!on && byFind) {
      byFind = false;
      setOpen(false);
    }
  });
  const id = `rs-${props.row.key.replace(/[^a-zA-Z0-9_-]/g, "_")}`;
  const call = () => (props.row.kind === "call" ? props.row : null);
  const given = createMemo(() => givenOf(call()?.input, false, call()?.label, props.thread));
  const failed = () => !!call()?.result?.isError;
  const waiting = () => !!call() && !call()!.result && props.running;
  const out = createMemo(() => shownOutput(str(call()?.result?.text)));
  // A call from before the node narrated it is cleaned for its line; its kind is read from its words and tool then.
  const label = () => {
    const c = call();
    return c ? (c.category ? c.label : cleanActionLabel(c.label, waiting() ? "running" : "done")) : "";
  };
  /** The same line as it is drawn, in the app's language: never what the line is read by (`label`). */
  const saidRow = () => {
    const c = call();
    return c ? saidStep(c.label, waiting() ? "running" : "done", { category: c.category, toolId: c.tool || undefined }) : t("thread.pane.thought");
  };
  const icon = () => {
    const c = call();
    return c ? categoryIcon(effectiveCategory({ text: c.label, category: c.category, toolId: c.tool || undefined })) : "i-wrench";
  };
  const text = () => (props.row.kind === "thinking" ? props.row.text : "");
  // A step that read or wrote one file, whose call names it: its file as a chip, opened at once (what the call was
  // given is already here, nothing to ask the hub).
  const parts = createMemo(() => {
    const c = call();
    if (!c) return null;
    return fileActionParts({ kind: "call", text: label(), state: failed() ? "failed" : waiting() ? "running" : "done", ...(c.category ? { category: c.category } : {}), ...(c.tool ? { toolId: c.tool } : {}), ...(c.visibility ? { visibility: c.visibility } : {}) });
  });
  const target = createMemo(() => (parts() ? fileTargetOfInput(call()?.input, parts()) : null));
  const file = createMemo(() => (parts() && target() ? parts() : null));
  // A patch of several files: each a chip of its own, in place of its `paths` as a list (HM-17 P2-5).
  const patchTargets = createMemo(() => (target() ? [] : fileTargetsOfInput(call()?.input)));
  const fields = createMemo(() => {
    const all = file() ? given().fields.filter((f) => !sameFile(f[1], target()?.path)) : given().fields;
    return patchTargets().length > 0 ? all.filter((f) => f[0] !== "paths") : all;
  });
  const openFile = () => {
    const t = target();
    if (t) return openActionFile(props.thread, t, props.messageable !== false);
  };
  const toggle = () => {
    const next = !open();
    byFind = false;
    setOpen(next);
    props.onOpen?.(next);
  };
  // The integration a call used, drawn in place of the plug (a call that read or wrote one file keeps its file's).
  const brand = createMemo(() => {
    const c = call();
    return c && !file() ? integrationIconOf({ integration: c.integration, toolId: c.tool }) : null;
  });
  // Drawn as a work line is (actionUi). The run's trace is here already, so its chip is read from the step itself.
  const offered = createMemo(() => hasFeature("native_action_ui"));
  const kept = (): ActionDetail => ({ input: call()?.input, output: str(call()?.result?.text) });
  // The run is read again every RUN_REFRESH_MS, each step a new object: one that says the same is not read into a view again.
  const says = createMemo(
    () => {
      const c = call();
      return offered() && c ? [c.tool, c.integration ?? "", failed() ? "failed" : waiting() ? "running" : "done", str(c.result?.text), JSON.stringify(c.input ?? null)] : null;
    },
    { equals: (a, b) => a === b || (!!a && !!b && a.every((x, i) => x === b[i])) },
  );
  const native = createMemo(() => {
    const s = says();
    return s ? present({ toolId: s[0], ...(s[1] ? { integration: s[1] } : {}), state: s[2] }, untrack(kept), TRACE_BYTES) : null;
  });
  const reason = createMemo(() => (failed() ? failReason(kept()) : ""));
  const toldWhy = () => open() && !!native() && !!reason();
  const mark = () => (
    <span class="alc" aria-hidden="true">
      <Show when={call()}>
        <Switch fallback={<Ic i={file() ? fileKindIcon(file()!.file, file()!.kind) : icon()} />}>
          <Match when={waiting()}>
            <span class="run mv">
              <i />
            </span>
          </Match>
          <Match when={failed() && !toldWhy()}>
            <Ic i="i-fault" class="ic flt" />
          </Match>
          <Match when={brand()}>{(def) => <IconGlyph def={def()} class="int-ic" />}</Match>
        </Switch>
      </Show>
    </span>
  );
  return (
    <li class="al" data-open={open() ? "" : undefined} data-na={native() ? "" : undefined} data-state={call() ? (failed() ? "failed" : waiting() ? "running" : "done") : undefined}>
      <Show
        when={file()}
        fallback={
          <button type="button" class="alh" data-as={failed() ? "" : undefined} aria-expanded={open() ? "true" : "false"} aria-controls={id} onClick={toggle}>
            {mark()}
            <span class="ax">
              <span class={open() ? "alt" : "alt one"}>
                <Show when={call()} fallback={<><b>{t("thread.pane.thought")}</b> <Inline text={open() ? "" : firstLine(text())} /></>}>
                  {saidRow()}
                </Show>
              </span>
              <Show when={!open() && !failed() && native()?.chip}>{(c) => <LineChip chip={c()} />}</Show>
            </span>
            <Show when={failed()}>
              <span class="as st bad">{t("thread.pane.failed")}</span>
            </Show>
          </button>
        }
      >
        {(p) => (
          // As a work line's: the verb's button stretched over the row, the file chip raised over it (WorkLine).
          <div class="alh alh-file" onClick={(e) => !(e.target as Element | null)?.closest?.(".alf") && toggle()}>
            <span class="ax">
              <span class={open() ? "alt" : "alt one"}>
                <button type="button" class="alh-t" aria-expanded={open() ? "true" : "false"} aria-controls={id} aria-label={saidRow()}>
                  {mark()}
                  <span class="alv">{saidVerb(p().verb).verb}</span>
                </button>{" "}
                <FileChip file={p().file} onOpen={openFile} />
                {saidVerb(p().verb).after}
                <Show when={!open() && !failed() && native()?.chip}>{(c) => <LineChip chip={c()} />}</Show>
              </span>
            </span>
          </div>
        )}
      </Show>
      <Show when={open() && native()}>
        {(v) => (
          <ActionView
            id={id}
            view={v()}
            said={label()}
            output={str(call()?.result?.text)}
            when=""
            failed={failed()}
            reason={reason()}
            files={v().subject ? undefined : <ActionFiles thread={props.thread} input={call()?.input} parts={file()} own={v().file} messageable={props.messageable !== false} />}
            find={props.found}
            onOpenFile={(path, node) => void openActionFile(props.thread, { path, ...(node ? { node } : {}) }, props.messageable !== false)}
          />
        )}
      </Show>
      <Show when={open() && !native()}>
        <div class="ald" id={id}>
          <Show when={call()} fallback={<Words text={text()} />}>
            <Show when={file() && target()}>
              {(t) => <FileBar target={t()} kind={file()?.kind ?? "read"} onOpen={() => void openFile()} />}
            </Show>
            <Show when={patchTargets().length > 0}>
              <PatchFiles thread={props.thread} targets={patchTargets()} messageable={props.messageable !== false} />
            </Show>
            <Show when={given().lead && given().lead !== label() && !(file() && given().lead.trim() === target()?.path)}>
              <Show when={given().code} fallback={<p class="ald-lead">{given().lead}</p>}>
                <pre class="ald-cmd">
                  <code>{given().lead}</code>
                </pre>
              </Show>
            </Show>
            <Show when={fields().length > 0}>
              <dl class="ald-in">
                {/* Keyed by the field's name: read again every RUN_REFRESH_MS, a field keeps its node and its selection. */}
                <For each={fields()} keyed={fieldKey}>
                  {(f) => (
                    <div>
                      <Show when={f()[0]}>
                        <dt>{fieldName(f()[0])}</dt>
                      </Show>
                      <dd>{shownValue(f()[1])}</dd>
                    </div>
                  )}
                </For>
              </dl>
            </Show>
            <Show when={out()}>
              <div class="ald-out">
                <span class="ald-h">{t(failed() ? "thread.pane.error" : "thread.pane.output")}</span>
                <RunClipped text={out()} most={RUN_OUT_LINES} tail={given().code || failed()} what={saidRow()} />
              </div>
            </Show>
            <Show when={!out() && call()?.result && !failed()}>
              <p class="ald-n">{t("thread.pane.nothingReturned")}</p>
            </Show>
          </Show>
        </div>
      </Show>
    </li>
  );
}

/** A run's own lineage: "Started by" the thread and the runs above it, its own row, and the runs it started. */
function runLineage(thread: string, row: Row | null | undefined, at: RunAt, state: string): ThreadLineage {
  const project = str(row?.project) || null;
  const up: LineageNode[] = [
    { key: `up:${thread}`, kind: "up", name: str(row?.title) || t("thread.pane.newThread"), who: t("thread.lineage.thread"), state: runsNow(row ?? {}) ? "running" : "idle", at: 0, target: { kind: "thread", thread, project }, children: [], under: 0 },
    ...at.path.map((p, i): LineageNode => ({ key: `upr:${p.id ?? i}`, kind: "subagent", name: p.task || t("thread.pane.subAgent"), who: t("thread.pane.subAgent"), state: runState(p), at: 0, target: p.id ? { kind: "run", thread, project, run: p.id } : { kind: "none" }, children: [], under: 0 })),
  ];
  const own: LineageNode = { key: `self:run:${at.run.id ?? at.block.key}`, kind: "subagent", name: at.run.task || t("thread.pane.subAgent"), who: t("thread.pane.thisSubAgent"), state, at: at.block.at, target: { kind: "none" }, children: [], under: 0 };
  const nodes = (at.run.children ?? []).map((c, i) => runNode(c, `run:${c.id ?? i}`, thread, project, at.block.at, runState(c), 1));
  return { up: () => up, own: () => own, byPill: () => false, nodes: () => nodes, loading: () => false, started: () => nodes.length };
}

/**
 * The run's screen inside the thread's pane: its bar and its flow. `address`: the run's own address on the route
 * (`/in/<address>`), the key its screen was drawn for.
 */
function RunView(props: { thread: string; address: string; row: Row | null | undefined; at: RunAt | null; split?: boolean; project: Row | undefined; control: JSX.Element; messageable?: boolean }): JSX.Element {
  /**
   * The run, or the last one while this screen goes: an edit of the message that started it takes it out of the thread's
   * turns before this screen is gone, and what is drawn here may still read it in that moment (never a read of nothing,
   * which would stop the whole app). As the file beside the thread keeps its own (`besideKey`).
   */
  let last = untrack(() => props.at)!;
  const held = (): RunAt => (last = props.at ?? last);
  const top = () => held().path.length === 0;
  const item = () => held().block.item;
  const run = () => held().run;
  const [detail, setDetail] = createSignal<ActionDetail | null | undefined>(undefined, { ownedWrite: true });
  const [failedRead, setFailedRead] = createSignal(false, { ownedWrite: true });
  /** The steps whose drawers Find opened, by key. */
  const [foundRows, setFoundRows] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  /** What it opened them for. */
  const [foundFor, setFoundFor] = createSignal("", { ownedWrite: true });
  // Find in what the run drew (Wave F): a run has no transcript of its own to ask the hub of. Its steps are held as
  // data (`trace`) and drawn only once their fold is open: words found in a folded step open that fold (Review 1 P2-1).
  let flow: HTMLDivElement | undefined;
  const find = useThreadSearch({
    key: `run-${props.thread}`,
    thread: () => `${props.thread}:run`,
    scroller: () => flow,
    root: () => flow,
    local: true,
    onQuery: (q) => {
      // Each step whose words hold the query: its list's fold and its own drawer open (Review 2 P2-1r).
      const shown = foundSteps(untrack(shownSteps), q);
      const inside = foundSteps(untrack(internalSteps), q);
      setFoundFor(q);
      setFoundRows(new Set([...shown, ...inside]));
      if (shown.size || inside.size) setStepsOpen(true);
      if (inside.size) setInternalOpen(true);
    },
  });
  // A finger on this screen (the head's Find control), told as it changes.
  const [coarseRun, setCoarseRun] = createSignal(COARSE_MQL?.matches ?? false, { ownedWrite: true });
  {
    const on = () => setCoarseRun(COARSE_MQL?.matches ?? false);
    COARSE_MQL?.addEventListener("change", on);
    onCleanup(() => COARSE_MQL?.removeEventListener("change", on));
  }
  let asked = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastLoad = 0;
  const load = () => {
    const seq = item().seq;
    if (seq === undefined) return setDetail(null);
    lastLoad = Date.now();
    const n = ++asked;
    the()
      .detail(props.thread, seq)
      .then((d) => {
        if (n !== asked) return;
        setFailedRead(false);
        setDetail((d as ActionDetail | null) ?? null);
      })
      .catch(() => n === asked && setFailedRead(true));
  };
  const state = (): string => (top() ? runStateOf(held().run, item()) : runStateOf(run()));
  const live = () => state() === "running";
  // Read when it opens, and again whenever its call moves on while it runs: at once when the last read is older than
  // RUN_REFRESH_MS, else once when it is.
  const signature = createMemo(() => `${run().id ?? held().block.key}|${item().seq ?? ""}|${item().state ?? ""}|${state()}|${run().steps}|${run().failed}|${run().last ?? ""}|${treeWords(held().block.run)}`);
  createEffect(signature, (_, was) => {
    if (!was || detail() === undefined) return void load();
    const since = Date.now() - lastLoad;
    if (since >= RUN_REFRESH_MS) {
      if (timer) clearTimeout(timer);
      timer = undefined;
      load();
    } else if (!timer)
      timer = setTimeout(() => {
        timer = undefined;
        load();
      }, RUN_REFRESH_MS - since);
  });
  // While it runs, read again every RUN_REFRESH_MS whether or not the card moved: the dialog's pace, never faster.
  // Keyed on a memo (M1): the interval starts and stops with the run, never again as the card moves on.
  const running = createMemo(live);
  createEffect(running, (on) => {
    if (!on) return;
    const every = setInterval(load, RUN_REFRESH_MS);
    return () => clearInterval(every);
  });
  onCleanup(() => timer && clearTimeout(timer));
  const trace = createMemo<SubagentTraceItem[]>(() => readTrace(detail()?.subagent_trace));
  const target = () => (top() ? null : (run().id ?? null));
  const mine = createMemo(() => trace().filter((x) => (x.subagentId ?? null) === target()));
  const rows = createMemo(() => traceRows(trace(), target()));
  const askedWords = createMemo(() => {
    if (top()) return givenOf(detail()?.input, true, held().run.task).lead || str(mine().find((x) => x.kind === "prompt")?.text);
    const spawn = trace().find((x) => x.kind === "tool_call" && x.callId === target());
    return givenOf(spawn?.input, true, run().task).lead || str(mine().find((x) => x.kind === "prompt")?.text);
  });
  const timeline = createMemo(() => {
    const r = rows();
    const first = r[0];
    return first && first.kind === "prompt" && first.text.trim() === askedWords().trim() ? r.slice(1) : r;
  });
  const steps = createMemo(() => timeline().filter((r) => r.kind === "call" || r.kind === "thinking"));
  // Its steps worth a line, and the harness's own plumbing (`visibility: "internal"`), tucked away at their foot.
  const shownSteps = createMemo(() => steps().filter((r) => !isInternalAction(r)));
  const internalSteps = createMemo(() => steps().filter((r) => isInternalAction(r)));
  const onlyInternal = () => shownSteps().length === 0 && internalSteps().length > 0;
  const listedSteps = () => (onlyInternal() ? internalSteps() : shownSteps());
  // One call and nothing else: its own line, no fold around it.
  const singleStep = () => shownSteps().length === 1 && shownSteps()[0]!.kind === "call" && internalSteps().length === 0;
  const stepsLine = createMemo(() => summarizeTraceSteps(steps()));
  const [internalOpen, setInternalOpen] = createSignal(false, { ownedWrite: true });
  const said = createMemo(() => timeline().filter((r) => r.kind === "reply" || r.kind === "prompt"));
  const end = createMemo(() => timeline().find((r) => r.kind === "done") as Extract<TraceRow, { kind: "done" }> | undefined);
  // When its words were said. A trace that keeps no times (as a harness may write it) says what it can from the call,
  // and only from its own: what it was first asked, at the call's start; its last words, once it ended, at the call's
  // end; anything else (a prompt that followed up, words in between), nothing. A nested run's call is the card's,
  // whose start and end are the outer run's (and move while that one runs): it borrows neither, saying only the times
  // its own trace kept.
  const endedAt = () => (!top() || live() ? undefined : item().end);
  const lastSaid = createMemo(() => said().filter((r) => r.kind === "reply").at(-1)?.key);
  // The first thing it was asked, when its words differ from the asked line's and so stay in what it said.
  const firstAsked = createMemo(() => (rows()[0]?.kind === "prompt" ? rows()[0]!.key : undefined));
  const saidAt = (r: TraceRow) => {
    if (knownAt(r.at)) return r.at;
    if (!top()) return undefined;
    if (r.kind === "prompt") return r.key === firstAsked() ? item().at : undefined;
    return r.key === lastSaid() && !end()?.text ? endedAt() : undefined;
  };
  const errors = createMemo(() => timeline().filter((r) => r.kind === "error") as Array<{ text: string }>);
  // Steps were kept but its first was not: the start of the trace is gone.
  const startLost = () => detail() !== undefined && trace().length > 0 && !askedWords() && mine()[0]?.kind !== "prompt";
  const output = createMemo(() => (top() ? shownOutput(str(detail()?.output)) : ""));
  const [stepsOpen, setStepsOpen] = createSignal(false, { ownedWrite: true });
  const parentName = () => (top() ? str(props.row?.title) || t("thread.pane.theThread") : held().path[held().path.length - 1]!.task || t("thread.pane.subAgent"));
  const word = () => STATE[state()] ?? STATE.done!;
  const kids = createMemo(() => (run().children ?? []).filter((c) => !!c.id));
  const openKid = (id: string) => go({ project: str(props.row?.project) || null, screen: { kind: "thread", id: props.thread, run: id } });
  const ended = () => {
    if (live()) return null;
    if (state() === "failed") return { bad: true, text: t("thread.pane.turnFailed"), why: errors()[errors().length - 1]?.text || (end()?.failed ? end()!.text : "") || run().last || "" };
    if (end()?.status === "interrupted" || str(run().state) === "stopped") return { bad: false, text: t("thread.pane.wasStopped"), why: "" };
    return null;
  };
  return (
    <>
      <header class="thh th-run u-trail-h">
        <ScreenTrail shape="stacked" frame={() => ({ split: props.split })} />
        <div class="who u-trail-who">
          <h1 id="th-run-title">
            <span class="th-title-btn" title={run().task || t("thread.pane.subAgent")}>
              <span class="th-title-tx">{run().task || t("thread.pane.subAgent")}</span>
            </span>
          </h1>
          <p class="sub th-q">
            <span class="th-word" data-bad={state() === "failed" || state() === "stuck" ? "" : undefined}>
              {word()}
            </span>
            <ExecWhere thread={props.row} project={props.project}>
              {(badge) => <span class="exw">{badge}</span>}
            </ExecWhere>
          </p>
        </div>
        <SyncChromeStatus />
        <Show when={phone() || coarseRun()}>
          <FindButton find={find} />
        </Show>
        {props.control}
      </header>
      <SyncOfflineBar />
      <div class="tf-dock tf-run">
        <div class="tf-float">
          <FindBar find={find} what="run" linked={false} tools={false} />
        </div>
      </div>
      <div class="msgs th-run-flow" ref={(el) => (flow = el)} data-find-host="" aria-busy={detail() === undefined && !failedRead() ? "true" : undefined}>
        <Show when={startLost()}>
          <p class="tnote" role="note">
            {t("thread.pane.startLost")}
          </p>
        </Show>
        {/* What it was asked, opened: the screen's own line, drawn as the hub's line is. */}
        <div class="sys act run-asked" data-open="">
          <h3 class="sr">{t("thread.pane.askedBy", { name: parentName() })}</h3>
          <div class="sys-h">
            <span class="sys-btn sys-still">
              <Ic i="i-from" class="ic s act-i" />
              <span class="sys-sum">{t("thread.pane.askedBy", { name: parentName() })}</span>
            </span>
          </div>
          <Show when={askedWords()}>
            <div class="sys-body">
              <Words text={askedWords()} />
            </div>
          </Show>
        </div>
        <Show when={failedRead()}>
          <p class="nil">{t("thread.pane.notLoaded")}</p>
        </Show>
        <Show when={steps().length > 0}>
          {/* One list, kept mounted as the run grows from one call into a fold: a call the reader opened while it was
              the only one opens the fold too (`stepsOpen`), so its drawer stays. */}
          <div class={singleStep() ? "btw btw-one" : "btw"} data-internal={onlyInternal() ? "" : undefined}>
            <Show when={!singleStep()}>
              <div class="wkh">
                <button type="button" class="fold wk num" aria-expanded={stepsOpen() ? "true" : "false"} aria-controls={stepsOpen() ? "run-steps" : undefined} onClick={() => setStepsOpen(!stepsOpen())}>
                  <Ic i="i-chev" class="ic s chv" />
                  <span class="wkt">{stepsLine()}</span>
                </button>
              </div>
            </Show>
            <Show when={singleStep() || stepsOpen()}>
              <ul class={singleStep() ? "wl wl-one" : "wl"} id="run-steps">
                <For each={listedSteps()} keyed={(r) => r.key}>
                  {(r) => <RunStep row={r()} running={live()} thread={props.thread} messageable={props.messageable} onOpen={(o) => singleStep() && setStepsOpen(o)} found={foundRows().has(r().key) ? foundFor() : ""} />}
                </For>
                <Show when={!singleStep() && !onlyInternal() && internalSteps().length > 0}>
                  <li class="al al-int" data-open={internalOpen() ? "" : undefined}>
                    <button type="button" class="alh" aria-expanded={internalOpen() ? "true" : "false"} aria-controls={internalOpen() ? "run-steps-int" : undefined} onClick={() => setInternalOpen(!internalOpen())}>
                      <span class="alc" aria-hidden="true">
                        <Ic i="i-chev" class="ic s chv" />
                      </span>
                      <span class="ax">
                        <span class="alt one">{internalStepsWords(internalSteps().length)}</span>
                      </span>
                    </button>
                    <Show when={internalOpen()}>
                      <ul class="wl wl-int" id="run-steps-int">
                        <For each={internalSteps()} keyed={(r) => r.key}>
                          {(r) => <RunStep row={r()} running={live()} thread={props.thread} messageable={props.messageable} found={foundRows().has(r().key) ? foundFor() : ""} />}
                        </For>
                      </ul>
                    </Show>
                  </li>
                </Show>
              </ul>
            </Show>
          </div>
        </Show>
        <For each={kids()} keyed={(c) => str(c.id)}>
          {(c) => (
            <MindCard kind="subagent" mode={runStateOf(c()) === "running" ? "holds" : null} label={t("thread.pane.subAgentNamed", { task: c().task || t("thread.pane.subAgent") })} name={c().task || t("thread.pane.subAgent")} state={STATE[runStateOf(c())]} onOpen={() => openKid(str(c().id))}>
              <p class="run-kid">
                <b>{c().task || t("thread.pane.subAgent")}</b> <span class="q">{STATE[runStateOf(c())]}</span>
              </p>
            </MindCard>
          )}
        </For>
        {/* What was asked of it and what it said: when, quiet until hovered, as a turn's words (saidAt). */}
        <For each={said()} keyed={(r) => r.key}>
          {(r) => (
            <div class={r().kind === "prompt" ? "run-msg" : "run-say"}>
              <Words text={(r() as { text: string }).text} />
              <Stamp at={saidAt(r())} class="txs" />
            </div>
          )}
        </For>
        <Show when={end()?.text && !end()?.failed}>
          <div class="run-say">
            <Words text={end()?.text ?? ""} />
            <Stamp at={knownAt(end()?.at) ? end()?.at : endedAt()} class="txs" />
          </div>
        </Show>
        <Show when={output() && !said().some((r) => r.kind === "reply") && !end()?.text}>
          <div class="run-say">
            <Words text={output()} />
            <Stamp at={endedAt()} class="txs" />
          </div>
        </Show>
        <Show when={detail() !== undefined && !timeline().length && !output() && !live()}>
          <p class="q">{t("thread.pane.noSteps")}</p>
        </Show>
        <Show when={ended()}>
          {(e) => (
            <div class={e().bad ? "run-end bad" : "run-end"} role={e().bad ? "alert" : "status"}>
              <Show when={e().bad}>
                <Ic i="i-fault" class="ic s" />
              </Show>
              <div>
                <b>{e().text}</b>
                <Show when={e().why}>
                  <p>{e().why}</p>
                </Show>
              </div>
            </div>
          )}
        </Show>
        <Show when={live()}>
          <div class="live in">
            <p class="tk">
              <span class="pls">{saidStep(run().last, "running") || t("thread.pane.working")}</span>
            </p>
          </div>
        </Show>
      </div>
    </>
  );
}

/** Under this many pixels of pane, the linked results over the pane leave no room for the Find bar beside them. */
const COVER_UNDER = 680;

/** A finger (a phone on its side is a finger on a screen with a phone's short side; upright is `phone()`, route.ts). */
const COARSE_MQL = typeof matchMedia === "function" ? matchMedia("(pointer: coarse)") : null;
/** The screen's size, never the window's: on Android the keyboard shrinks the window. 0 by 0 with no screen. */
const screenSize = () => (typeof screen === "undefined" ? { w: 0, h: 0 } : { w: screen.width, h: screen.height });

/** How many of the member's past messages one page from the hub holds (`thread.member_messages`). */
const REMOTE_PAGE = 50;
/** The most older pages one Up reads past messages that recall nothing (a photo alone). */
const MORE_PAGES_PER_KEY = 5;

/** A page of the member's own past messages, as the hub gives it (`thread.member_messages`). */
interface MemberMessagesPage {
  /** Each with the channel it came in on and whether `thread.send_attached` wrote it, from a hub that says (#44299 N5). */
  messages?: Array<{ seq?: unknown; text?: unknown; via?: unknown; attached?: unknown }>;
  has_more?: boolean;
  next_before?: number | null;
  first_message_seq?: number | null;
}

/** What the hub gave of the member's past messages in a thread, for one version of it. */
interface RemoteHistory {
  key: string;
  messages: Map<number, RemoteHistoryMessage>;
  /** A first page was asked for and answered, or failed. */
  loaded: boolean;
  /** A first page came at least once: `messages`, `hasMore` and `nextBefore` say what the hub holds. */
  ok: boolean;
  hasMore: boolean;
  nextBefore: number | null;
  firstMessageSeq: number | null;
  /** The newest piece the last first page answered for: a message after it is the window's to hold, or a new page's. */
  coveredTo: number;
  inFlight: Promise<void> | null;
  /** The page on its way is a first page. */
  firstInFlight: boolean;
  /** The hub's line (`link`) the last ask failed on: asked again on a new line, never on the same one. */
  failedLine: number | null;
}

/** What the hub gave of each thread's past messages, by thread and version: one opened again asks only for what came since. */
const remotes = threadCache<RemoteHistory>();

const blankRemote = (key: string): RemoteHistory => ({ key, messages: new Map(), loaded: false, ok: false, hasMore: false, nextBefore: null, firstMessageSeq: null, coveredTo: 0, inFlight: null, firstInFlight: false, failedLine: null });

/** The last ask of the hub failed on the line open now: until another opens, there is no hub to page from. */
const hubGone = (r: RemoteHistory) => r.failedLine !== null && r.failedLine === untrack(link);

/** The lowest piece from which every one of the member's messages is held (0: all of them, nothing asked of the hub, or no hub now). */
const remoteFloor = (r: RemoteHistory) => (r.ok && !hubGone(r) && r.hasMore && r.nextBefore !== null ? r.nextBefore : 0);

/** A version as the hub's pages of it depend on it: its place and the pieces it holds (`from` is set as its turn starts). */
const versionKey = (v: { n: number; parent: number; edited?: number | null; from?: number | null; until?: number | null }) => `${v.n}:${v.parent}:${v.edited ?? ""}:${v.from ?? ""}:${v.until ?? ""}`;

/** How long a prompt just sent may wait to be drawn, or for the end of the thread to be drawn under it, before it is let go of (ms). */
const ANCHOR_WAIT_MS = 500;
/** Whether a thread's start is not on the device: a long thread opened at its tail, or a window jumped away from it. */
const startUnloaded = (w: Window | undefined) => !!w && (w.after > 0 || !!w.detached);

/**
 * Keeps where the reader was in `thread` as they leave it for its file Expanded (`#31183`) or an ask read in full, for
 * Back alone: while the screen stays there (`onFile`: another revision, Compare, a note) it is kept; back on the thread
 * it is taken as the thread mounts; anywhere else (the sidebar, another thread, Inbox) it is dropped, so the thread opened later from
 * there lands at its end (Review 1 Minor 1).
 */
function keepForBack(thread: string, r: Reading | null, onFile: (screen: Place["screen"]) => boolean): void {
  keepReading(thread, r);
  if (!r) return;
  // Told of every move away, Back and Forward too, before the next screen is put up: the first is the move to the file.
  const off = onLeave((next) => {
    if (onFile(next.screen)) return;
    if (!(next.screen.kind === "thread" && next.screen.id === thread)) keepReading(thread, null);
    off();
  });
}

/** Back from a file Expanded (`#31183`): how long the turn read is held in place as the turns around it settle (ms). */
const READING_SETTLE_MS = 2_500;
/** How many frames in a row it must stay put before it is let be. */
const READING_STILL_FRAMES = 12;

/**
 * A thread's pane. `parked`: it is kept mounted out of sight (shell/keptPanes.ts), its rows and its window still coming in,
 * so going back to it draws what is there. While it is parked nothing of it acts on the page (`parked.ts`), and what was
 * open for that visit alone (a sheet, a panel, Find) is closed, as it was when a pane left was unmade; where the reader
 * stood and what they unfolded stay as they were.
 */
export function ThreadPane(props: { id: string; split?: SplitPaneContext; parked?: () => boolean }): JSX.Element {
  const parked = createMemo(() => !!props.parked?.());
  return (
    <ParkedContext value={parked}>
      <Pane id={props.id} split={props.split} parked={parked} />
    </ParkedContext>
  );
}

function Pane(props: { id: string; split?: SplitPaneContext; parked: () => boolean }): JSX.Element {
  const parked = props.parked;
  const m = useModel();
  // One of two panes side by side (Wave N12, shell/SplitWorkspace.tsx): the second pane has its own title's id and no
  // Back or sync words of its own (the first pane's say them), and only the pane with the keyboard takes ⌘F.
  const secondPane = () => props.split?.role === "secondary";
  const paneIdle = () => !!props.split && !props.split.active();
  const titleId = () => (parked() ? `th-title-${props.id}` : secondPane() ? "th-title-split" : "th-title");
  // Read from the hub only once the pane's first frame is on screen: what it draws at once is the device's own copy.
  const [painted, setPainted] = createSignal(false, { ownedWrite: true });
  onSettled(() => afterPaint(() => setPainted(true)));
  const hubTid = () => (painted() ? tid() : null);
  // The project an address made from this pane names: the route's own for the first pane, the thread's own for the second
  // (a split across two projects: Expanded and a run opened from the second pane belong to its thread's project).
  const routeProject = () => (secondPane() ? str(the().row("thread", props.id)?.project) || null : place().project);
  // The route's thread id as the hub parses it: a malformed one (a hand-typed or made-up link) opens nothing and asks the
  // hub nothing, since a frame naming an id it cannot parse drops the whole line (and the open would be sent again on
  // every greet).
  const tid = () => (isThreadId(props.id) ? props.id : null);
  const row = useRow("thread", tid);
  // A thread opened anew reads its pill.link cards again (PC-3b, §4.2: a card another thread changed shows its change on
  // reopening); scrolled back to within this view, they are still drawn from what it already read.
  createEffect(
    () => [tid(), parked()] as const,
    ([id, away]) => void (id && !away && forgetThread(id)),
  );
  const role = useRow("role", () => str(row()?.role) || null);
  // The role it runs as from its first frame: a discussion just started here names none yet, and runs as its project's
  // Hive (`effectiveThreadRole`); one the hub named, before its row is watched. Read from the list every pane shares.
  const roleRows = useSharedRows("role").rows;
  const runsAs = createMemo(() => {
    const own = role();
    return own && str(own.id) === str(row()?.role) ? own : effectiveThreadRole(row(), str(row()?.project) || null, roleRows());
  });
  // Read from the device's copy at once when it holds them: the watched rows come an effect later, and a composer that
  // came in after the turns were laid out would move them (and the view frames in them) under the reader.
  // The watched role row lags a role change by an effect: until it is this thread's, the device's copy is read.
  const messageable = createMemo(() => {
    const r = row() ?? the().row("thread", props.id);
    const id = str(r?.role);
    const watched = role();
    return canMessageThread(r, watched && str(watched.id) === id ? watched : id ? (the().row("role", id) ?? roleRows().find((x) => str(x.id) === id)) : undefined);
  });
  // Before the thread is opened: what the hub has to say of its account to verify comes with its pieces.
  createEffect(link, () => listenForVerifications(the()));
  untrack(() => listenForVerifications(the()));
  const { window: windowNow, more, jumpTo, moreNewer, jumpToLatest, reading, fresh: windowFresh } = useThread(tid, 200, parked);
  // Out of sight the pane keeps the transcript it was left with: a reply streaming there is read and drawn for no one, and
  // several at once would be the page's time taken from the thread on screen. The window itself comes in once in a while
  // (its watch rests, `useThread`), so back on screen nearly all that came is drawn in the same step, the rest just after.
  const window = createMemo<Window | undefined>((was) => (parked() && was !== undefined ? was : windowNow()));
  const outcome = useRow("outcome", () => str((row()?.outcomes as string[] | undefined)?.[0]) || null);
  // A thread run again from an edited message shows one version at a time:
  // the newest, until the member picks another at a switcher.
  const versions = createMemo(() => versionsOf(row()));
  const current = createMemo(() => currentVersion(versions()));
  const [picked, setPicked] = createSignal<number | null>(null, { ownedWrite: true });
  // The runs of work the reader opened, by block key (unique in a thread): held here, not in each run, so a run the
  // virtual list draws again keeps it. A new pane (the thread opened anew) starts with every run folded.
  const [openWork, setOpenWork] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  const toggleWork = (key: string) => {
    keepRowInPlace(key);
    setOpenWork((was) => {
      const next = new Set(was);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  };
  // Answers only (`feat:discussions_answers_only`): the member's own choice, the same on every device of theirs
  // (`ui_prefs.answers_only`). Where the hub does not say it, the row is not read for it and nothing folds.
  const offersAnswers = createMemo(() => hasFeature("discussions_answers_only"));
  const mine = useRow("member", () => (offersAnswers() ? str(status()?.member) || null : null));
  const wantsAnswers = createMemo(() => offersAnswers() && resolveMemberUiPrefs(mine() ?? null).answersOnly);
  const [answersOnly, setAnswersOnly] = createSignal(untrack(wantsAnswers), { ownedWrite: true });
  // Turned on or off, here or on another device: the turn being read stays where it is on screen as every other one
  // grows or shrinks. Held at the end, the thread stays at its end.
  createEffect(wantsAnswers, (on) => {
    if (untrack(answersOnly) === on) return;
    if (scroller && !follow.stuck) {
      const top = scroller.getBoundingClientRect().top;
      const at = [...scroller.querySelectorAll<HTMLElement>(":scope > [data-k]")].find((el) => el.getBoundingClientRect().bottom > top + 48);
      if (at?.dataset.k) keepRowInPlace(at.dataset.k, "data-k");
    }
    setAnswersOnly(on);
  });
  /** Something of a turn's work is to be shown (Find, Lineage): its line of counts is opened first, or it is not drawn. */
  const openReceiptFor = (turn: string, block: { kind: string } | null | undefined): boolean => {
    const key = receiptKeyOf(turn);
    if (!untrack(answersOnly) || !block || !isWorkBlock(block) || untrack(openWork).has(key)) return false;
    setOpenWork((was) => new Set(was).add(key));
    return true;
  };
  const saveAnswers = async (on: boolean) => {
    let ok = false;
    try {
      ok = (await send("member.set_ui_prefs", { answers_only: on }).answer).ok;
    } catch {
      // The hub could not be asked: as a refusal, the choice goes back to what it keeps.
    }
    if (!ok) toast({ text: t("thread.pane.notSaved"), tone: "fault" });
  };
  // The hub's and other agents' messages the reader opened, by turn key: held here, as the runs are, so a row the
  // virtual list draws again keeps it; another thread opened in the pane starts with every one folded.
  const [openSys, setOpenSys] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  createEffect(
    () => props.id,
    (_, was) => void (was !== undefined && setOpenSys(new Set<string>())),
  );
  // A thread's first message is drawn open when it is the hub's or another thread's (T5), so what started the thread is
  // read without a press; every later line starts folded. A press on it toggles it as on any other.
  const firstSys = () => {
    const w = window() as Window | undefined;
    if (!w || w.after !== 0) return null;
    // A project's Project setup discussion opens on the hub's brief to its Hive: folded, so the member meets its Hive's
    // greeting, never its instructions (still a click away).
    if (row()?.project_setup === true) return null;
    // A new thread whose opening message still waits for a slot: drawn open as its copy will be, when it is the head of
    // the queue (the member's own message waits ahead of it otherwise, and will be the first).
    if (turns().length === 0) return !w.loading ? firstInlineKey(inlineCurrent(), (row()?.queued as Row[] | undefined) ?? [], props.id, sentAhead().length) : null;
    const first = turns()[0];
    return first && (first.kind === "sys" || first.kind === "agent") ? first.key : null;
  };
  const sysOpen = (key: string) => openSys().has(key) !== (key === firstSys());
  // A handoff seam opened or folded (`HandoffSeam`): held here, as a run of work is, so it stays open as the list draws
  // it again, and the seam pressed stays where it is on screen as its rows come in.
  const [openHandoffs, setOpenHandoffs] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  const toggleHandoff = (key: string) => {
    keepRowInPlace(key, "data-k");
    setOpenHandoffs((was) => {
      const next = new Set(was);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  };
  // A queued row inline (`data-q`, after the list) is found by its own mark: never a `data-k`, which the list measures.
  const toggleSys = (key: string, attr = "data-k") => {
    keepRowInPlace(key, attr);
    setOpenSys((was) => {
      const next = new Set(was);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  };
  // A run of work opened or folded is the reader's doing: the row they pressed stays where it is on screen. Held at
  // the end, the thread would follow its end as the run's lines come in, and the row pressed near the bottom would be
  // flung up under the header. The end is let go of, and the row put back where it was once the lines are drawn.
  const keepRowInPlace = (key: string, attr = "data-work") => {
    // A message just sent held at the top (promptAnchor.ts): the screen is held still and the end not followed already,
    // and the row opens down into the room below it. Letting go of the end here would let go of the prompt with it.
    if (anchor.phase === "anchored") return;
    const el = scroller?.querySelector<HTMLElement>(`[${attr}="${CSS.escape(key)}"]`);
    if (!scroller || !el) return;
    const before = el.getBoundingClientRect().top;
    // Where the end stood before the press: put back as it was while a reply is parked or the room below a prompt is
    // still drawn, never held again by being near an end that is only the room's.
    const was = follow.stuck;
    follow.stuck = false;
    follow.watchEnd();
    requestAnimationFrame(() => {
      if (!scroller) return;
      // The row may be gone by now (the virtual list drew it out): the end is still held, or let go, by where the
      // thread is, so a thread at its end keeps following it.
      if (el.isConnected) {
        const moved = el.getBoundingClientRect().top - before;
        if (Math.abs(moved) > 1) scroller.scrollTop += moved;
      }
      const gap = tall(scroller) - scroller.scrollTop - scroller.clientHeight;
      // A reply parked below the fold stays parked, and the room below a prompt is no end to follow: the end as it was,
      // while the room still bounds the scroll. Opened past it (the turns reach beyond the room), the room is about to go
      // and the end is the turns' again: held only if the screen is near it, so the row pressed stays where it is.
      const roomEnd = anchor.reach !== null && turnsEnd(scroller) <= anchor.reach + 1;
      follow.stuck = anchor.phase === "parked" ? false : roomEnd ? was : gap < 40;
      if (away() === follow.stuck) setAway(!follow.stuck);
      follow.watchEnd();
    });
  };
  createEffect(
    () => current(),
    () => void setPicked(null),
  );
  const version = () => picked() ?? current();
  // The thread's tool calls in the background (T4): its job rows, the member's own runs left out (`bgJobs`).
  const { rows: jobRows, loaded: jobsLoaded } = useRowsLoaded("job", () => ({ kind: "job", where: { thread: props.id }, order: [{ field: "at" }] }));
  const jobs = createMemo<BgJob[]>(() => bgJobs(jobRows()), { equals: sameData });
  // The threads it started (S6, T4): its discussions with Hive get a line in the flow (gap G32), in the order they were
  // made; what runs of them is counted in the background group.
  const { rows: startedRows, loaded: startedLoaded } = useChildThreadsLoaded(
    tid,
    () => new Set<string>(),
  );
  // What it opened, settled ones too (`useChildThreads` leaves archived threads out): a discussion settled since still
  // holds its place in the order the discussion lines are paired in (`withDiscussions`), so later lines never slide
  // onto earlier actions.
  const openedRows = useRows("thread", () => ({ kind: "thread", where: { "origin.thread": props.id } }));
  // The threads it started and opened by id, and the roles they name, watched here (`useChildRoles`): a role read from
  // `the().row` alone was missing on a fresh page, so a live discussion with Hive was drawn in the background group
  // until something else watched its role. `started` reads the role as it comes.
  const children = useChildRoles(() => [...startedRows(), ...openedRows()]);
  const started = createMemo(() => startedLines(children.childById().values(), children.roleOf, props.id), { equals: sameStarted });
  // On a working set the discussions it opened that the copy does not hold, settled ones too, are asked for by id
  // (`useHydrateChildren`); until every one is known, no discussion line is paired (`withDiscussions` with `whole`).
  useHydrateChildren(hubTid, () => new Set(started().map((t) => t.thread)), { archived: true });
  // Computer use (C1, C2): its steps, its lease and its notes, read from the version on screen and laid into the turns
  // by time (the turn reader leaves their entries out).
  const cuaRead = createMemo(
    () => {
      const pieces = (window() as Window | undefined)?.pieces ?? [];
      const vs = versions();
      const n = version();
      return readCua(vs.length ? pieces.filter((p) => shows(vs, n, p.seq)) : pieces, props.id);
    },
    { equals: sameData },
  );
  // The transcript read once per window or version; the background and discussion lines laid over it apart, so a job
  // row or a child thread that moves never reads the whole transcript again.
  // A channel's or a contact's thread: words a person sent there before the hub kept which line brought them name the
  // thread itself, and stay the member's side; anywhere else such a message is one the thread sent itself.
  // Read from the device's copy at once, as `messageable` is: the watched row comes an effect later.
  const legacyChannel = createMemo(() => isLegacyChannelThread(row() ?? the().row("thread", props.id)));
  // Every turn that says what it said before is the object it was (`keepTurns`), here and once the lines are laid over
  // them: a piece streamed in changes the turn it is in, and nothing is drawn or guessed again for the ones above it.
  const readTurns = createMemo<Turn[]>((was) => {
    const pieces = (window() as Window | undefined)?.pieces ?? [];
    const vs = versions();
    const n = version();
    // Computer use's steps and notes (C1, C2) laid in by time: the turn reader leaves their entries out.
    return keepTurns(was, withCua(withOwnModels(read(vs.length ? pieces.filter((p) => shows(vs, n, p.seq)) : pieces, props.id, { legacyChannel: legacyChannel() })), cuaRead().steps, cuaRead().notes));
  });
  // On a hub that narrows pages (Wave S3c, `threads_page_filters`), once a turn opened a discussion the threads this one
  // started are read from the hub (`originThread`): settled ones and another project's too, which no id the device holds
  // names. Once those pages are read cleanly and their rows are in the copy (the rows land a moment after the page is
  // read: never paired while one is still missing), every discussion it opened is known and its lines are paired.
  const opensDiscussions = createMemo(() => workingSetActive() && status()?.threadsPageFilters === true && hasDiscussionAction(readTurns()));
  const originPage = usePage("threads", () => (opensDiscussions() && hubTid() ? { bucket: "all" as const, originThread: props.id } : null), { pages: 4 });
  const originComplete = createMemo(() => {
    const s = originPage.state();
    return s.started && !s.loading && !s.stale && s.error === null && !s.hasMore && openedRows().length >= s.loaded;
  });
  const laidTurns = createMemo<Turn[]>((was) => keepTurns(was, withDiscussions(withBackground(readTurns(), jobs()), started(), { whole: !workingSetActive() || originComplete() })));
  // Where the member had read to (`reading.ts`), on whichever device they read it last: taken once as the thread comes on
  // screen, before it counts as read, and again when they come back to a window they left open. It never moves as replies
  // come in under their eyes, and goes once they write in the thread, here or on another device: they have caught up.
  const me = () => str(status()?.member) || null;
  const marksIn = useHubMarks();
  const [seam, setSeam] = createSignal<Seam | null>(null, { ownedWrite: true });
  let seamTaken: string | null = null;
  // Drawn from a window kept from the thread's rest (`windowFresh`), and taken again once what came since is in.
  let seamEarly: string | null = null;
  /** The thread has older pieces than the window holds. */
  const hasOlder = () => (window() as Window | undefined)?.more === true;
  // The window left open: read up to what stood in it as it went out of sight, or further on another device since. A
  // phone that wakes may find its line gone a moment later: what came is then told apart once the line is back.
  const WAKES_MS = 15_000;
  let left: { thread: string; at: number } | null = null;
  let owed: { thread: string; at: number; until: number; dropped: boolean } | null = null;
  const takeReturned = (was: { thread: string; at: number }, ts: readonly Turn[]): boolean => {
    const next = seamOf(ts, Math.max(was.at, readElsewhere(was.thread)), untrack(me), untrack(hasOlder));
    if (next) setSeam(next);
    return !!next;
  };
  createEffect(
    // `live`: the hub has said what came since. A transcript kept from before is drawn first, and holds nothing new.
    () => [props.id, laidTurns(), marksIn(), (window() as Window | undefined)?.live === true, (window() as Window | undefined)?.thread, hasOlder(), (window() as Window | undefined)?.detached === true, parked(), windowFresh()] as const,
    ([id, ts, known, live, of, older, jumped, away, whole]) => {
      // Out of sight nothing is read: where they had read to is taken again as the thread comes back on screen.
      if (away) {
        seamTaken = seamEarly = null;
        owed = left = null;
        return;
      }
      if (seamTaken === id) {
        const s = untrack(seam);
        if (s && wroteSince(ts, s, untrack(me))) setSeam(null);
        // More was new than the window held: its place is found as older turns are read in. Never in a window jumped to
        // (Find), which holds other turns than the ones it was taken over.
        else if (s?.cut !== undefined && !jumped && ts.length > 0) {
          const next = retakeSeam(ts, s, untrack(me), older);
          if (next !== s) setSeam(next);
        }
        if (!owed) return;
        if (owed.thread !== id) owed = null;
        else if (!live) owed = owed.dropped || Date.now() < owed.until ? { ...owed, dropped: true } : null;
        else if (owed.dropped) {
          takeReturned(owed, ts);
          owed = null;
        }
        return;
      }
      if (seamEarly !== id) setSeam(null);
      if (!known || !live || ts.length === 0 || (of && of !== id)) return;
      if (whole) seamTaken = id;
      seamEarly = whole ? null : id;
      setSeam(seamOf(ts, readBefore(id), untrack(me), older));
    },
  );
  const onSight = () => {
    const ts = untrack(laidTurns);
    const thread = untrack(() => props.id);
    owed = null;
    if (document.visibilityState === "hidden") return void (left = { thread, at: readAsLeft(ts) });
    const was = left;
    left = null;
    if (was?.thread === thread && was.at && !takeReturned(was, ts)) owed = { ...was, until: Date.now() + WAKES_MS, dropped: false };
  };
  whileShown(parked, () => {
    document.addEventListener("visibilitychange", onSight);
    return () => document.removeEventListener("visibilitychange", onSight);
  });
  // Kept again with the seam in: made anew with each piece that streams in, it would be drawn again as often.
  const turns = createMemo<Turn[]>((was) => keepTurns(was, withSeam(laidTurns(), seam())));
  // The pieces of the version that runs (`current`), whichever the reader looks at: whether a turn is open is that
  // version's, so an older version opened at a switcher neither hides a turn that streams nor opens one left behind.
  const currentPieces = createMemo(() => {
    const pieces = (window() as Window | undefined)?.pieces ?? [];
    const vs = versions();
    return vs.length > 0 ? pieces.filter((p) => shows(vs, current(), p.seq)) : pieces;
  });
  // Which failed turns are told at once (failureNews.ts): by the piece that ended each, after the thread first came live.
  // Seen as the window changes, and again as a notice is drawn, so a turn that began and failed in one push is judged
  // on the window that brought it.
  const news = failureNews();
  createEffect(
    // Out of sight it is not open: what fails meanwhile is history once it is back, so also what is still on its way
    // from the worker as it comes back (`windowFresh`).
    () => [parked() ? null : props.id, windowFresh() ? (window() as Window | undefined) : undefined] as const,
    ([id, w]) => news.see(id, w),
  );
  const tellFailure = (ended: number | null) => {
    news.see(props.id, windowFresh() ? (window() as Window | undefined) : undefined);
    return news.tell(ended);
  };
  const seqOf = (key: string) => Number(key.slice(1));
  const switches = createMemo(() => {
    const vs = versions();
    if (!vs.length) return new Map<number, Switcher>();
    return switchers(vs, version(), turns().filter((t) => t.kind === "me").map((t) => seqOf(t.key)));
  });
  // Only a discussion's first message carries a brief (a new discussion with Hive, or with the workspace's assistant
  // for a workspace role): the first of the member's turns, once the thread's start is on the device. Any later
  // message that happens to begin "Brief: " reads as it was written.
  const briefTurn = createMemo(() => {
    const w = window() as Window | undefined;
    if (!w || w.after !== 0 || !row()) return null;
    if (row()!.project && role()?.project_role !== "hive") return null;
    // The thread's first message, when it is the member's own written in the app (`mayCarryBrief`): a hub's or an
    // agent's that opened it carries none, nor one a channel brought in or a contact's, drawn as it came.
    const f = turns().find((t) => t.kind !== "ag" && !isSeam(t));
    return f?.kind === "me" && mayCarryBrief(f) ? f.key : null;
  });
  const name = () => cap(str(runsAs()?.name)) || (row()?.project ? "Hive" : str(m.workspace()?.assistant_name) || ASSISTANT_NAME);
  // The workspace's assistant's own thread: at Home, of no role. Only there is the assistant's picture worn. Read off
  // the thread's own row, so a Home role thread never wears it for a beat while its role row is still on its way.
  const assistantThread = () => !!row() && !row()!.project && !str(row()!.role);
  // A turn waiting in the queue for a slot is not running: what is written goes to it as a message (never a steer
  // into a turn that is not there), and its live end says why it waits instead of Thinking.
  const running = () => !!row() && runsNow(row()!);
  const queued = () => row()?.state === "queued";
  // Waiting in the queue while its node runs a turn of its own (`ranAhead.ts`): that turn streams, and Stop stops it
  // (`thread.interrupt`). Once it ends while the thread still waits, the wait is drawn again, with Cancel wait.
  // The seq of the open turn's start mark in that version, `null` with none open.
  const openSeq = createMemo(() => openTurnStart(currentPieces()));
  const liveEndKind = createMemo(() => liveEndOf(row(), running(), queued() && openSeq() !== null));
  const ranAhead = () => liveEndKind() === "ahead";
  const settled = () => row()?.state === "archived";
  // Fork from here (`thread.fork`): any thread the record has but a channel's conversation, settled ones too, cut at a
  // piece of the version shown (left out: all of it). The fork goes where its source is.
  const canFork = () => forkable(row());
  const forkAt = (upto?: number): ForkAt => ({ thread: props.id, project: str(row()?.project) || null, upto: upto ?? null, version: version() });
  const forkParent = () => forkedFrom(row());
  // The hub's, routines', views' and other agents' queued messages: drawn inline as their copies will be (pending.ts).
  // While a turn streams at the end, what waits for a later turn (`inlineNext`) is drawn in the thread's foot, folded
  // above the background group (QueuedNext.tsx), never between the turn and its live end; the rest (taken, or queued
  // while none streams) in the flow above the live end (`inlineCurrent`).
  const inlineQueued = createMemo(() => {
    const w = window() as Window | undefined;
    const ready = transcriptRead(w, turns().length);
    const state = str(row()?.state);
    const taking = turnTakes(row());
    const liveTurn = liveEndKind() !== "waiting" && (running() || ranAhead());
    // An open ask of its own blocks the thread: a turn that ends leaves what waits in the flow at once, none next.
    const blocked = blockedByAsk(props.id, [...m.asks(), ...m.asksAway().settled]);
    return inlinePendingFor(props.id, turns(), (row()?.queued as Row[] | undefined) ?? [], state, Date.now(), ready, w?.after ?? 0, taking, liveTurn, blocked, turnSince(row()), turnUnsaid(row()));
  });
  const inlineCurrent = createMemo(() => inlineQueued().filter((t) => !t.nextTurn));
  const inlineNext = createMemo(() => inlineQueued().filter((t) => !!t.nextTurn));
  // The thread's files, each in the turn that made or last changed it (deliverablePlacement.ts). Read again as a turn
  // ends and as a call that writes a file returns, so a new card stands in its turn at once, not 20s later.
  const fileCalls = createMemo(() => {
    const ts = turns();
    let n = 0;
    for (let i = ts.length - 1, seen = 0; i >= 0 && seen < 3; i--) {
      const t = ts[i]!;
      if (t.kind !== "ag") continue;
      seen++;
      for (const b of t.blocks) if (b.kind === "work") for (const it of b.items) n += settledWrites(it);
    }
    return n;
  });
  const threadFiles = useThreadDeliverables(
    tid,
    () => `${running()}|${fileCalls()}`,
    undefined,
    parked,
  );
  // The thread's renders (NI-W7), read again as a turn settles and as a call that starts, moves or stops one returns,
  // in a script too.
  const renderCalls = createMemo(() => {
    const ts = turns();
    let n = 0;
    for (let i = ts.length - 1, seen = 0; i >= 0 && seen < 3; i--) {
      const t = ts[i]!;
      if (t.kind !== "ag") continue;
      seen++;
      for (const b of t.blocks) if (b.kind === "work") for (const it of b.items) n += settledRenders(it);
    }
    return n;
  });
  const renders = useThreadRenders(
    () => props.id,
    () => `${running()}|${renderCalls()}`,
    parked,
  );
  let lastPlaced: FilesPlaced | undefined;
  const placed = createMemo(() => {
    const w = window() as Window | undefined;
    // Not before the turns are read in: a card drawn at the end a moment, then moved into its turn, would jump.
    const ready = transcriptRead(w, turns().length);
    const next = placeDeliverables(turns(), threadFiles.list(), { hasEarlier: !!w?.more });
    return (lastPlaced = keepPlacement(lastPlaced, ready ? next : { at: new Map(), loose: [], all: next.all }));
  });
  // Taken off the queue from its row: as the composer's Remove does.
  const removeQueued = (qid: string) => {
    droppedHere(qid);
    sendSaid("thread.queued_cancel", { thread: props.id, message: qid }, t("thread.pane.notUnqueued"));
  };
  const inlineRow = (t: () => InlineTurn) => {
    const remove = () => {
      const qid = t().qid;
      // Nor the opening of a project's setup: taken off, the setup never starts, whatever is connected after.
      if (row()?.project_setup === true && isSetupOpening(qid)) return undefined;
      // Not on a thread with no composer (a worker's, a helper's, a routine's): the reader cannot cancel its queue.
      return qid && !settled() && messageable() ? () => removeQueued(qid) : undefined;
    };
    // The same row once it can start, its words and mark changed in place.
    const held = () => setupHeld() && isSetupOpening(t().qid);
    return (
      <Show
        when={t().kind === "sys"}
        fallback={<AgentMessage turn={t() as Extract<Turn, { kind: "agent" }>} thread={props.id} messageable={messageable()} open={sysOpen(t().key)} onToggle={() => toggleSys(t().key, "data-q")} onRemove={remove()} queued waiting={!!t().qid} />}
      >
        <SystemMessage turn={(held() ? { ...t(), summary: SETUP_WAITING } : t()) as Extract<Turn, { kind: "sys" }>} icon={held() ? "i-clock" : undefined} thread={props.id} messageable={messageable()} open={sysOpen(t().key)} onToggle={() => toggleSys(t().key, "data-q")} onRemove={remove()} queued waiting={!!t().qid} />
      </Show>
    );
  };
  // The turn run ahead that a Stop is held against (`stopping.ts`): none once the thread is settled. For settling the
  // mark, `undefined` while the transcript is still read, which ends no turn.
  const activeOpenSeq = () => (settled() ? null : openSeq());
  const settledOpenSeq = () => {
    if (settled()) return null;
    const w = window() as Window | undefined;
    return !w || w.loading ? undefined : openSeq();
  };
  // Stop pressed and its interrupt on the way, for the live line and the composer alike (`stopping.ts`); the mark
  // goes once that turn ends or another starts. A turn run ahead is held by its start mark, so the thread going warm
  // or queued again under a follow-up's turn keeps it stopping until the node's end comes.
  const turnId = () => str(row()?.turn) || null;
  const stopping = () => isStopping(props.id, running(), turnId(), activeOpenSeq());
  const stop = () => void requestStop(props.id, turnId(), send, undefined, ranAhead() ? openSeq() : null);
  // A turn that streams now and can be stopped: the record's, one run ahead of the queue, or one stopped and not ended;
  // and one just sent for that has begun, the record's word of it a beat behind (`sentBegun`).
  const live = () => running() || ranAhead() || stopping() || sentBegun();
  // Not before the row is read: a pane opened again starts with no row, which is not a turn that ended.
  createEffect(
    () => (row() === undefined ? null : ([props.id, running(), turnId(), settledOpenSeq()] as const)),
    (state) => {
      if (state) settleStop(state[0], state[1], state[2], state[3]);
    },
  );
  const slotWait = useSlotWait(() => props.id, queued);
  // What the header's pal plays: a tool call while an action runs, the hop once its work is done.
  const acting = () => {
    const t = lastAg();
    const b = t?.live ? lastActive(t) : undefined;
    const it = b?.kind === "work" ? b.items[b.items.length - 1] : b?.kind === "agent" ? b.item : undefined;
    // Above a steer the node holds, with nothing after it yet: the action or subagent that still runs there.
    return (it?.kind === "action" && it.state === "running") || !!runningAbove(t);
  };
  const palState = () => palClip(row(), { needs: m.needsThread().has(props.id), acting: running() && acting(), done: str(outcome()?.state) === "done" });
  // The header's pal moves with the thread, calmly: it enters as the page opens, works while a turn runs, waits
  // with the member, celebrates work that finishes while they watch, and otherwise rests.
  const [entered, setEntered] = createSignal(false, { ownedWrite: true });
  let openedAs: PalClip | null | undefined = undefined;
  // Known once the thread is here, and the outcome it names with it: until then, done work may not read as done yet.
  const palReady = () => !!row() && (!str((row()?.outcomes as string[] | undefined)?.[0]) || outcome() !== undefined);
  onSettled(() => {
    const t = setTimeout(() => setEntered(true), ENTRANCE_MS);
    return () => clearTimeout(t);
  });
  const palMotion = (): PalClip => {
    const s = palState();
    // Out of sight it celebrates nothing: how the thread is as it comes back is how it opened.
    if (parked()) return (openedAs = undefined), s;
    openedAs = openedClip(openedAs, s, palReady());
    // Not known yet: whatever it shows now counts as how it opened, so nothing celebrates before it is known.
    return calmClip(s, openedAs === undefined ? s : openedAs, entered());
  };
  // The Desk (Desk.tsx): the owner's pal lives at the composer. Its place follows the thread's state, read as if the
  // entrance had played, so the owner walks to where it works at once and plays its entrance there.
  const deskClip = (): PalClip => {
    const s = palState();
    if (parked()) return (openedAs = undefined), s;
    openedAs = openedClip(openedAs, s, palReady());
    return calmClip(s, openedAs === undefined ? s : openedAs, true);
  };
  const ownerRole = () => str(role()?.name) || (row()?.project ? "hive" : "assistant");
  const owner = createMemo<OwnerPal>(() => ({
    role: ownerRole(),
    handle: str(row()?.handle) || null,
    hue: row()?.hue === undefined || row()?.hue === null ? null : Number(row()!.hue),
    harness: str(row()?.harness) || str(role()?.harness) || null,
    seed: palSeedOf(row(), ownerRole()) ?? null,
    glow: running(),
  }));
  // A new thread: nothing said yet, and it is loaded, so it is truly empty. One that takes no messages (a task thread
  // made with no first message) is new all the same: its owner and role show, not a bare page (deskState.ts).
  const fresh = () => emptyThread({ row: !!row(), running: running(), queued: queued(), turns: turns().length + inlineQueued().length + sentAhead().length, ask: !!attachedAsk(), window: window() });
  const desk = () => deskState(deskClip(), fresh(), queued());
  // The line beside the owner: the thought it is on, the action it runs, why it waits, Done, or what stopped it.
  const deskLine = () => deskStatus(desk(), lastAg(), row(), queued() ? slotWait().reason : "", (item) => (actionsTranslated() ? saidLabel(item) : item.text));
  // A role's own words under its pal on a new thread. A new discussion with Hive starts clean: its pal and name only.
  const purpose = () => {
    if (role()?.project_role === "hive" || (row()?.project && !role())) return "";
    return str(role()?.text).trim().split("\n")[0] ?? "";
  };
  const [wide, setWide] = createSignal(false, { ownedWrite: true });
  const [away, setAway] = createSignal(false, { ownedWrite: true });
  // Needs you, with a card in the thread to stand on: the owner climbs onto the last one.
  const perchOn = () => (desk() === "needs" ? (looseAsks()[looseAsks().length - 1] ?? null) : null);
  // A phone, upright or on its side (a finger on a screen with a phone's short side): the owner never stands at the
  // composer there.
  // (`window` here is the thread's window of pieces: the browser's is `globalThis`.)
  const [finger, setFinger] = createSignal(COARSE_MQL?.matches ?? false, { ownedWrite: true });
  const [screenAt, setScreenAt] = createSignal(screenSize(), { ownedWrite: true });
  whileShown(parked, () => {
    const on = () => {
      setFinger(COARSE_MQL?.matches ?? false);
      const was = screenAt();
      const now = screenSize();
      if (was.w !== now.w || was.h !== now.h) setScreenAt(now);
    };
    on();
    COARSE_MQL?.addEventListener("change", on);
    globalThis.addEventListener("resize", on);
    globalThis.addEventListener("orientationchange", on);
    return () => {
      COARSE_MQL?.removeEventListener("change", on);
      globalThis.removeEventListener("resize", on);
      globalThis.removeEventListener("orientationchange", on);
    };
  });
  const mobile = () => isMobileViewport({ phone: phone(), coarse: finger(), screenW: screenAt().w, screenH: screenAt().h });
  // The thread's end already says what stopped: the live end's Stuck line, or the last turn's failure notice (unless a
  // newer refusal with other words came after it, which only the Desk says). The rule is deskState.ts's.
  const errorAtEnd = () => threadErrorAtEnd({ stuck: ownLine()?.kind === "stuck", ahead: sentAhead().length, last: turns()[turns().length - 1], row: row() });
  // What the messages have room for over them: nothing under 44px of them; Jump to latest alone from 44; all of the Desk's
  // band and its fade from 72; the question docked at their top from 120 (the 72px it covers and two lines to read). A
  // phone's keys, or a phone on its side, leave them less, and what lay on them then washed out the header over them and
  // the composer under them. Told before the frame is drawn; with the room back it waits out the keys' slide, the composer
  // still on its way down over where it will stand.
  const [msgsRoom, setMsgsRoom] = createSignal(MSGS_ROOM.length, { ownedWrite: true });
  onSettled(() => {
    const el = scroller;
    if (!el || typeof ResizeObserver !== "function") return;
    let wait: (() => void) | undefined;
    const ro = new ResizeObserver(() => {
      wait?.();
      wait = undefined;
      // Out of the page (a thread kept out of sight), they have no height to tell.
      const h = el.offsetHeight;
      if (!h) return;
      const room = MSGS_ROOM.filter((px) => h >= px).length;
      if (room > msgsRoom()) wait = afterSlide(() => setMsgsRoom(room));
      else setMsgsRoom(room);
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
      wait?.();
    };
  });
  // The Desk's band covering the thread's foot (`deskCovers`): the thread's own scroll keeps clear of it (`msgs-over`,
  // a scroll padding as tall as the band), so what the keyboard's focus brings into view is never left under it. Jump to
  // latest alone in a wide pane's gutter covers nothing: no padding then.
  // Held as a memo (`deskOverFoot`, made once all it reads is: below).
  const deskOverAt = () =>
    !!row() &&
    msgsRoom() >= 2 &&
    deskCovers({ state: desk(), status: deskLine(), wide: wide(), mobile: mobile(), perched: !!perchOn(), composer: messageable(), away: away() && !detached(), errorAtEnd: errorAtEnd(), pals: !crafted() });
  // At rest in a narrow tablet or desktop pane, it steps into the composer; never on a phone.
  const restIn = () => restsIn({ state: desk(), wide: wide(), mobile: mobile(), composer: messageable() });
  // "Move to" (T11): one item in More, one window (`MoveTo.tsx`) listing Home and every open project. A refusal is said
  // in the window, never under the title.
  const [moving, setMoving] = createSignal(false, { ownedWrite: true });
  createEffect(
    () => props.id,
    (_, was) => void (was !== undefined && setMoving(false)),
  );
  // The title renamed in place: from the title itself or More's Rename. A refusal is said under it, in plain words.
  const [naming, setNaming] = createSignal(false, { ownedWrite: true });
  const [nameWhy, setNameWhy] = createSignal<string | null>(null, { ownedWrite: true });
  let titleH: HTMLHeadingElement | undefined;
  // Another thread opened: an edit open on this one is dropped, never saved onto the one opened.
  createEffect(
    () => props.id,
    () => {
      setNaming(false);
      setNameWhy(null);
      holdRestHeight(titleH, false);
    },
  );
  const startNaming = () => {
    setNameWhy(null);
    // A title wrapped to two lines keeps its height while its one-line field is open: the header does not shrink.
    holdRestHeight(titleH, true);
    setNaming(true);
    flush();
    const input = titleH?.querySelector<HTMLInputElement>("input.th-title-in");
    if (input) focusRename(input);
  };
  const endNaming = (id: string, how: RenameEnd) => {
    // Ended for a thread no longer on screen: nothing more to draw for it here. One going out of sight loses the focus as
    // it goes, which would save: its edit is dropped too, as with any thread left (`putAway` closes the field).
    if (id !== untrack(() => props.id) || untrack(parked)) return;
    setNaming(false);
    holdRestHeight(titleH, false);
    if (how.title)
      void sendRename(id, how.title).then((why) => {
        if (!why || id !== untrack(() => props.id)) return;
        // Drawn under the title and said at once by the app's announcer: no alert in the pane (it would keep it live).
        setNameWhy(why);
        announce(why, { urgent: true });
      });
    if (how.focus) {
      flush();
      giveFocusBack(titleH?.querySelector<HTMLElement>(".th-title-btn"));
    }
  };
  const wake = () => snoozedUntil(row(), now());
  const lastAg = createMemo(() => {
    const ts = turns();
    for (let i = ts.length - 1; i >= 0; i--) if (ts[i]!.kind === "ag") return ts[i] as Extract<Turn, { kind: "ag" }>;
    return undefined;
  });
  // The live end's turn is the version that runs (`current`): an older version opened at a switcher never feeds its
  // own last turn to it. The same turns when that version is the one opened.
  const liveAg = createMemo(() => {
    const ts = picked() === null || picked() === current() ? turns() : read(currentPieces(), props.id, { legacyChannel: legacyChannel() });
    for (let i = ts.length - 1; i >= 0; i--) if (ts[i]!.kind === "ag") return ts[i] as Extract<Turn, { kind: "ag" }>;
    return undefined;
  });
  const attachedAsk = () => str(row()?.ask) || null;
  // Sent and not in the transcript yet: drawn as sent at its end until its own copy comes (pending.ts).
  const health = useHealth();
  const nodeAway = () => {
    const r = row();
    return awayOf(r, r?.place ? the().row("place", str(r.place)) : null, health());
  };
  // Whether a message to the thread goes to a turn at once. A settled thread's open asks are kept apart (`asksAway`): one
  // of them that blocks still holds the message.
  const takesTurn = () =>
    takesNow(str(row()?.state), props.id, [...m.asks(), ...m.asksAway().settled], nodeAway(), projectArchivedOf(row(), m.projects()), hubHolds((row()?.queued as Row[] | undefined) ?? []));
  const sentAhead = createMemo(() => {
    const state = str(row()?.state);
    // Drawn again (another thread, a tab, a reload): until the transcript is read, nothing drawn as sent is matched to
    // a copy or let go of (pending.ts).
    const w = window() as Window | undefined;
    const ready = transcriptRead(w, turns().length);
    // The message the running turn took, or may be taking while the hub has not said (`turnTakes`), still queued while
    // the node takes it: drawn as sent, never as queued.
    const taking = turnTakes(row());
    const r = row();
    const queued = (r?.queued as Row[] | undefined) ?? [];
    // The command each member's queued message came with (`sent_with`): a first message sent with what it carries
    // knows its own row by it.
    const sentWith = r?.sent_with && typeof r.sent_with === "object" && !Array.isArray(r.sent_with) ? (r.sent_with as Row) : null;
    return pendingFor(props.id, turns(), queued, state, takesTurn(), Date.now(), ready, w?.after ?? 0, taking, sentWith, turnSince(r), turnUnsaid(r), turnFailedAt(r), waitCancelledAt(r));
  });
  // The newest turn failed on an account its person must verify, with nothing sent or running since: the card over the
  // composer, one to that turn (`VerificationCard`).
  const toVerify = createMemo(() => {
    const t = lastAg();
    if (!hasFeature("antigravity_verification") || !messageable() || !t || running() || queued() || sentAhead().length) return null;
    return turnFailure(t)?.verification ? t : null;
  });
  // The queued message the composer's strip leaves out, its copy in the transcript already. Read once `sentAhead` is: a
  // copy is the message's that just left the queue before it can be one's of the same words behind it (pending.ts).
  const aheadNow = (queued: Row[]) => {
    sentAhead();
    return aheadOfQueue(props.id, turns(), queued, Date.now(), turnTakes(row()), turnSince(row()), turnUnsaid(row()));
  };
  // The message drawn as sent that will be the discussion's first (`briefTurn`, before its copy comes): the first one
  // drawn, while the thread's start is on the device (or nothing of it is read yet: a new thread) and holds no message
  // yet, in a discussion that may carry a brief. Its brief is drawn as its copy's will be, never as boilerplate.
  const pendingBriefId = createMemo(() => {
    const ahead = sentAhead();
    if (!ahead.length) return null;
    const w = window() as Window | undefined;
    if (w && w.after !== 0) return null;
    if (turns().some((t) => t.kind !== "ag" && !isSeam(t))) return null;
    if (row()?.project && role()?.project_role !== "hive") return null;
    return ahead[0]!.id;
  });
  // The member's own messages the hub keeps past the transcript window on screen (`thread.member_messages`): a long
  // thread opened at its tail holds none of them until it is scrolled up. The first page is asked for as it opens, and
  // again once the window has moved past what that page answered for (a long turn, a line that started over at the tail,
  // a jump away); only while the thread's start is not on the device. Kept plain, never drawn.
  const remoteKey = () => `${props.id}|${version()}|${versions().map(versionKey).join(",")}`;
  let remote = blankRemote("");
  // Another thread or version: what was asked for the last one is let go of, and its late answers with it.
  const remoteNow = () => {
    const key = remoteKey();
    if (remote.key !== key) {
      remote = remotes.get(key) ?? blankRemote(key);
      remotes.set(key, remote);
    }
    return remote;
  };
  /**
   * Whether the hub's first page is to be asked for (again) as the window moves: the thread's start is not on the device,
   * and none came yet, the last failed on an earlier line, or the live window moved past the newest piece it answered
   * for. One that failed on this line is not asked for again until the next. A window jumped away never moves with the
   * thread: whether it fell behind is asked only as Up is pressed (`behind`).
   */
  const firstPageDue = (r: RemoteHistory, w: Window | undefined): boolean => {
    if (!w || !startUnloaded(w)) return false;
    if (r.failedLine !== null) return r.failedLine !== untrack(link);
    if (!r.loaded) return true;
    return !w.detached && w.after > r.coveredTo;
  };
  /** A window jumped away, and the thread written past what the hub's first page answered for. */
  const behind = (r: RemoteHistory, w: Window | undefined): boolean => !!w?.detached && r.ok && !hubGone(r) && (Number(untrack(row)?.last_seq) || 0) > r.coveredTo;
  /** Whether Up is to wait for a first page (again) before it reads what is held. */
  const stale = (r: RemoteHistory, w: Window | undefined): boolean => startUnloaded(w) && (r.firstInFlight || firstPageDue(r, w) || behind(r, w));
  /** One page from the hub, from the newest (`before` null) or older than a piece; a page already on its way is waited for. */
  const askRemote = (before: number | null): Promise<void> => {
    const r = remoteNow();
    if (r.inFlight) return r.inFlight;
    const args: Record<string, unknown> = { thread: props.id, version: version(), limit: REMOTE_PAGE };
    if (before !== null) args.before = before;
    // The thread's written tail as last heard, taken as it is asked: the hub moves it only once a piece is on disk, so
    // the page holds everything up to it. A piece written while the page is on its way is the window's, or the next page's.
    const askedAt = Number(untrack(row)?.last_seq) || 0;
    const p: Promise<void> = hubRead<MemberMessagesPage>("thread.member_messages", args)
      .then(
        (got) => {
          if (remote !== r) return;
          const page: RemoteHistoryMessage[] = [];
          for (const m of Array.isArray(got?.messages) ? got.messages : []) {
            const seq = Number(m?.seq);
            if (!Number.isFinite(seq) || typeof m?.text !== "string") continue;
            // Whether it may carry a brief, a block, links and a signature is read from where it came in and who wrote
            // it (`carries`): a channel's own message is recalled as its words.
            page.push({ seq, text: m.text, ...(typeof m.via === "string" && m.via ? { via: m.via } : {}), ...(typeof m.attached === "boolean" ? { attached: m.attached } : {}) });
          }
          const more = !!got?.has_more && typeof got?.next_before === "number";
          if (before === null) {
            r.firstMessageSeq = typeof got?.first_message_seq === "number" ? got.first_message_seq : null;
            const held = r.ok ? Math.max(-Infinity, ...r.messages.keys()) : -Infinity;
            const oldest = Math.min(Infinity, ...page.map((m) => m.seq));
            if (!more) {
              // Every one of them: what was held before is in it.
              r.messages = new Map(page.map((m) => [m.seq, m]));
              r.hasMore = false;
              r.nextBefore = null;
            } else if (r.ok && r.messages.size > 0 && oldest <= held) {
              // It reaches what was held: the older pages read before still follow on from it.
              for (const m of page) r.messages.set(m.seq, m);
            } else {
              // A gap between it and what was held: what was held is let go of, and paged again from here.
              r.messages = new Map(page.map((m) => [m.seq, m]));
              r.hasMore = true;
              r.nextBefore = got.next_before as number;
            }
            r.coveredTo = Math.max(r.coveredTo, askedAt, ...page.map((m) => m.seq));
            r.ok = true;
          } else {
            for (const m of page) r.messages.set(m.seq, m);
            r.hasMore = more;
            r.nextBefore = more ? (got.next_before as number) : null;
          }
          r.failedLine = null;
        },
        // A hub from before this read, or none reached: the history is what the device holds (and what came before),
        // and the hub is asked again only on a new line.
        () => {
          if (remote !== r) return;
          r.failedLine = untrack(link);
        },
      )
      .then(() => {
        if (before === null) r.loaded = true;
        if (r.inFlight === p) (r.inFlight = null), (r.firstInFlight = false);
      });
    r.inFlight = p;
    r.firstInFlight = before === null;
    return p;
  };
  // As the window moves (it opens at its tail, a long turn pushes it on, a line starts it over, a jump takes it away) the
  // first page is asked for when it is due. A short thread whose start is on the device asks nothing.
  // Never before the thread's first frame, nor while it is out of sight. On a memo: a piece streaming in moves nothing here.
  const firstPageWanted = createMemo(() => {
    const w = window() as Window | undefined;
    // Nor while the rest of the window is a moment behind (`hydrating`): it may hold the thread's start.
    const wanted = painted() && !parked() && messageable() && startUnloaded(w) && !w!.hydrating && status()?.line !== "offline";
    // Never the thread's tail: a window jumped away asks nothing as pieces come (Up does, once, if it fell behind).
    return wanted ? `${remoteKey()}|${w!.after}|${w!.detached ? 1 : 0}|${link()}` : "";
  });
  createEffect(firstPageWanted, (wanted) => {
    if (!wanted) return;
    const r = remoteNow();
    if (!r.inFlight && firstPageDue(r, untrack(window) as Window | undefined)) void askRemote(null);
  });
  /**
   * Before Up reads what is held: what is on its way waited for, then the first page asked for once more if it is still
   * due or the window jumped away fell behind. Never more than one ask per keypress.
   */
  const freshFirstPage = async (r: RemoteHistory) => {
    if (r.inFlight) await r.inFlight;
    if (remote !== r) return;
    const w = untrack(window) as Window | undefined;
    const unasked = !r.loaded && !hubGone(r);
    if (unasked || firstPageDue(r, w) || behind(r, w)) await askRemote(null);
  };
  // Each long paste's id in the messages Up has read, from one page to the next: one id with other words is another chip.
  const recalledPastes = new Map<string, string>();
  // The member's own messages here, oldest first, as the composer's Up and Down step through them (`composerHistory.ts`):
  // the transcript's, the hub's past the window on screen, those drawn as sent, those still queued; as they read, without
  // the ask, brief or lists they carry. Read only as those keys are pressed, never as turns stream in. Below the hub's
  // oldest page (`floor`) nothing is taken from the transcript alone while its start is not on the device: a window
  // jumped to may leave a gap there. Once its start is loaded, the transcript is whole.
  const historySource = (before: number | null): HistorySource => {
    const queued = (row()?.queued as Row[] | undefined) ?? [];
    const aid = attachedAsk();
    const r = remoteNow();
    const floor = startUnloaded(window() as Window | undefined) ? remoteFloor(r) : 0;
    const all = turns();
    return {
      thread: props.id,
      member: status()?.member,
      turns: floor > 0 ? all.filter((t) => t.kind !== "me" || !(seqOf(t.key) < floor)) : all,
      sentAhead: sentAhead(),
      queued,
      ahead: aheadOfQueue(props.id, all, queued, Date.now(), turnTakes(row()), turnSince(row()), turnUnsaid(row())),
      briefKey: briefTurn(),
      stripAsk: aid ? (raw) => stripAskContext(raw, aid) : null,
      remote: [...r.messages.values()],
      // Only a discussion's first message carries a brief (`briefTurn`): never a channel's thread, whose first message
      // came in from its contact.
      remoteBriefSeq: str((row()?.origin as Row | undefined)?.kind) !== "channel" && (!row()?.project || role()?.project_role === "hive") ? r.firstMessageSeq : null,
      before,
      named: recalledPastes,
    };
  };
  // While the thread's start is not on the device and the hub's first page is due, on its way, or behind a window jumped
  // away, what is held may miss the newest: Up waits for it (`moreHistory`). Once its start is loaded, what is held is whole.
  const composerHistoryPage = (): HistoryPage => {
    if (stale(remoteNow(), window() as Window | undefined)) return { items: [], oldestSeq: null };
    return collectThreadHistoryPage(historySource(null));
  };
  // What Up has yet to step to, from the hub (`Composer`'s `moreHistory`): `null` at once when there is nothing more, so
  // the key stays the field's own. `beforeSeq` null: the history as a whole, Up pressed before the first page came.
  const moreHistory = (beforeSeq: number | null): Promise<HistoryPage | null> | null => {
    if (!messageable()) return null;
    const w = window() as Window | undefined;
    const r = remoteNow();
    // Not read in yet: whether its start is on the device is not known.
    const unknown = !w || (w.loading && !startUnloaded(w));
    // The thread's start is on the device: the transcript is the whole history.
    const local = !unknown && !startUnloaded(w);
    if (beforeSeq === null) {
      if (local || (!unknown && !stale(r, w))) return null;
      return (async () => {
        await freshFirstPage(r);
        if (remote !== r) return null;
        // Read as it is now, never held back again: on a busy thread a page may be due once more already.
        const page = collectThreadHistoryPage(historySource(null));
        return page.items.length ? page : null;
      })();
    }
    // Nothing left to ask for: what is here already, if anything.
    if (local || (r.loaded && !r.inFlight && !stale(r, w) && (!r.ok || !r.hasMore || hubGone(r)))) {
      const page = collectThreadHistoryPage(historySource(beforeSeq));
      return page.items.length ? Promise.resolve(page) : null;
    }
    return (async () => {
      await freshFirstPage(r);
      // Pages of photos or briefs alone recall nothing: a few more are read for one keypress, never the whole thread.
      for (let pages = 0; ; pages++) {
        if (remote !== r) return null;
        const page = collectThreadHistoryPage(historySource(beforeSeq));
        if (page.items.length) return page;
        if (!r.ok || hubGone(r) || !r.hasMore || r.nextBefore === null || pages >= MORE_PAGES_PER_KEY) return null;
        await askRemote(r.nextBefore);
      }
    })();
  };
  // Another thread, or none: what this one's queue held is not looked back on when it is opened again.
  createEffect(
    () => props.id,
    (id) => () => forget(id),
  );
  // The thread's open asks that no turn drew: after its last turn, where it waits.
  // One dismissed while on screen stays mounted where it was, so its card repaints as dismissed (N1) instead of leaving:
  // kept for as long as this thread is open in the pane. So does one that may still take a part answered late. An ask
  // that ends any other way draws nothing (`AskCard`).
  let shownLoose: string[] = [];
  createEffect(
    () => props.id,
    (_, was) => void (was !== undefined && (shownLoose = [])),
  );
  const looseAsks = createMemo(() => {
    const drawn = new Set<string>();
    if (attachedAsk()) drawn.add(attachedAsk()!);
    for (const t of turns()) if (t.kind === "ag") for (const b of t.blocks) if (b.kind === "ask") drawn.add(b.ask);
    // The model lists asks newest to reach the member first (Inbox, `surfaced_at`); in the conversation they stand in the
    // order they were raised, so one passed on or released later keeps its place here.
    const raisedAt = (a: Row) => Number((a.raised as { at?: number } | undefined)?.at ?? 0);
    const open = m
      .asks()
      .filter((a) => a.thread === props.id && !drawn.has(str(a.id)))
      .sort((a, b) => raisedAt(a) - raisedAt(b) || Number(a.created_rev ?? 0) - Number(b.created_rev ?? 0))
      .map((a) => str(a.id));
    const now = new Set(open);
    const kept = shownLoose.filter((id) => !now.has(id) && !drawn.has(id) && staysDrawn(id));
    shownLoose = [...kept, ...open];
    return shownLoose;
  });
  // This thread's integration access requests (Integrations 8.2): each at the call that made it; an open one no call
  // drew stands after its last turn, as an ask does.
  const integrations = integrationRows();
  const requests = createMemo(() => {
    const calls: Array<{ key: string; at: number }> = [];
    for (const t of turns()) if (t.kind === "ag") for (const b of t.blocks) if (b.kind === "integration_request") calls.push({ key: b.key, at: b.at });
    const mine = integrations.requests().filter((r) => r.thread === props.id);
    const placed = placeRequests(calls, mine);
    return { at: placed.at, loose: placed.loose.filter((id) => mine.some((r) => r.id === id && requestOpen(r))) };
  });
  // ── Mode and live end (T3), the background group (T4), the head's word (ruling 33) and the unlisted line (S6) ──────
  // This thread's turn waits on another thread by its own action ("Waited for another thread", gap G6).
  const waitingByAction = createMemo(() => waitsByAction(liveAg(), running()));
  // A question for the member that holds the turn: only then does the head read "Waiting on you" (B15).
  // Only this thread's own asks: the ask a discussion was opened about (`row.ask`) holds its asker's turn, never this
  // thread's (ruling 33, B15).
  const askHoldsNow = createMemo(() => {
    const r = row();
    for (const a of m.asks()) if (a.thread === props.id && askHolds(a, r, running())) return true;
    return false;
  });
  // The background group's rows, the peer a question holds the turn on, and the other threads the turns and the row
  // name (`useTrayRows`): read from rows this pane watches itself, the helpers and peers the turns name and the thread
  // it waits on among them (on a working set asked for by id), so a fresh page names their titles and roles.
  const { watchedThreads, peerHolding, trayItems: threadTrayItems } = useTrayRows({ id: () => props.id, row, turns, jobs, running, waitingByAction, startedRows, started, children });
  const trayItems = createMemo<TrayItem[]>(() => {
    const items = [...threadTrayItems()];
    // Renders under way, and those waiting on the member's Approve (NI-W7): each scrolls to its card.
    items.push(...renderTrayItems(renders.list()));
    return trayOrder(items);
  });
  // A message sent that no turn has taken yet, while the thread's row still says it rests: what it waits on, for the head's
  // word and, where the turn will say what it does, for the thread's live end (`<Live>`). One reading of both, so the head
  // and the line under the message always say the same (pending.ts `sentWait`).
  const hubLine = useSync();
  const sentStage = createMemo(
    () => {
      const queued = (row()?.queued as Row[] | undefined) ?? [];
      return sentWait(queued, sentAhead(), aheadNow(queued), str(row()?.state), takesTurn(), hubLine());
    },
    // By its words too: they are the app's, so a language switch says them again.
    { equals: (a, b) => a.waits === b.waits && a.says?.kind === b.says?.kind && a.says?.line === b.says?.line && a.says?.text === b.says?.text },
  );
  const sentDue = () => sentStage().waits === "sending" || sentStage().waits === "starting";
  // A reply whose turn began before the message it answers is here: not drawn until it is (`replyEarly`).
  const earlyReply = createMemo(() => replyEarly(turns(), sentAhead(), sentDue()));
  // The turn of the message sent from here has begun in the transcript, and the thread's row does not say so yet.
  const sentTurnNow = createMemo<SentTurn | null>((was) =>
    sentTurn(was ?? null, {
      thread: props.id,
      rests: !!row() && !running() && !queued(),
      ended: str((row()?.last_turn as Row | null | undefined)?.turn),
      due: sentDue(),
      open: openSeq() !== null && liveAg()?.live === true,
      newest: turns().filter((t) => t.kind === "me").pop()?.key ?? "",
    }),
  );
  const sentBegun = () => sentTurnNow()?.begun === true;
  // The live end's one sentence (`liveEndSays`), for the kinds this pane draws as a line of their own: a question for
  // the member that holds the turn, Stuck, and a question to another thread. A turn held by a row of the background
  // group, and a thread at rest that waits on it, are said by the group's own line alone ("Waiting on N in the
  // background", `trayWaits`): no line in the flow and no live strip. Stopping and what the agent is doing stay the live
  // strip's (`Live`); a queued turn's is the slot's wait (`SlotWait`); a failed one is drawn where it failed.
  const liveSays = createMemo(() => {
    const r = row();
    const how = str((r?.last_turn as Row | null | undefined)?.how);
    return liveEndSays({
      stopping: stopping(),
      askHolds: askHoldsNow(),
      ended: queued() ? "queued" : how === "failed" ? "failed" : how === "interrupted" ? "stopped" : null,
      stuck: !!(r?.quiet as Row | null | undefined)?.stuck_at && running(),
      peer: peerHolding(),
      holding: trayHolding(trayItems()),
      running: live(),
      doing: "",
      // A render waiting on the member's Approve is no background work (its card asks, in Pre-flight).
      background: backgroundCount(),
    });
  });
  function backgroundCount(): number {
    return trayItems().filter((i) => !(i.kind === "render" && i.state === "open")).length;
  }
  const ownLine = () => {
    const k = liveSays()?.kind;
    return k === "you" || k === "stuck" || k === "peer" ? liveSays() : null;
  };
  // The turn waits on a sub-agent (the group's line says so) while a command of its own still runs: the command keeps its
  // live line, or nothing on screen would say it runs.
  const runsBeside = () => {
    const end = liveEnd(liveAg());
    const work = end && liveAg()?.blocks.find((b) => b.key === end.block);
    return work?.kind === "work" && work.items.some((i) => i.key === end!.item && i.kind === "action" && i.state === "running");
  };
  // The thread waits on its background group: the group's line says so, and nothing else at the live end does.
  const trayWaits = () => trayWaitsOn(liveSays(), backgroundCount());
  // What the group counts has come in (the thread's window live from the hub, its row, its tool calls, the threads it
  // started and opened: `startedLoaded` covers both lists, `openedRows`' among them): before that its count and its
  // wait are the pane opening, never said (`Tray`'s `ready`).
  const trayReady = () => trayReadyOf({ window: window() as Window | undefined, row: row(), jobs: jobsLoaded(), threads: startedLoaded() });
  const sentSays = () => (live() ? null : sentStage().says);
  // The head's one word (ruling 33).
  const word = () =>
    headWord({
      stopping: stopping(),
      askHolds: askHoldsNow(),
      stuck: !!(row()?.quiet as Row | null | undefined)?.stuck_at,
      queued: queued(),
      running: running() || sentBegun(),
      waits: setupHeld() ? "model" : sentStage().waits,
      lastHow: str((row()?.last_turn as Row | null | undefined)?.how) || null,
      settled: settled(),
    });
  // A tool call's output, opened from its line or its row in the group: the job sheet.
  const [jobOpen, setJobOpen] = createSignal<string | null>(null, { ownedWrite: true });
  createEffect(
    () => props.id,
    (_, was) => void (was !== undefined && setJobOpen(null)),
  );
  const openJob = (job: string) => setJobOpen(job);
  // A card of this thread, shown from its row in the group: brought into sight and given the focus.
  // Its turn may be outside the turns the virtual list draws: the thread is let go of its end and walked toward that
  // turn, a frame at a time, until the card is drawn (at most 40 frames).
  // A render's row in the background group: its card scrolled to the middle and focused (it stands at the flow's end).
  const showRender = (id: string) => {
    const el = scroller?.querySelector<HTMLElement>(`[data-render-key="${CSS.escape(id)}"]`);
    if (!el) return;
    follow.stuck = false;
    el.scrollIntoView({ block: "center" });
    // The card itself (never its first button, Cancel): a second Enter cancels nothing.
    el.focus({ preventScroll: true });
  };
  const showCard = (block: string) => {
    const at = turns().findIndex((t) => t.kind === "ag" && t.blocks.some((b) => b.key === block));
    if (at < 0 || !scroller) return;
    const reveal = (el: HTMLElement) => {
      el.scrollIntoView({ block: "center" });
      const target = el.querySelector<HTMLElement>("button, a[href], summary") ?? el;
      // A card that is itself a control (the phone's one link, `button.mc-link`) keeps its place in the Tab order.
      if (!target.matches("button, a[href], summary, [tabindex]")) target.setAttribute("tabindex", "-1");
      target.focus({ preventScroll: true });
    };
    endJump();
    follow.stuck = false;
    follow.upAt = performance.now();
    if (!away()) setAway(true);
    follow.watchEnd();
    const turn = turns()[at] as Extract<Turn, { kind: "ag" }>;
    openReceiptFor(turn.key, turn.blocks.find((b) => b.key === block));
    let tries = 0;
    const step = () => {
      const el = scroller?.querySelector<HTMLElement>(`[data-mc-key="${CSS.escape(block)}"]`);
      if (el) return reveal(el);
      if (!scroller || ++tries > 40) return;
      const { start, end, above, below, spacer } = list.span();
      const n = turns().length;
      // Where the turn should be, by the heights the list knows: in the room above what is drawn (past what the spacer
      // holds before the first turn: the room made for older history, what it took up), or below it.
      if (at < start) scroller.scrollTop = Math.max(0, Math.max(0, spacer - above) + (above * at) / Math.max(1, start));
      else if (at >= end) scroller.scrollTop = scroller.scrollHeight - below + (below * (at - end)) / Math.max(1, n - end) - scroller.clientHeight / 2;
      list.scrolled();
      requestAnimationFrame(step);
    };
    step();
  };
  const composerField = () => scroller?.closest(".th")?.querySelector<HTMLElement>(".cmp [contenteditable='true'], .cmp textarea") ?? null;
  const focusComposer = () => composerField()?.focus({ preventScroll: true });
  // Where the foot's two lists open: in it, or in a sheet where one whole row has no room there.
  const footRoom = createFootRoom({ pane: () => sectionEl, has: (line) => (line === "queued" ? inlineNext().length : trayItems().length) > 0 });
  // S6: a thread an agent or Pill opened, that no person has kept yet, says how to keep it above its messages.
  const opener = useRow("thread", () => str((row()?.origin as Row | null | undefined)?.thread) || null);
  const openerRole = useRow("role", () => str(opener()?.role) || null);
  // Whether this thread is a discussion an agent or Pill opened, the kind a pin or a reply lists, by the rule
  // `listedThread` lists by: Hive's role or none yet, never a hidden check-in, a dispatched worker, a helper or a task.
  const discussionFacts = () => {
    const r = row();
    const origin = r?.origin as Row | null | undefined;
    const roleId = str(r?.role);
    return {
      origin: str(origin?.kind),
      hidden: !!origin?.hidden,
      dispatched: str(origin?.kind) === "hub" && str((origin?.scope as Row | null | undefined)?.kind) === "item",
      helper: str((r?.parent as Row | null | undefined)?.as) === "helper",
      project: str(r?.project) || null,
      hive: !roleId || (str(role()?.id) === roleId && role()?.project_role === "hive"),
      setup: r?.project_setup === true,
    };
  };
  // A person wrote in it: the hub's `joined_at` (G15), a reply sent from this device (`noteJoined`), or the last turn.
  const joined = () => !!row()?.joined_at || joinedHere(props.id) || str((row()?.turn_by as Row | null | undefined)?.kind) === "member";
  const unlisted = createMemo(() => {
    const r = row();
    if (!r) return null;
    const project = str(r.project) || null;
    return unlistedLine({ ...discussionFacts(), pinned: r.pinned === true, joined: joined(), opener: cap(str(openerRole()?.name)) || (opener() ? "Hive" : ""), projectName: str(m.projects().find((p) => str(p.id) === project)?.name) });
  });
  // Pinned by the member: from the line's Pin or More. A thread nobody wrote in joins Discussions as it is pinned, and
  // leaves them as it is unpinned (gap G34); after a reply, Pin and Unpin say only that.
  let moreBtn: HTMLElement | undefined;
  const pin = (on: boolean) => {
    const keeps = !!row() && agentsDiscussion(discussionFacts()) && !joined();
    const fromLine = !!unlisted();
    // Said at once; a refusal says so in the same toast, as the row goes back.
    const said = toast(t(on ? (keeps ? "thread.pane.addedToDiscussions" : "thread.pane.pinned") : keeps ? "thread.pane.removedFromDiscussions" : "thread.pane.unpinned"));
    sendSaid("thread.pin", { thread: props.id, on }, t(on ? "thread.pane.notPinned" : "thread.pane.notUnpinned"), said);
    if (on && fromLine) requestAnimationFrame(() => moreBtn?.focus({ preventScroll: true }));
  };
  // Don't auto settle (`thread.set_auto_settle`): offered while the workspace settles quiet threads, on one its sweep
  // would settle (`auto_settle::listed`): never a routine's or a channel's, a hidden check-in, a helper, a thread tagged
  // for a contact or the member's assistant thread; in a project, one with no role or Hive's, or the member's own moved
  // in from Home in a workspace role with no outcomes (`movedIn`), never a task.
  const autoSettles = () => {
    const r = row();
    const ws = m.workspace();
    if (!r || typeof ws?.auto_settle_after_ms !== "number") return false;
    const f = discussionFacts();
    if (f.origin === "routine" || f.origin === "channel" || f.hidden || f.helper || r.assistant != null) return false;
    if (str(ws.assistant_thread) === props.id) return false;
    return !f.project || f.hive || movedIn(f.origin, r.outcomes, str((role()?.scope as Row | null | undefined)?.kind) === "workspace");
  };
  // Its own prompt cache (`thread.set_prompt_cache_ttl`), over its role's: offered while it runs on Claude Code, by its
  // own harness, its role's, or what new work starts on.
  const cacheOffered = () => hasFeature("token_efficiency_settings_ui") && !settled();
  const pickerData = usePickerData(m);
  const starts = useStartModel(m, () => (cacheOffered() || setupUnbegun(row())) && !!row() && ![row(), role()].some((r) => !!str(r?.harness) || !!str(r?.model)));
  // A new project's setup with nothing to run on yet (`setupWaits.ts`): said in its row and in the head.
  const setupHeld = createMemo(() => setupWaits(row(), role(), { model: starts.model(), bare: starts.bare() }));
  // The reply's sender, drawn from the frame the message is: a message sent to a thread at rest and on its way to its turn
  // (sending, starting, then running with nothing said yet) has its reply's head and live line under it at once, in the
  // reply's own place, so nothing under the message moves until the reply does. Never where no reply is coming yet: a
  // message queued, one waiting for the hub or for a model. Kept by the thread it is for (a pane may be given another).
  // Its copy may land before the thread's row says its turn runs, or after: it stays through either, until a turn ends.
  // The hub lost under it (`unsent`): it goes, its room with it, as the Offline bar comes in over the thread by about as
  // much, so the line under it stays near where it was; back with the hub. Refused: it goes with its message, whatever
  // the thread ends on (a fork may end on a message of the member's: `meBefore`, the last one before this send).
  let endedBefore = "";
  let meBefore = "";
  const senderAhead = createMemo<string | null>((was) => {
    const ts = turns();
    const last = ts[ts.length - 1];
    if (setupHeld()) return null;
    const { waits } = sentStage();
    const ended = str((row()?.last_turn as Row | null | undefined)?.turn);
    if (!live()) {
      const lastMe = last?.kind === "me" ? last.key : "";
      if (waits === "sending" || waits === "starting") {
        // As the send begins, once: its own copy may land while it still starts.
        if (was !== props.id || ended !== endedBefore) meBefore = lastMe;
        endedBefore = ended;
        return props.id;
      }
      if (waits !== null || was !== props.id || queued() || settled() || ended !== endedBefore) return null;
      return (lastMe && lastMe !== meBefore) || sentAhead().some((p) => p.taken && !p.steer) ? props.id : null;
    }
    // Its turn runs: until the first of the reply is here under the message, which brings its own.
    if (earlyReply() !== null) return props.id;
    if (was !== props.id || liveAg()?.live === true) return null;
    return sentAhead().length === 0 && last?.kind === "ag" ? null : props.id;
  });
  // What the reply is to run on, as its head says it; not said where the message tags a model of its own.
  const senderModel = () => {
    const last = turns()[turns().length - 1];
    const sent = sentAhead()[0] ?? (last?.kind === "me" ? last : undefined);
    if (((sent?.mentions as Row[] | undefined) ?? []).some((x) => x?.kind === "model")) return "";
    return modelWords(str(row()?.model) || str(runsAs()?.model) || null, m.models());
  };
  const caches = createMemo(() => cacheOffered() && !!row() && runsOnHarness(pickerData.index(), pickOf(row()), pickOf(role()), starts.model()) === CACHE_HARNESS);
  // ── The lineage (T6, T7, T9), a run opened as a thread (T8), and computer use (C3 to C8) ──────────────────────────
  // The address inside this thread: a run it started (`…/in/<run>`), and the lineage open for this visit (`…/lineage`).
  // Read from the screen shown, so a run or the phone's Lineage stays open while a move away waits on its thread.
  const here = () => {
    const s = shownScreen();
    return s.kind === "thread" && s.id === props.id ? s : null;
  };
  /** Whether the live address is still this thread's: what this pane may write over, never a move under way. */
  const addressed = () => {
    const s = place().screen;
    return s.kind === "thread" && s.id === props.id;
  };
  const runParam = () => here()?.run ?? null;
  const lineageAddr = () => !!here()?.lineage;
  const withoutLineage = () => ({ project: routeProject(), screen: { kind: "thread" as const, id: props.id, ...(runParam() ? { run: runParam()! } : {}) } });
  // The file beside this thread, if any (11.2): it and the lineage share the one side region, never both.
  // The file kept beside this thread, as the store has it.
  const besideKept = () => besideOf(props.id);
  // Two panes side by side share the one Deliverable Surface (`SharedSurfaceHost`): this pane draws its file only while
  // no other pane holds the surface, so the surface is never in two places and the other pane's file is never taken
  // from it without its close steps. One pane alone always draws its own.
  // Held by the other pane's thread, that is: a holder this pane just stopped drawing (its thread moved on to another)
  // is not the other pane, and the thread coming in keeps its own kept file.
  const heldBySibling = (h: { thread: string } | null) => {
    const sib = props.split?.sibling() ?? null;
    return !!h && !!sib && h.thread === sib && h.thread !== props.id;
  };
  const surfaceElsewhere = () => !!props.split && heldBySibling(surfaceHolder());
  // Nor out of sight: the one surface is let go of, as when the thread closes, and taken again as it comes back.
  const beside = () => (parked() || surfaceElsewhere() ? null : besideKept());
  const paneToken = {};
  createEffect(
    () => !!beside(),
    (on) => void (on ? holdSurface(props.id, paneToken) : releaseSurface(paneToken)),
  );
  onCleanup(() => releaseSurface(paneToken));
  // A file opened beside this pane while the other pane holds the surface: the other file's close steps run first (a
  // save, a question), and only once they say go on does this one show; they say stay, and this open is taken back,
  // never drawn. A pane that mounts beside one holding the surface (the split opened, a thread moved across) lets its own
  // kept file go instead of taking the other's.
  // A pane come back on screen is one that mounts (`null`: out of sight, neither with a file nor without).
  createEffect(
    () => (parked() ? null : !!besideKept()),
    (on, was) => {
      if (!on || !props.split) return;
      const h = untrack(surfaceHolder);
      if (!h || !untrack(() => heldBySibling(h))) return;
      if (was === undefined || was === null) return void leaveBeside(props.id);
      void Promise.resolve(leaveBeside(h.thread)).then((ok) => void (!ok && besideOf(props.id) && closeBeside(props.id)));
    },
  );
  /** The file beside the thread as the thread's list last read it (`deliverableRefreshKey`): "" while it is none of the thread's. */
  const besideRefresh = createMemo(() => {
    const t = beside()?.target;
    if (t?.kind !== "deliverable") return "";
    const r = threadFiles.list().find((d) => d.id === t.id);
    return r ? deliverableRefreshKey(r) : "";
  });
  /** The thread's files in the order it made them, for the one beside it: Expanded at its own address walks the same. */
  const fileWalk = createMemo(() => (hasFeature("deliverable_thread_stepper") ? filesInOrder(threadFiles.list()) : []));
  const fileStep = stepHold();
  const besideFiles = createMemo((): FileSiblings | null => {
    const t = beside()?.target;
    const all = fileWalk();
    const at = t?.kind === "deliverable" ? all.findIndex((d) => d.id === t.id) : -1;
    if (at < 0) return null;
    return {
      at,
      total: all.length,
      counted: !threadFiles.more(),
      name: all[at]!.name,
      before: all[at - 1]?.name,
      after: all[at + 1]?.name,
      onStep: (dir, by) => {
        const next = all[at + dir];
        if (!next) return;
        fileStep.put(dir, by, next.id);
        // Shown as this one is; from Compare in place, Expanded.
        const view = untrack(beside)?.view ? { view: "expanded" as const } : {};
        void openBeside(props.id, { target: { kind: "deliverable", id: next.id }, ...view }).then((ok) => void (ok || fileStep.drop()));
      },
      heldStep: fileStep.heldFor(all[at]!.id),
    };
  });
  // Find's linked results in the one side region (wiki engineering/in-thread-search §1.2): the lineage steps aside.
  const [findLinked, setFindLinked] = createSignal(false, { ownedWrite: true });
  // A metered session's screenshots (NI-P4), in the same side region: the session they are of, while it is live here.
  const screens = useThreadScreens(() => props.id);
  const [shotsOf, setShotsOf] = createSignal<string | null>(null, { ownedWrite: true });
  const shotsSession = () => screens().find((s) => s.id === shotsOf()) ?? null;
  // The thread's Deliverables and files (Wave N13) in the same side region: the lineage steps aside, as for Find's results.
  const [assetsOpen, setAssetsOpen] = createSignal(false, { ownedWrite: true });
  const layout = useThreadLayout({
    phone,
    searchOpen: () => (findLinked() && !beside()) || (!!shotsSession() && !beside()),
    assetsOpen: () => assetsOpen() && !beside(),
    visitOpen: () => !phone() && lineageAddr(),
    onVisitClosed: () => void (addressed() && replacePlace(withoutLineage())),
    fileOpen: () => !!beside(),
    closeFile: () => leaveBeside(props.id),
    parked,
  });
  /**
   * Opens what a sent Deliverable brief's chip names, as its card would: beside the thread where there is room, else
   * Expanded (a deliverable or a page); a kept attachment as a sent file opens.
   */
  const openBriefDeliverable = (d: BriefDeliverableTarget): void => {
    if (d.kind === "deliverable") return openDeliverable(props.id, d.id, layout.host);
    if (d.kind === "attachment") return void openKeptFile(props.id, d.id, d.name, messageable());
    if (!phone() && layout.host() >= 900) return void openBeside(props.id, { target: { kind: "page", page: d.id } });
    go({ project: place().project, screen: { kind: "deliverable", id: d.id, page: true } });
  };
  /** Which file is beside, as words: shown another way (Expanded in place, a revision, a note) it is the same mount. */
  const besideKey = createMemo(() => {
    const b = beside();
    return b ? targetKey(b.target) : null;
  });
  // The run the address names; an address the thread does not hold opens the thread itself, once its turns are read.
  const runNow = createMemo(() => (runParam() ? runAt(turns(), runParam()!) : null));
  // A run's screens above: each run it was started from, then the thread. Only its card holds the way (`path`), so it is
  // said here, on a phone's Lineage over the run too, and each run is named by its task: no row of the device's holds one.
  // Said again only when what it says changes, never on each sync of the turns.
  const runWay = createMemo(
    () => {
      const at = runNow();
      const run = runParam();
      if (!at || !run) return null;
      const address = (i: number) => (i === 0 ? runAddress(at.block, null) : (at.path[i]!.id ?? runAddress(at.block, null)));
      return { project: shownPlace().project, run, task: at.run.task || t("thread.pane.subAgent"), up: at.path.map((r, i) => ({ run: address(i), task: r.task || t("thread.pane.subAgent") })).reverse() };
    },
    { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );
  createEffect(runWay, (way) => {
    if (!way) return;
    const at = (run?: string): Place => ({ project: way.project, screen: { kind: "thread", id: props.id, ...(run ? { run } : {}) } });
    for (const r of [{ run: way.run, task: way.task }, ...way.up]) nameCrumb(at(r.run), r.task);
    return sayAbove(at(way.run), [...way.up.map((r) => ({ to: at(r.run) })), { to: at() }]);
  });
  // A run older than the pieces read so far: older pages are read until it is found or the thread's start is reached
  // (Review 1, P2-4); only then does the address fall back to the thread.
  const runLook = createMemo(() => {
    const w = window() as Window | undefined;
    // Not while a move away waits: its fallback writes the address.
    if (!runParam() || !addressed() || runNow() || !w || w.loading || w.hydrating) return "";
    return w.more ? `more:${w.after}` : "none";
  });
  createEffect(runLook, (look) => {
    if (look.startsWith("more:")) more();
    else if (look === "none") replacePlace({ project: routeProject(), screen: { kind: "thread", id: props.id, ...(lineageAddr() ? { lineage: true } : {}) } });
  });
  const openRun = (i: Inspecting) => {
    const at = turns().flatMap((t) => (t.kind === "ag" ? t.blocks : [])).find((b) => b.key === i.key);
    if (at?.kind !== "agent") return;
    go({ project: routeProject(), screen: { kind: "thread", id: props.id, run: runAddress(at, i.target) } });
  };
  const lineageOpen = () => layout.mode() !== "closed" || (phone() && lineageAddr());
  const lineage = useThreadLineage({ thread: () => props.id, row, turns, jobs, children: () => [...startedRows(), ...openedRows()], open: lineageOpen });
  const runLin = createMemo(() => {
    const at = runNow();
    return at ? runLineage(props.id, row(), at, at.path.length ? runStateOf(at.run) : runStateOf(at.run, at.block.item)) : null;
  });
  const shownLineage = (): ThreadLineage => runLin() ?? lineage;
  // A row that shows something inside the thread: over the pane the panel closes first.
  const showFromLineage = (target: LineageTarget, from: HTMLElement) => {
    if (layout.mode() === "over") layout.dismiss();
    void from;
    if (target.kind === "job") openJob(target.job);
    else if (target.kind === "block") {
      // A card of the thread itself: from a run's screen, back to the thread first.
      if (runParam()) go({ project: routeProject(), screen: { kind: "thread", id: props.id } });
      requestAnimationFrame(() => showCard(target.block));
    }
  };
  // From the phone's Lineage screen: Back first, and what the row shows only once the step back has landed (the address
  // no longer names the lineage, its popstate and hashchange already handled), then a task and a frame on, so a sheet
  // it opens (JobSheet) never sees that step as an address change that closes it.
  let fromLineageScreen: { target: LineageTarget; from: HTMLElement } | null = null;
  const showFromLineageScreen = (target: LineageTarget, from: HTMLElement) => {
    // The address is another screen's already (a thread's row pressed, the Lineage still drawn while that thread loads,
    // `useShown`): the step back would take that move back, and leave this row's to open on the next Back.
    if (!addressed()) return;
    fromLineageScreen = { target, from };
    goBack({ project: place().project, screen: withoutLineage().screen });
  };
  createEffect(lineageAddr, (open) => {
    const next = fromLineageScreen;
    if (open || !next) return;
    fromLineageScreen = null;
    setTimeout(() => requestAnimationFrame(() => showFromLineage(next.target, next.from)), 0);
  });
  const followFromLineage = () => {
    if (layout.mode() === "over") layout.dismiss();
  };
  // The Lineage control: on the desktop a toggle for the panel; on the phone a plain button that pushes "Lineage".
  const lineageControl = (run = false) => (
    <Show
      when={!phone()}
      fallback={
        <button type="button" class="ib lnc" aria-label={controlName(shownLineage().started())} title={t("thread.pane.lineage")} onClick={() => go({ project: routeProject(), screen: { ...withoutLineage().screen, lineage: true } })}>
          <Ic i="i-layers" />
        </button>
      }
    >
      <button
        type="button"
        class={layout.mode() !== "closed" ? "ib lnc on" : "ib lnc"}
        aria-label={controlName(shownLineage().started())}
        title={t("thread.pane.lineage")}
        aria-pressed={layout.mode() !== "closed" ? "true" : "false"}
        ref={(el: HTMLElement) => layout.control(el, run)}
        onClick={(e) => pressLineage(e)}
      >
        <Ic i="i-beside" />
      </button>
    </Show>
  );
  // ── Computer use (C3 to C8) ──
  // The machine whose screen this thread drives: the one whose lease holds or queues it (a thread in a cloud sandbox,
  // or on another machine, drives a machine through the hub), else the machine its newest step or lease names, else
  // the one it runs on.
  const machines = useSharedRows("node").rows;
  // A machine that went away keeps its last lease on its row: an online one that holds or queues the thread is taken first.
  const upNow = (id: string) => ((health()?.places as Row[] | undefined) ?? []).some((x) => x.kind === "node" && str(x.id) === id && x.up === true);
  const cuaNodeId = createMemo(() => {
    const leasing = machines().filter((n) => {
      const l = ((n.computer_use as Row | null | undefined)?.lease ?? {}) as Row;
      return str(l.holder) === props.id || (Array.isArray(l.queued) && (l.queued as unknown[]).map(str).includes(props.id));
    });
    const leased = leasing.find((n) => upNow(str(n.id))) ?? leasing[0];
    return str(leased?.id) || cuaRead().node || str(row()?.node) || null;
  });
  // The machine computer use is drawn from (`node` kept as its name: every part of 7.3 reads it).
  const node = useRow("node", () => cuaNodeId());
  // Driven from another place: its own machine's line says nothing of the machine it drives.
  const cuaElsewhere = () => !!cuaNodeId() && cuaNodeId() !== (str(row()?.node) || null);
  const machine = () => str(node()?.name) || cuaRead().machine;
  // "This computer" (CU 8; Hive's ruling on P2-6): never a phone and never a browser, which runs no node; only the
  // desktop app on the hub's own machine, for a thread on that machine. Any other is another machine.
  const hereMachine = useThisComputer(() => str(node()?.id));
  // The hold (P1-2): the node row's lease (who holds its desktop, who waits), else the newest lease entry in the
  // window. Compared by its words, so a row that moves on without changing the hold wakes nothing.
  const lease = createMemo(() => (settled() ? null : holdOf(leaseFromNode(node()?.computer_use, props.id), cuaRead().lease)), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
  const cuaActive = createMemo(() => lease()?.state === "active");
  const pipOn = () => ((node()?.cua as Row | null | undefined)?.pip_enabled as boolean | undefined) !== false;
  const cuaNodeUp = () => upNow(cuaNodeId() ?? "");
  const offline = () => (cuaElsewhere() ? !cuaNodeUp() : nodeAway()) || status()?.line === "offline";
  const reconnecting = () => status()?.line === "dialling";
  const [hiddenRaw, setHiddenRaw] = createSignal(typeof localStorage === "undefined" ? null : localStorage.getItem(HIDDEN_KEY), { ownedWrite: true });
  const previewHidden = () => hiddenSet(hiddenRaw()).has(props.id);
  const setPreviewHidden = (hide: boolean) => {
    const next = withHidden(hiddenRaw(), props.id, hide);
    setHiddenRaw(next);
    try {
      localStorage.setItem(HIDDEN_KEY, next);
    } catch {
      // A store that refuses: the choice holds for this page.
    }
  };
  // "Stop computer use": frees the screen and the turn goes on (`thread.cua_stop`). Kept by the hub for a machine that
  // is away (`queued_offline`): it reads "Stopping" until the machine is back, with CU's line under it, and does not
  // come back after 15 seconds.
  const [cuaStopping, setCuaStopping] = createSignal(false, { ownedWrite: true });
  const [stopWaits, setStopWaits] = createSignal(false, { ownedWrite: true });
  let stopTimer: ReturnType<typeof setTimeout> | undefined;
  // Keyed on a memo (P1-1): an effect re-runs whenever what it reads is written, compared or not, so a thread row or a
  // step that moves on never resets "Stopping"; only the hold's state changing does.
  const stopKey = createMemo(() => `${props.id}|${lease()?.state ?? ""}`);
  createEffect(stopKey, () => {
      clearTimeout(stopTimer);
      setCuaStopping(false);
      setStopWaits(false);
  });
  onCleanup(() => clearTimeout(stopTimer));
  const cuaStop = () => {
    if (cuaStopping()) return;
    setCuaStopping(true);
    // The machine it drives, so a thread driving another machine from here is stopped there.
    const on = cuaElsewhere() ? cuaNodeId() : null;
    const answer = (on ? send("thread.cua_stop", { thread: props.id, node: on }) : send("thread.cua_stop", { thread: props.id }))?.answer;
    void answer?.then(
      (a) => {
        if (!a.ok) {
          setCuaStopping(false);
          toast({ text: plainWords((a as { reason?: unknown }).reason, t("thread.pane.cuaNotStopped")), icon: "i-warn" });
          return;
        }
        if ((a.output as Row | undefined)?.queued_offline) return void setStopWaits(true);
        clearTimeout(stopTimer);
        stopTimer = setTimeout(() => !stopWaits() && setCuaStopping(false), RETRY_MS);
      },
      () => setCuaStopping(false),
    );
  };
  const cuaMember = useRow("member", () => status()?.member ?? null);
  const cuaOwner = () => hasFeature("cua_takeover") && takesCuaTakeover() && cuaMember()?.role === "owner" && !cuaMember()?.revoked;
  // Take over and Hand back: where the hub offers it, the machine takes it and is there, and the member is the owner.
  const cuaTakeover = createCuaTakeover({
    thread: () => props.id,
    node: createMemo(() => (cuaElsewhere() ? cuaNodeId() : null)),
    can: () => cuaOwner() && takeoverSupportedFromNode(node()?.computer_use) && !offline(),
    owner: cuaOwner,
    active: cuaActive,
    human: () => (lease() as { controller?: string } | null)?.controller === "human",
    here: hereMachine,
  });
  // The wait line: another thread has the screen, and this one waits its turn.
  const holder = useRow("thread", () => (lease()?.state === "queued" ? (lease() as { holder: string }).holder || null : null));
  const holderRole = useRow("role", () => str(holder()?.role) || null);
  const waiting = () => (lease()?.state === "queued" ? waitLine(holderName(holder(), holderRole(), (id) => peek("role", id)), (lease() as { position: number }).position) : "");
  // The recovery card (CU 3.6; Slice 6B): the newest step failed for want of access, or because computer use was off or
  // did not start, on the driven machine. The card is the shared access panel (`cua/CuaAccessPanel.tsx`), which
  // updates in place as the machine's state changes. Whether a step brings it is read as the step fails
  // (`recoverable`); from then it stays for that step, through Restart and Ready, until it is dismissed: a message sent
  // after the step (by its place in the transcript), "Ask the agent to try again", or a `computer_use` ask for the same
  // machine raised after it, whose own panel takes its place (6B + 6C ruling).
  const cuaPhase = createMemo(() => accessPhase(node() as Row | null | undefined, cuaNodeUp()));
  const [triedAfter, setTriedAfter] = createSignal("", { ownedWrite: true });
  const failedStep = createMemo(
    () => {
      if (settled()) return null;
      const steps = cuaRead().steps;
      const last = steps[steps.length - 1];
      return last && last.status === "failed" ? last : null;
    },
    { equals: (a, b) => a === b || (!!a && !!b && a.id === b.id && a.seq === b.seq && a.errorKind === b.errorKind) },
  );
  const [latched, setLatched] = createSignal("", { ownedWrite: true });
  createEffect(
    () => {
      const f = failedStep();
      return f && recoverable(f.errorKind, cuaPhase()) ? f.id : "";
    },
    (id) => void (id && setLatched(id)),
  );
  // The asks raised in this thread, by their place in the transcript, and their rows: read only while a step failed.
  const askPlaces = createMemo(
    () => {
      const out: Array<{ seq: number; id: string }> = [];
      if (!failedStep()) return out;
      for (const p of ((window() as Window | undefined)?.pieces ?? []) as unknown as Row[]) {
        const entry = p.entry as Row | undefined;
        const id = entry ? (str(entry.kind) === "ask" ? str(entry.ask) : "") : str((p.ask as Row | undefined)?.id);
        if (id) out.push({ seq: Number(p.seq) || 0, id });
      }
      return out;
    },
    { equals: (a, b) => a.length === b.length && a.every((x, i) => x.seq === b[i]!.seq && x.id === b[i]!.id) },
  );
  const askIds = createMemo(() => [...new Set(askPlaces().map((a) => a.id))], { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) });
  const placedAsks = useRowsOf("ask", askIds);
  const access = createMemo(() => {
    const f = failedStep();
    if (!f) return null;
    if (f.id !== latched() && !recoverable(f.errorKind, cuaPhase())) return null;
    if (triedAfter() === f.id) return null;
    if (turns().some((t) => t.kind === "me" && Number(t.key.slice(1)) > f.seq)) return null;
    const rows = new Map(placedAsks().map((a) => [str(a.id), a] as const));
    if (supersededByAsk(f.seq, f.node || str(node()?.id) || cuaNodeId() || "", askPlaces().map((a) => ({ seq: a.seq, ask: rows.get(a.id) })))) return null;
    return f;
  });
  // "Ask the agent to try again" took the card away with its own button: the keyboard goes on in the composer.
  const triedAgain = (step: string) => {
    const inCard = !!document.activeElement?.closest?.(".cua-rc");
    setTriedAfter(step);
    if (inCard) requestAnimationFrame(() => (sectionEl?.querySelector<HTMLElement>("#msg") ?? document.querySelector<HTMLElement>(".th:not([data-parked]) #msg"))?.focus({ preventScroll: true }));
  };
  // The pane's measures for the preview's form and the short-pane rule: its width (the panel beside it left out), the
  // room between the header and the foot, and the end gutter beside the reading column.
  const [paneRoom, setPaneRoom] = createSignal({ width: 0, room: 0, gutter: 0, band: { left: 0, width: 0, height: 0 } }, { ownedWrite: true });
  const [msgsBox, setMsgsBox] = createSignal({ top: 0, height: 0 }, { ownedWrite: true });
  let slotEl: HTMLDivElement | undefined;
  let sectionEl: HTMLElement | undefined;
  let unmeasured = false;
  const measurePane = () => {
    // Out of sight it has no measures: the ones it had stand until it is back.
    if (!sectionEl || !scroller) return;
    if (untrack(parked)) return void (unmeasured = true);
    const width = Math.max(0, sectionEl.clientWidth - sideWidth());
    const room = scroller.clientHeight + (slotEl?.offsetHeight ?? 0);
    // Laid out now for these reads: a turn shorter for this moment clamped the scroll here, kept for `onScroll`.
    follow.noteMeasure(scroller.scrollHeight);
    const gutter = slotEl ? Math.max(0, (width - slotEl.clientWidth) / 2) : 0;
    // The enlarged view's band (P1-3): from the slot row's top to the foot's top edge, across the pane alone (the side
    // region stays clear), in the slot row's own coordinates.
    const foot = sectionEl.querySelector<HTMLElement>(":scope > .th-foot");
    const slotTop = slotEl?.offsetTop ?? 0;
    // A foot that is not drawn (`.th-foot` hides while the background group is empty) has no offsetTop of its own: the
    // band then ends where the scroller does (Review 2, P2-B).
    const footTop = foot?.offsetParent ? foot.offsetTop : scroller.offsetTop + scroller.offsetHeight;
    const band = { left: -(slotEl?.offsetLeft ?? 0), width, height: Math.max(0, footTop - slotTop) };
    // Driven from here it lies over the foot too: what comes and goes there never moves the picture under the person.
    if (foot?.offsetParent && untrack(cuaTakeover.mine)) band.height += foot.offsetHeight;
    const was = paneRoom();
    if (was.width !== width || was.room !== room || was.gutter !== gutter || was.band.left !== band.left || was.band.width !== band.width || was.band.height !== band.height)
      setPaneRoom({ width, room, gutter, band });
    // The Turn Scrubber's rail stands beside the messages alone: from their top to their foot (Wave N13), Jump to latest's
    // band left out of it whether it is there or not, so the rail stays where it is as the band comes and goes (#49480).
    const box = msgsBox();
    const height = steadyHeight(scroller.offsetHeight, sectionEl.querySelector<HTMLElement>(":scope > .desk > .desk-band")?.offsetHeight ?? 0);
    if (box.top !== scroller.offsetTop || box.height !== height) setMsgsBox({ top: scroller.offsetTop, height });
  };
  // Measured once a frame, however often it is asked for (drawn, resized, another layout): read after what changed is
  // laid out, never in the middle of it, so the page is laid out once for it.
  let paneFrame = 0;
  const scheduleMeasurePane = () => {
    if (paneFrame) return;
    paneFrame = requestAnimationFrame(() => {
      paneFrame = 0;
      measurePane();
    });
  };
  onCleanup(() => {
    if (paneFrame) cancelAnimationFrame(paneFrame);
    paneFrame = 0;
  });
  onSettled(() => {
    scheduleMeasurePane();
    if (typeof ResizeObserver === "undefined" || !sectionEl) return;
    // Told after layout, before paint: measured at once (nothing to lay out again), so the band and the room are never
    // a frame behind a resize or a panel opened.
    const ro = new ResizeObserver(() => measurePane());
    ro.observe(sectionEl);
    if (scroller) ro.observe(scroller);
    // The slot row too: measured while empty (`:empty` hides it, its offsetLeft 0), it takes its place on the reading
    // column only once the preview mounts, which resizes neither the pane nor the scroller (a Tile stands out of flow).
    if (slotEl) ro.observe(slotEl);
    return () => ro.disconnect();
  });
  const layoutMode = createMemo(() => layout.mode());
  createEffect(layoutMode, () => scheduleMeasurePane());
  const coarse = () => typeof matchMedia !== "undefined" && matchMedia("(pointer: coarse)").matches;
  const lastStep = () => {
    const steps = cuaRead().steps;
    return steps[steps.length - 1]?.summary ?? "";
  };
  let scroller: HTMLDivElement | undefined;
  // A message just sent held at the top of the screen (promptAnchor.ts, below): read in the hot paths of the follow
  // (every scroll, every resize) and of the long list, so a plain variable, there before either is made.
  let anchor: PromptAnchor = IDLE;
  // Held at its end, let go of by the reader's own input alone, and put back there before a frame is drawn (follow.ts).
  const follow = createThreadFollow({
    scroller: () => scroller,
    list: () => list,
    detached: () => !!(untrack(window) as Window | undefined)?.detached,
    // A message just sent held at the top, or the room below it still drawn (promptAnchor.ts): never its end meanwhile.
    held: () => holds(anchor),
    // Its reply parked just past the fold: shorter for a moment, the end would clamp the scroll for good (`anchorLook`).
    parked: () => anchor.phase === "parked",
    // The page let go of the end itself (Find revealing a match, a card or a reading walked to, a row kept in place): a
    // prompt held at the top is let go of with it, its room left to ebb, so nothing streaming in puts the screen back.
    onLetGo: () => anchorLetGo(),
    streaming: () => untrack(live),
    still: () => untrack(parked) || lessMotion(),
    onStuckChange: (stuck) => {
      // The reader scrolled away from a prompt held at the top: let go of, the room below left to ebb as they read up.
      // Back down to the end of a reply parked below the fold: followed again, once past any room drawn again under it.
      if (!stuck && anchor.phase === "anchored") (anchor = anchorRelease(anchor, "ebb")), markAnchor();
      else if (stuck && anchor.phase === "parked") (anchor = anchorRelease(anchor, "ebb")), markAnchor();
      if (away() === stuck) setAway(!stuck);
    },
    onScrolled: () => {
      if (holds(anchor)) anchorSoon();
      // Parked: where the reader leaves the scroll, what a clamp is put back to (`anchorLook`; one was, by now: `parked`).
      else if (anchor.phase === "parked" && scroller) (anchorPrevTop = scroller.scrollTop), (anchorPrevView = scroller.clientHeight);
      // The reader's own scroll asks for older pieces again, however many were read in on their own. Ahead of the window's
      // top (turns still above those drawn) never for a window already asked from: a line down, or a page that failed,
      // would be asked for again on every scroll of a fling.
      if (own()) resetPager(pager, list.span().start > 0);
      earlier();
    },
    // A taller pane, or turns that got shorter, can leave the top of the thread on screen.
    onResize: () => {
      // Looked at before the frame is drawn: a pane grown taller (the composer cleared as it sends) clamps the scroll
      // short of the room as last drawn, put back here before it is seen. The room is no box the watch sees resize.
      // Parked, the turns can clamp it as well, shorter for a moment.
      if (holds(anchor) || anchor.phase === "parked") anchorLook();
      fill();
    },
  });
  const { own, follows, tall, endNow, toEnd } = follow;
  // It opens in OPEN_MS from its first turns, however long the rest of its window is behind them: counted from the whole of
  // it, a scroll no hand made (find in the page, a screen reader) was put back at the end for that much longer.
  let turnsIn: number | undefined;
  createEffect(
    () => (!window() || window()?.loading ? "none" : window()?.hydrating ? "newest" : "whole"),
    (has) => {
      if (has === "none") return void (turnsIn = undefined);
      turnsIn ??= performance.now();
      if (has === "whole") follow.opened(Math.max(OPEN_WHOLE_MS, OPEN_MS - (performance.now() - turnsIn)));
    },
  );
  // The thread's last child, marked for the sheets (`data-last`) as it is drawn, before anything here reads the page.
  const lastDrawn = lastMark(() => scroller);
  // Only the turns near the screen are drawn (a thread can hold thousands).
  const list = useVirtual({
    items: turns,
    key: (t) => t.key,
    scroller: () => scroller,
    atEnd: follow.atEnd,
    follow: follows,
    // A live reply updates its turn piece by piece: scrolled up, the list measures it once a frame, not once a piece.
    streaming: live,
    after: () => (window() as Window | undefined)?.after ?? 0,
    onDrawn: lastDrawn.mark,
    // The list keeping the turn read in place scrolled the thread: that scroll is not the reader's.
    onAdjust: follow.noteTop,
    // The list's own reads of how tall the turns are (its look lays the page out): a turn shorter for that moment (the
    // live line folded into its run of work, about to grow back) clamped the scroll then, never the reader scrolling up.
    onMeasure: follow.noteMeasure,
    // Each turn not drawn yet taken to be as tall as what it holds makes it (thread/turnHeight.ts), never one guess for
    // all: scrolling up through a long thread then draws turns near their place, with little for the spacer to take up.
    estimateItem: turnEstimator(),
    // What the spacer took up while scrolling is given back only with no finger or button on the thread.
    // A finger's lifting is heard on what it touched too (redrawn away meanwhile); one still unheard of after 4s is lifted.
    hand: follow.hand,
    // Older history still to read in, as a share of what the window holds: the spacer above makes room for it, so older
    // pieces read in while turns are above those drawn are taken up there (autoMore.ts asks for them ahead).
    away: () => untrack(parked),
    older: () => {
      const w = untrack(window) as Window | undefined;
      const held = w ? w.last - w.after : 0;
      return w?.more && !w.failed && w.after > 0 && held > 0 ? w.after / held : 0;
    },
  });
  const shown = createMemo(() => {
    const { start, end } = list.span();
    const early = earlyReply();
    const ts = turns().slice(start, end);
    return early === null ? ts : ts.filter((t) => t.key !== early);
  });
  // ── Prompt-to-Top (promptAnchor.ts) ──────────────────────────────────────────────────────────────────────────────
  // A message sent from this composer is put at the top of the screen with room below it for its reply, which unfolds
  // down into that room while the screen stays still; once the reply fills the screen, the screen parks and Jump to
  // latest is offered. Held in `anchor` (declared before the follow, which reads it).
  // The thread whose first look at what was drawn as sent is done: a pending bubble drawn after it is a new Send, and
  // it alone comes in with its entrance (`me-in`), never one already waiting as the thread opens.
  let primedFor: string | null = null;
  // The room is how far down the scroll may reach: an empty box the scroller holds out of the turns' flow (`.th-reach`,
  // its last child, canvas.css), never a box among the turns (whose last one the action rows are laid out by), nor the
  // scroller's padding (resizing it would be told to the resize watches again in the frame they answer). The turns grow
  // into it with nothing written. Its height is written on the box itself, never handed down to it: a pseudo element's
  // inherited height was kept a frame or more stale by WebKit 26 (its style not looked at again while its selector
  // still matched), so the scroll stood clamped short of the room and the prompt jumped. A box's own height is laid out
  // the frame it is written, in every engine, and restyles nothing else.
  let reachBox: HTMLDivElement | undefined;
  const markAnchor = () => {
    const el = scroller;
    if (!el) return;
    // On its way there still (`gliding`): held only once it is.
    const says = anchor.phase === "anchored" && follow.gliding() ? "gliding" : anchor.phase;
    if (says === "idle") el.removeAttribute("data-anchor");
    else if (el.dataset.anchor !== says) el.dataset.anchor = says;
    const box = reachBox;
    if (!box) return;
    if (anchor.reach === null) {
      if (box.hasAttribute("data-reach")) (box.removeAttribute("data-reach"), box.style.removeProperty("height"));
    } else {
      const reach = String(anchor.reach);
      if (box.dataset.reach !== reach) ((box.dataset.reach = reach), (box.style.height = `${reach}px`));
    }
  };
  // Where the turns end, the room's box left out (an out-of-flow box the scroller's height includes): from the last
  // child in the flow (its box and its margin, a negative one too, as the grid lays its row out), with the scroller's
  // own end padding, in the scroll's coordinates.
  const turnsEnd = (el: HTMLElement): number => {
    const origin = el.getBoundingClientRect().top + el.clientTop - el.scrollTop;
    const pad = Number.parseFloat(getComputedStyle(el).paddingBottom) || 0;
    for (let n = el.lastElementChild; n; n = n.previousElementSibling) {
      const st = getComputedStyle(n);
      if (st.display === "none" || st.display === "contents" || st.position === "absolute" || st.position === "fixed") continue;
      const r = n.getBoundingClientRect();
      const margin = Number.parseFloat(st.marginBottom) || 0;
      return Math.ceil(Math.max(r.bottom - origin, r.bottom + margin - origin + pad));
    }
    return Math.ceil((Number.parseFloat(getComputedStyle(el).paddingTop) || 0) + pad);
  };
  // The reader's messages drawn, oldest first: the list's own (`data-k`), then those drawn as sent (`data-pending`),
  // after the list. Never one sent with files and still uploading (`data-up`): no prompt to hold, nor the copy of one.
  const promptsDrawn = (el: HTMLElement) => [...el.querySelectorAll<HTMLElement>(":scope > article.me[data-k], :scope > article.me[data-pending]")];
  const promptKey = (a: HTMLElement) => a.dataset.pending ?? a.dataset.k ?? "";
  // How many of the reader's messages were drawn as the held prompt was first found (null: not yet): its copy, come
  // in its place, is the newest drawn from then on (`pickPrompt`). Looks that find none for `ANCHOR_WAIT_MS` let go
  // (timed, not counted in frames: a 120Hz screen draws twice as many in the same wait).
  let anchorSeen: number | null = null;
  let anchorMissSince = 0;
  // Where the scroll stood and how tall the scroller was at the last look: a scroller grown taller since, its scroll
  // clamped by the room sized for the shorter one, is told from the reader's scroll up (promptAnchor.ts `measure`).
  let anchorPrevTop: number | null = null;
  let anchorPrevView: number | null = null;
  // One look a frame, after layout: a reply growing into the room needs none (nothing moves), only to know once it
  // fills the screen (parked), or the room to ebb as the screen leaves it.
  let anchorFrame = 0;
  const anchorSoon = () => {
    if (anchorFrame) return;
    anchorFrame = requestAnimationFrame(() => {
      anchorFrame = 0;
      anchorLook();
    });
  };
  // Where the held prompt stands in the scroller's content (null: not drawn), its copy found in its place.
  const promptNow = (el: HTMLElement): number | null => {
    if (anchor.phase !== "anchored") return null;
    const drawn = promptsDrawn(el);
    const keys = drawn.map(promptKey);
    const k = pickPrompt(keys, anchor.key, anchorSeen) ?? (anchorSeen === null ? copyUnseen(keys, anchor.key, untrack(() => ({ ahead: sentAhead().map((p) => p.id), newest: newestAsked(), before: anchorBefore }))) : null);
    if (k === null) {
      anchorMissSince ||= performance.now();
      return null;
    }
    anchorMissSince = 0;
    if (anchorSeen === null || k === anchor.key) anchorSeen = keys.length;
    if (k !== anchor.key) anchor = { ...anchor, key: k };
    // Its own box, never its words' (they come in moving, `me-in`).
    const p = drawn[keys.lastIndexOf(k)]!;
    return p.getBoundingClientRect().top - el.getBoundingClientRect().top - el.clientTop + el.scrollTop;
  };
  const topPadOf = (el: HTMLElement) => (Number.parseFloat(getComputedStyle(el).paddingTop) || 0) + BREATH;
  // While the screen glides to the prompt: the room drawn for where it will stand (a phone's keyboard put away on the way
  // makes the screen taller, and the room with it), and where that is. Never drawn (refused, taken back): the end instead.
  const anchorNear = (): number | null => {
    const el = scroller;
    if (!el) return null;
    if (anchor.phase !== "anchored") return endOf();
    // Read first: it may give the anchor another key (its copy drawn in its place).
    const promptTop = promptNow(el);
    const step = anchorApproach(anchor, { view: el.clientHeight, promptTop, topPad: topPadOf(el) });
    anchor = step.next;
    if (step.hold === null && performance.now() - anchorMissSince > ANCHOR_WAIT_MS) {
      anchorMissSince = 0;
      anchor = anchorRelease(anchor, "drop");
    }
    markAnchor();
    return anchor.phase === "anchored" ? step.hold : endOf();
  };
  // Where the thread's end is for the scroll.
  const endOf = (): number | null => (scroller ? Math.max(0, scroller.scrollHeight - scroller.clientHeight) : null);
  // A glide's first frame, from far enough up a long thread that the turns at its end are not drawn: they are drawn first,
  // and it sets off a screen and a half above where it goes, among them (nearer, if it was), never over the spacer.
  const nearEnd = (to: () => number | null) => {
    const el = scroller;
    if (!el || list.span().below <= 0) return;
    const short = el.scrollHeight - el.clientHeight - el.scrollTop;
    list.tail(() => {
      const goal = to();
      return goal === null ? null : Math.max(0, goal - Math.min(short, Math.max(el.clientHeight * 1.5, 900)));
    });
  };
  // To the thread's end in one move, wherever the reader was (a Send held nowhere, Jump to latest).
  const glideToEnd = (o: { now?: boolean; done?: () => void } = {}) => follow.glide({ to: endOf, ready: () => nearEnd(endOf), ...o });
  const anchorLook = () => {
    const el = scroller;
    if (!el?.isConnected || untrack(parked)) return;
    if (!holds(anchor) && anchor.phase !== "parked") return;
    // Let go of the end by a writer that did not say so (`onLetGo` covers those that do): never put back from here.
    if (anchor.phase === "anchored" && !follow.stuck) return anchorLetGo();
    // On its way there: the room (`anchorNear`, asked by the glide), and the screen kept as far from it as it was.
    if (follow.gliding()) return follow.regrip();
    const promptTop = promptNow(el);
    const topPad = topPadOf(el);
    // Laid out now for these reads: told to the follow (`tall`), so a turn shorter for this moment is no scroll up.
    tall(el);
    const step = anchorMeasure(anchor, { view: el.clientHeight, scrollTop: el.scrollTop, height: turnsEnd(el), promptTop, topPad, prevTop: anchorPrevTop, prevView: anchorPrevView, hand: follow.scrolling() });
    anchor = step.next;
    // The room drawn first: the scroll may only stand where it reaches.
    markAnchor();
    if (step.scrollTo !== null) {
      el.scrollTop = step.scrollTo;
      // The page's own write, never the reader's scroll up (follow.ts `onScroll`).
      follow.noteTop(el.scrollTop);
    }
    // Parked too: the turn's end may grow the screen under it (`live`), put back from where it stood.
    anchorPrevTop = holds(anchor) || anchor.phase === "parked" ? el.scrollTop : null;
    anchorPrevView = holds(anchor) || anchor.phase === "parked" ? el.clientHeight : null;
    if (step.parked) {
      // The reply fills the screen: parked where it is, the rest of it below the fold, Jump to latest offered.
      follow.stuck = false;
      list.capture();
      if (!away()) setAway(true);
      follow.watchEnd();
    }
    // Its prompt not drawn: looked for again next frame, for a moment; never drawn (refused, taken back), let go of,
    // the room left to ebb.
    if (anchor.phase === "anchored" && promptTop === null) {
      if (performance.now() - anchorMissSince > ANCHOR_WAIT_MS) (anchor = anchorRelease(anchor, "ebb")), (anchorMissSince = 0), markAnchor();
      else anchorSoon();
    } else if (anchorOver()) {
      // Answered and at rest, its turn never seen to run: let go of as the turn's end does, from where this look put it.
      anchor = anchorLive(anchor, false, true);
      markAnchor();
      anchorSoon();
    }
  };
  // The newest message there was as the held one was sent (promptAnchor.ts `AnchorTurns.before`).
  let anchorBefore: string | null = null;
  const newestAsked = () => turns().filter((t) => t.kind === "me").pop()?.key ?? null;
  // Whether the held prompt's turn is over, told by its reply (`turnOver`): its start and its end can reach the page in one
  // update, and `live` never says it ran.
  const anchorOver = () =>
    anchor.phase !== "idle" &&
    untrack(() => anchorTurnOver(anchor, { running: live(), open: openSeq() !== null, turns: turns(), ahead: sentAhead().map((p) => p.id), before: anchorBefore }));
  // The end let go of while a prompt is held: the prompt let go of too, its room left to ebb as the screen leaves it.
  const anchorLetGo = () => {
    if (anchor.phase !== "anchored") return;
    anchor = anchorRelease(anchor, "ebb");
    markAnchor();
  };
  // Let go of now, its room with it: the screen goes where it goes anyway (Jump to latest, a window jumped to, another
  // thread, a Send that draws no bubble).
  const anchorDrop = () => {
    follow.stopGlide();
    if (anchorFrame) cancelAnimationFrame(anchorFrame);
    anchorFrame = 0;
    if (anchor === IDLE) return;
    anchor = anchorRelease(anchor, "drop");
    markAnchor();
  };
  // Whether the last message before the one just drawn as sent (`but`) has any of its reply: none while it is itself still
  // drawn as sent, nor with no reply's turn after it.
  const answered = (but: string | undefined) => {
    if (sentAhead().some((p) => p.id !== but)) return false;
    const ts = turns();
    for (let i = ts.length - 1; i >= 0; i--) {
      if (ts[i]!.kind === "ag") return true;
      if (ts[i]!.kind === "me") return false;
    }
    return true;
  };
  // A message sent from here and not held, its reply still to come (promptAnchor.ts `unanswered`): there until its turn is
  // seen to run, a newer reply is drawn, or another thread is. Never one given to a turn that runs already.
  let unheld: SentUnheld | null = null;
  const newestReply = () => untrack(() => lastAg()?.key ?? null);
  const sentUnheld = () => {
    if (!untrack(live)) unheld = { ag: newestReply() };
  };
  // Whether a message just drawn as sent goes to the top of the screen: read as it is drawn, for its entrance, and as the
  // thread is moved for it, for the hold. Never one given to a turn that runs, nor one sent before the page is told the
  // turn of the one before it runs (two in a row, a slow connection): given to that turn all the same, its reply coming
  // in above this one. One that was never held (`unheld`) is just as unanswered.
  const goesTop = (p: { id: string; steer?: boolean } | undefined): boolean =>
    untrack(() => !!p && !p.steer && !detached() && !live() && !anchorAwaits(anchor, answered(p.id)) && !anchorUnanswered(unheld, newestReply()));
  // The message just drawn as sent (`pnd<n>`) taken to the top of the screen in one move, from wherever the reader was, and
  // held there: never to the end first, then back up.
  const anchorOn = (key: string) => {
    anchorSeen = null;
    anchorMissSince = 0;
    anchorPrevTop = anchorPrevView = null;
    anchorBefore = untrack(newestAsked);
    anchor = anchorSend(anchor, key, untrack(live));
    follow.glide({ to: anchorNear, ready: () => nearEnd(anchorNear), withTurn: () => anchor.phase === "anchored", done: anchorLanded });
  };
  // There: held (or parked, a reply already past the screen), then let go of if its turn ended on the way.
  const anchorLanded = () => {
    if (anchor.phase !== "anchored") return;
    anchorLook();
    const was = anchor;
    anchor = anchorLive(anchor, untrack(live));
    if (anchor === was) return;
    markAnchor();
    anchorSoon();
  };
  createEffect(
    () => [live(), turnId()] as const,
    ([on, turn]) => {
      unheld = unheldAt(unheld, on, turn, newestReply());
      const was = anchor;
      // Ended before the screen got there: let go of once it has (`anchorLanded`).
      if (on || !follow.gliding()) anchor = anchorLive(anchor, on);
      if (anchor !== was) {
        markAnchor();
        anchorSoon();
      }
    },
  );
  // Another thread in this pane: nothing of this one's is held.
  createEffect(
    () => props.id,
    () => {
      unheld = null;
      anchorDrop();
    },
  );
  onCleanup(() => {
    if (anchorFrame) cancelAnimationFrame(anchorFrame);
    anchorFrame = 0;
  });
  // Before the look below: what comes or goes at the end by itself is marked first, so a held prompt is measured with it.
  onSettled(() => lastDrawn.watch());
  // The thread's own children come and go (the bubble drawn as sent taken away as its copy comes, drawn elsewhere in
  // the list): looked at before the frame is drawn, while a prompt is held, so its copy is held at the top from the
  // first frame it is in. A turn added or taken resizes nothing the resize watch is told of until a frame later.
  onSettled(() => {
    const el = scroller;
    if (!el || typeof MutationObserver === "undefined") return;
    const mo = new MutationObserver(() => {
      if (anchor.phase === "anchored") anchorLook();
    });
    mo.observe(el, { childList: true });
    return () => mo.disconnect();
  });
  // Older pieces, read in while the top of the thread is near the screen: as the reader scrolls up to it, and on
  // their own when the turns drawn leave it there (a long run of work folds into a few rows, shorter than the pane),
  // so the thread's opening message is never out of reach. Once per window, at most MAX_AUTO_PAGES times on their own
  // (autoMore.ts); Show earlier at the top asks for more whatever came before.
  const pager = newPager();
  createEffect(
    () => props.id,
    () => resetPager(pager),
  );
  const earlier = () => {
    // Out of sight its scroll reads as the top: nothing older is asked for until it is back.
    if (!scroller || untrack(parked)) return;
    const s = list.span();
    // Scrolled up, asked for ahead of the window's top while turns are still above those drawn (never while it follows
    // its end: a thread opening, a reply streaming in).
    // Nothing on its own while the thread is still opening (follow.ts): its turns are about to be laid out anew.
    const ahead = { above: s.above, view: scroller.clientHeight, held: follow.stuck, opening: follow.opening() };
    if (autoMore(pager, s.start, window() as Window | undefined, scroller.scrollTop, undefined, ahead)) more();
  };
  // Read after layout: a thread held at its end is put there first, so one that fills the pane asks for nothing.
  // While the thread is still opening, older pieces wait: one look again a moment later (`openFill`) asks for them once
  // it has opened, should the top of the thread still be near the screen then.
  let filling = 0;
  let openFill: ReturnType<typeof setTimeout> | undefined;
  const fill = () => {
    if (filling) return;
    filling = requestAnimationFrame(() => {
      filling = 0;
      // On its way to the end: older pieces are looked for from where it gets to (`onScrolled`), never from where it was.
      if (!scroller || untrack(parked) || follow.gliding()) return;
      if (follows()) endNow();
      if (follow.opening()) {
        const w = window() as Window | undefined;
        if (!openFill && w?.more && !w.loading && !w.failed) {
          openFill = setTimeout(() => {
            openFill = undefined;
            fill();
          }, 100);
        }
        return;
      }
      clearTimeout(openFill);
      openFill = undefined;
      earlier();
    });
  };
  onCleanup(() => {
    if (filling) cancelAnimationFrame(filling);
    filling = 0;
    clearTimeout(openFill);
    openFill = undefined;
  });
  createEffect(
    () => [window(), turns(), list.span().start] as const,
    () => fill(),
  );
  // Show earlier stays the one button while older pieces come, page after page: it says so and is not pressed again,
  // and keeps the focus. Between pages read in one after another it holds a moment, so it does not flicker back.
  // Older than something drawn: as a thread opens, the hub may answer before the device's own copy of it is read (nothing
  // held yet, all of it "older"), and "Loading earlier…" was then said of a thread only being opened.
  const loading = () => {
    const w = window() as Window | undefined;
    return !!w?.loading && w.more && w.pieces.length > 0;
  };
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  let idle: ReturnType<typeof setTimeout> | undefined;
  createEffect(loading, (on) => {
    clearTimeout(idle);
    if (on) setBusy(true);
    else idle = setTimeout(() => setBusy(false), 400);
  });
  onCleanup(() => clearTimeout(idle));
  const showEarlier = () => {
    if (busy() || loading()) return;
    resetPager(pager);
    more();
  };
  // The way to older turns goes once the first message is read in (or the top is scrolled away from): a focus in it
  // goes to the first turn drawn, not to the page.
  const hasEarlier = () => list.span().start === 0 && !!window()?.more;
  // Said by the app's announcer as older turns start to come, each time: a live region in the pane would keep it live
  // behind a modal, and a control drawn into it then (a banner come with a refused send) would never go inert.
  createEffect(
    () => hasEarlier() && busy(),
    (loading, was) => {
      if (loading && !was) announce(t("thread.pane.loadingEarlier"));
    },
  );
  let earlierBar: HTMLDivElement | undefined;
  let earlierFocus = false;
  const leftEarlier = (e: FocusEvent) => {
    if (e.relatedTarget) {
      earlierFocus = false;
      return;
    }
    // No next focus: the bar may be going with the focus in it; if it is still there, the focus simply left, unless
    // its button still holds it (the window lost the focus, not the bar: the reader switched app or tab).
    const bar = earlierBar;
    queueMicrotask(() => {
      if (bar?.isConnected && !(document.activeElement && bar.contains(document.activeElement))) earlierFocus = false;
    });
  };
  createEffect(hasEarlier, (on) => {
    if (on || !earlierFocus) return;
    earlierFocus = false;
    // Once the bar has left the page.
    queueMicrotask(() => {
      const active = document.activeElement;
      if (active && active !== document.body && active.isConnected) return;
      const first = scroller?.querySelector<HTMLElement>(":scope > [data-k]:not([aria-hidden])") ?? scroller;
      if (!first) return;
      // Focusable only to take this focus: once it leaves, a click inside the turn focuses what was clicked, not the turn.
      // Not on a blur that leaves it the active element: the window lost the focus, not the turn, and a turn made
      // unfocusable then would drop it to the page by the time the reader comes back.
      if (!first.hasAttribute("tabindex")) {
        first.setAttribute("tabindex", "-1");
        const drop = () => {
          if (document.activeElement === first) return;
          first.removeEventListener("blur", drop);
          first.removeAttribute("tabindex");
        };
        first.addEventListener("blur", drop);
      }
      first.focus({ preventScroll: true });
    });
  });
  // A link to a file a reply made that Words could not yet give its Files address (its machine or the thread's folder
  // not known when it was drawn): it goes to Files now (DELIVERABLES_UNIFIED_SPEC 2.5), or, where the path still can't
  // be made whole, beside the thread, read by the thread's own paths. A file's name set as code is text: nothing here.
  const openFile = (e: MouseEvent | KeyboardEvent) => {
    const t = e.target as Element | null;
    const a = t?.closest?.(`a[href^="${FILE_HASH}"]`);
    const target = a ? parseFileHash(a.getAttribute("href") ?? "") : null;
    if (!target) return;
    e.preventDefault();
    const at = filesPlaceOf(props.id, target.path, target.node);
    if (at) return go({ project: null, screen: { kind: "files", node: at.node, path: at.path } }, { via: "jump" });
    openBeside(props.id, { target: { kind: "node", node: target.node ?? threadNode(props.id), path: target.path, thread: props.id } });
  };
  // The newest message sent from this thread's composer, as last seen (the number of its `pnd` id, pending.ts counts
  // them up): only a newer one takes the reader to the end. One gone from what is drawn (its copy came) and an older
  // one still drawn are never taken for a new Send.
  let lastAheadN = 0;
  // Something the reader just did here that sends (an earlier message edited and sent again, Try again on a machine's
  // access; from the composer, a message that draws no bubble: a comment alone, one whose file still uploads): their own
  // say, as a Send from the composer is. Held at the end, Jump to latest gone, and put there.
  const sentHere = () => {
    setSeam(null);
    sentUnheld();
    toTheEnd();
  };
  // From the composer. `resent`: a steer refused because no turn runs any more, sent as a message instead (`Composer`):
  // the reader was taken to the end as it was sent, so nothing moves now, but it waits for a turn of its own, whatever
  // the page still says of the one that ended (`over`), and what is sent meanwhile is not held above its reply.
  const sentByComposer = (resent = false) => {
    if (!resent) return sentHere();
    unheld = untrack(live) ? { ag: newestReply(), over: untrack(turnId) } : { ag: newestReply() };
  };
  const toTheEnd = () => {
    // On a window jumped to, away from the live tail (Find), the end is the live tail's: back to it, as Jump to latest.
    if (detached()) return toLatest();
    // No bubble of its own drawn here to hold at the top: the end, as before, a prompt held before let go of.
    anchorDrop();
    follow.stuck = true;
    follow.upAt = -Infinity;
    // The reader's own say, as Jump to latest is: a click, a tap or a flick just before it (`own()`, 1.2s) no longer
    // counts, so a scroll the page makes as it sends (the composer shrinking, a band coming) never lets go of the end.
    follow.intent = -Infinity;
    if (away()) setAway(false);
    glideToEnd();
    follow.watchEnd();
  };
  // Sent while its files upload (`<UploadBubbles>`): drawn at the end as a message, so it grows the end too.
  const uploading = () => outgoingBubbles(props.id).length;
  /** The switch to this thread is over with the next frame, once its window is in (`marks`, for the bench). */
  const markShown = () => {
    if (untrack(parked) || marks.thread !== props.id || marks.shown !== 0 || !untrack(window)) return;
    requestAnimationFrame(() => {
      if (marks.thread === props.id && marks.shown === 0) marks.shown = performance.now();
    });
  };
  // Opened at its end, and kept there while it streams unless the reader scrolled up.
  createEffectAfter(
    // Everything drawn at the end of the thread grows it: the turns, what was sent and queued, the Desk's perch on an
    // ask, the live line and how it ends, the running row, what waits for a machine or a hand on the screen, the asks
    // for access and requests. Kept at the end through each of them while it follows.
    () => [turns(), sentAhead(), inlineQueued(), looseAsks(), perchOn(), desk(), placed(), live(), liveEndKind(), ownLine(), sentSays(), inlineCurrent(), inlineNext(), cuaActive(), waiting(), access(), requests(), senderAhead(), uploading()],
    () => {
      // Drawn just now: marked before a message just sent, or the end, is measured.
      lastDrawn.mark();
      // A message the reader just sent from here takes them to the end, wherever they were reading. One that only
      // comes into the transcript (a queued message the turn took, the copy of one sent a while ago, one sent from
      // another tab or device) moves nothing: at the end it is followed, scrolled up the screen stays where it is.
      let sent = false;
      // Only what this composer drew as sent (pending.ts `sentNow`, `steeredNow`: `pnd` ids). A `q` entry is a queued
      // message a turn took, drawn as sent until its copy comes: no Send of the reader's.
      let maxN = 0;
      for (const p of sentAhead()) if (p.id.startsWith("pnd")) maxN = Math.max(maxN, Number(p.id.slice(3)) || 0);
      if (maxN > lastAheadN) (follow.stuck = true), (sent = true), (lastAheadN = maxN), (follow.intent = -Infinity);
      // Sent from a window jumped to (Find): the end is the live tail's, as Jump to latest takes the reader there.
      if (sent && detached()) return toLatest();
      // Sent from here once the thread is primed, into a thread with no turn running: the message is held at the top of
      // the screen, its reply unfolding below it (promptAnchor.ts). Given to a turn that runs (a steer, or sent while
      // one streams): the end as before, the turn's live words above it and the message under them both in sight, and
      // any prompt held before let go of. What was drawn as sent as the thread opened is only gone to, as before.
      // Never for one kept out of sight: what was sent there from elsewhere is only gone to, as when a thread opens.
      if (sent && primedFor === props.id) {
        // They have caught up as they write, before the hub has it: New goes with the bubble, never with its copy.
        setSeam(null);
        const newest = sentAhead().find((p) => p.id === `pnd${maxN}`);
        if (goesTop(newest)) anchorOn(`pnd${maxN}`);
        else {
          anchorDrop();
          sentUnheld();
          glideToEnd();
        }
      }
      primedFor = untrack(parked) ? null : props.id;
      // Sent from here: the reader's own Send takes them to the end, whatever their hand was doing.
      if (follow.stuck) follow.upAt = -Infinity;
      // Held at the end again: Jump to latest goes, even when the end is already where the screen is (no scroll to say so).
      // Only that way: a let-go of the end is shown by what let go of it, in its own time (as the row kept in place does).
      if (follow.stuck && away()) setAway(false);
      // Never read here: this runs for every piece streamed in. Put at the end in the next frame, once; the reader's own
      // Send whatever their hand is doing (as the thread opens: any later Send glides there, above).
      if (scroller && !follow.gliding() && (sent || follows())) toEnd(sent);
      // Held at the top: looked at once the frame is laid out, for the reply filling the screen. Parked, only to let go of
      // a prompt whose turn is over and was never seen to run.
      if (!sent && (holds(anchor) || anchorOver())) anchorSoon();
      follow.watchEnd();
      markShown();
    },
  );
  let unfollow: (() => void) | undefined;
  onSettled(() => {
    // Back from its file Expanded (`#31183`): where the reader was, never the end. The end is let go of now, before the
    // first frame (Jump to latest offered), and the follow mounts without its forced end; the turn read is walked to
    // once the steps further down this pane are declared.
    const back = takeReading(props.id);
    if (back) {
      follow.stuck = false;
      follow.upAt = performance.now();
      if (!away()) setAway(true);
      follow.watchEnd();
    }
    unfollow = follow.mount({ end: !back });
    if (back) queueMicrotask(() => void toReading(back));
    return () => unfollow?.();
  });
  // ── Kept out of sight, and back (shell/keptPanes.ts) ──────────────────────────────────────────────────────────────
  // Where the scroll stands is read before the pane goes (an effect's first half runs before the page is written): a box
  // not laid out has none to read, and not every engine gives a box laid out again the scroll it had. Held at its end it
  // is put there again whatever it was, so nothing is read: a read here has the page styled and laid out in mid-switch.
  let stoodAt: number | null = null;
  createEffect(
    () => {
      const away = parked();
      if (away) stoodAt = !follow.stuck && scroller && scroller.clientHeight > 0 ? scroller.scrollTop : null;
      return away;
    },
    (away, was) => {
      if (was === undefined || away === was) return;
      if (away) return putAway();
      return comeBack();
    },
  );
  // Its file closed while the thread is out of sight (Expanded at its own address, closed there): what opened it goes
  // too, so a later file never closes onto it. Closed and back in one step counts as well.
  createEffect(
    () => ({ away: parked(), none: !besideKept() }),
    (now, was) => void (now.none && (now.away || was?.away) && sectionEl && dropOpener(sectionEl)),
  );
  const putAway = () => {
    // Nothing out of sight keeps the focus. The browser styles the whole page as it is let go of, so that is once, after
    // everything this switch writes and after the thread opened in its place took it if it does (`pageFocus`, parked.ts,
    // says it is free until then); still before the next key.
    queueMicrotask(() =>
      queueMicrotask(() => {
        const at = document.activeElement;
        if (untrack(parked) && at instanceof HTMLElement && sectionEl?.contains(at)) at.blur();
      }),
    );
    unfollow?.();
    unfollow = undefined;
    endJump();
    anchorDrop();
    unheld = null;
    primedFor = null;
    // What was open for this visit alone. A sheet left open would stand over the thread that takes its place.
    setMoving(false);
    setNaming(false);
    setNameWhy(null);
    holdRestHeight(titleH, false);
    setJobOpen(null);
    setShotsOf(null);
    setFindLinked(false);
    for (const p of sectionEl?.querySelectorAll<HTMLElement>("[popover]") ?? []) if (p.matches(":popover-open")) p.hidePopover();
    // Nothing plays on out of sight, as nothing did once the thread was taken down.
    for (const m of sectionEl?.querySelectorAll<HTMLMediaElement>("audio, video") ?? []) if (!m.paused) m.pause();
  };
  const comeBack = () => {
    // Its place is the one it was left at, by whatever way it is come back to: one kept for Back is that same place.
    takeReading(props.id);
    // Nothing of the pane is read here, nor in the frame's own callbacks: it is laid out once, by the frame itself, and
    // every watch on its size (the pane's measures, the dock, the list, the follow, which puts a thread held at its end
    // there) is told after that, before the frame is painted. The first of them, made first, puts the scroll back.
    let first: ResizeObserver | undefined;
    if (scroller && !follow.stuck && stoodAt !== null && typeof ResizeObserver !== "undefined") {
      const el = scroller;
      const top = stoodAt;
      first = new ResizeObserver(() => {
        first?.disconnect();
        if (follow.stuck || own()) return;
        if (Math.abs(el.scrollTop - top) > 1) el.scrollTop = top;
        follow.noteTop(el.scrollTop);
      });
      first.observe(el);
    }
    unfollow = follow.mount({ end: false });
    markShown();
    // Sized while it was away (its box is laid out all the while, thread-lineage.css): measured once it is on screen.
    if (unmeasured) scheduleMeasurePane();
    unmeasured = false;
    // The dock and the Outline's mark are read last (made last), the scroll where it stays: never drawn as they were left.
    let last: ResizeObserver | undefined;
    if (scroller && typeof ResizeObserver !== "undefined") {
      last = new ResizeObserver(() => {
        last?.disconnect();
        readDock();
        if (untrack(railOn) || untrack(outlineOpen)) readActive();
      });
      last.observe(scroller);
    }
    return () => {
      first?.disconnect();
      last?.disconnect();
    };
  };
  // A pushed screen over the thread (a run opened as a thread, the phone's "Lineage"): the thread's own parts stay
  // mounted under it, hidden, so its place in the flow and what it watches are kept for Back.
  const covered = () => !!runNow() || (phone() && lineageAddr());
  /** Not to be seen: covered by a screen of its own, or kept out of sight (`parked`). What only shows there is unmade in both. */
  const hidden = () => covered() || parked();
  // ── Find (wiki engineering/in-thread-search, Wave F) ──────────────────────────────────────────────────────────────
  const frame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
  /** Waits a frame at a time until `done` holds, the step is let go of, or `ms` pass. */
  const until = async (done: () => boolean, live: () => boolean, ms = 10_000) => {
    const end = performance.now() + ms;
    while (live() && performance.now() < end) {
      if (done()) return true;
      await frame();
    }
    return done();
  };
  /** How far under where a landing puts it (`under`, from the pane's top) an element is, on screen now. */
  const offOf = (el: Element, under: number) => el.getBoundingClientRect().top - (scroller?.getBoundingClientRect().top ?? 0) - under;
  /**
   * A landing held for this frame: what grew since is first made up for by the list (`landed`), and only what is still
   * out is written to the scroll. The other way round both made up for the same growth, and the pane swung past its place
   * and back. False: the scroll was moved.
   */
  const holdAt = (find: () => Element | null, under: () => number) => {
    if (!scroller) return true;
    const before = scroller.scrollTop;
    list.landed();
    for (let n = 0; n < 4; n++) {
      const el = find();
      const off = el ? offOf(el, under()) : 0;
      if (Math.abs(off) <= 1) break;
      const was = scroller.scrollTop;
      scroller.scrollTop = was + off;
      // An end of the thread: as near as it goes.
      if (Math.abs(scroller.scrollTop - was) < 1) break;
      follow.noteTop(scroller.scrollTop);
      list.landed();
    }
    return Math.abs(scroller.scrollTop - before) < 1;
  };
  /**
   * Brings turn `at` to the screen and gives its node: the list draws it there and puts it in its place before the frame
   * is drawn (`list.bring`), so no turn on the way is ever seen. `under`: how far below the pane's top its own is to be.
   */
  const walkTo = (at: number, key: string, live: () => boolean, under: () => number = () => findTop() + 16) =>
    new Promise<HTMLElement | null>((res) => {
      // Already on screen (the newest match, as the query is typed): nothing moves, and a live thread stays held at
      // its end (Review 1 P2-4).
      const shown = scroller?.querySelector<HTMLElement>(`[data-k="${CSS.escape(key)}"]`);
      if (shown && scroller) {
        const r = shown.getBoundingClientRect();
        const box = scroller.getBoundingClientRect();
        if (r.bottom > box.top && r.top < box.bottom) {
          // The turn an earlier jump landed on no longer holds the screen: this is where the reader went since.
          if (!follow.stuck) list.landed(null);
          return res(shown);
        }
      }
      follow.stuck = false;
      follow.upAt = performance.now();
      if (!away()) setAway(true);
      follow.watchEnd();
      let tries = 0;
      const step = () => {
        if (!live() || !scroller) return res(null);
        const el = scroller.querySelector<HTMLElement>(`[data-k="${CSS.escape(key)}"]`);
        if (el) return res(el);
        // Turns read in above meanwhile move it along the list: found by its key again.
        const i = turns()[at]?.key === key ? at : turns().findIndex((t) => t.key === key);
        const to = i < 0 ? null : list.bring(i, (turn) => offOf(turn, under()));
        if (to) return res(to);
        // The pane not laid out yet, or the turn not there: the next frame.
        if (++tries > 60) return res(null);
        requestAnimationFrame(step);
      };
      step();
    });
  // ── Back from the file Expanded (`#31183`) ──────────────────────────────────────────────────────────────────────
  /** Where the reader is, scrolled up: the first turn whose foot is below the pane's top. At the end: null. */
  const readingNow = (): Reading | null => {
    const el = scroller;
    if (!el || follow.stuck || (untrack(window) as Window | undefined)?.detached) return null;
    const box = el.getBoundingClientRect();
    for (const n of el.querySelectorAll<HTMLElement>("[data-k]:not([aria-hidden])")) {
      const r = n.getBoundingClientRect();
      if (r.bottom > box.top + 1) return { key: n.dataset.k!, offset: r.top - box.top, top: el.scrollTop, at: Date.now() };
    }
    return null;
  };
  // A file opened Full screen from its card, or from anywhere else in the thread, comes back to that card (Wave N9e): the
  // place is kept as it is for one Expanded from beside the thread, which says so itself. So does an ask of the thread
  // read in full, by any way in (Read it all, what it shows, +N, a page it brings). The first pane's alone: the address,
  // and so Back, is that pane's thread.
  whileShown(parked, () =>
    onLeave((next) => {
      const sc = next.screen;
      if (secondPane()) return;
      if (sc.kind === "deliverable") keepForBack(props.id, readingNow(), (s) => s.kind === "deliverable" && s.id === sc.id);
      else if (sc.kind === "needs" && sc.ask) keepForBack(props.id, readingNow(), (s) => s.kind === "needs" && s.ask === sc.ask);
    }),
  );
  /**
   * The thread mounted again where the reader left it, its end already let go of (`onSettled`): its turns read in, the
   * list walked to the turn that was at the top, and that turn put back where it was. A turn no longer in the
   * thread's window takes the scroll as it was; none at all, the end.
   */
  const toReading = async (r: Reading) => {
    const live = () => !!scroller?.isConnected;
    await until(() => {
      const w = untrack(window) as Window | undefined;
      // Whole: the turn read may be above the newest turns a window first comes with (`hydrating`).
      return !!w && !w.loading && !w.hydrating && untrack(turns).length > 0;
    }, live, 4000);
    const el0 = scroller;
    // The reader's own scroll meanwhile stands.
    if (!live() || !el0 || follow.stuck || own()) return;
    const i = (untrack(turns) as unknown as TurnLike[]).findIndex((t) => t.key === r.key);
    if (i < 0) {
      if (untrack(turns).length === 0) return toTheEnd();
      el0.scrollTop = r.top;
      follow.noteTop(el0.scrollTop);
      return list.scrolled();
    }
    el0.scrollTop = r.top;
    follow.noteTop(el0.scrollTop);
    list.scrolled();
    if (!(await walkTo(i, r.key, live, () => r.offset))) return;
    // Put back, and held there while the turns around it are measured and drawn (a narrower pane, an iPad, wraps them
    // taller than guessed): frame by frame until it has held still a moment, the reader takes it, or it is let be.
    const until0 = performance.now() + READING_SETTLE_MS;
    let still = 0;
    while (live() && !follow.stuck && !own() && performance.now() < until0 && still < READING_STILL_FRAMES) {
      const at = () => scroller!.querySelector<HTMLElement>(`[data-k="${CSS.escape(r.key)}"]`);
      if (!at()) break;
      still = holdAt(at, () => r.offset) ? still + 1 : 0;
      await frame();
    }
  };
  const piecesHold = (hit: FindHit) => {
    const w = untrack(window) as Window | undefined;
    return !!w && hitLoaded(w.pieces, hit);
  };
  /**
   * `locate`s still running, counted: while any is, the pane at the end never says so (`reading`). The jump it asked for
   * lands before the list is walked to it (`walkTo` puts the pane away from the end), and a `null` in between would
   * let go of the anchor the jump set, cutting the hit out of the window. Counted, so one let go of (a later match
   * stepped to) never ends another's span early; a locate that ends without walking anywhere says `null` then.
   */
  const [locating, setLocating] = createSignal(0, { ownedWrite: true });
  /** A hit on screen: its pieces read in (a jump away from the live tail when far), its version shown, its fold opened, the list walked to its turn. */
  const locate = async (hit: FindHit, live: () => boolean): Promise<Element | null> => {
    endJump();
    setLocating((n) => n + 1);
    try {
      return await locateHit(hit, live);
    } finally {
      setLocating((n) => n - 1);
    }
  };
  const locateHit = async (hit: FindHit, live: () => boolean): Promise<Element | null> => {
    if (hit.version != null && untrack(versions).length && untrack(version) !== hit.version) setPicked(hit.version);
    if (!piecesHold(hit)) {
      follow.stuck = false;
      follow.watchEnd();
      jumpTo(hit.seq);
      // This jump's own end (Review 1 P2-5): a failure an earlier jump left on the window ends nothing until this one
      // is seen asked (`jumping`) and over.
      let seen = false;
      const asked = untrack(window);
      await until(() => {
        const w = untrack(window) as Window | undefined;
        if (w?.jumping === hit.seq) seen = true;
        // No line to read on: it cannot land now (Review 2 Minor 2), said at once rather than after the wait.
        if (untrack(status)?.line !== "open" && !piecesHold(hit)) return true;
        return jumpSettled(w, piecesHold(hit), seen, freshSince(asked as Window | undefined, w)) !== "waiting";
      }, live);
      if (!live() || !piecesHold(hit)) return null;
    }
    await frame();
    if (!live()) return null;
    const ts = untrack(turns) as unknown as TurnLike[];
    const i = turnFor(ts, hit);
    if (i < 0) return null;
    const t = ts[i]!;
    const fold = foldFor(t, hit);
    if (fold?.kind === "sys" && !untrack(() => sysOpen(fold.key)))
      setOpenSys((was) => {
        const next = new Set(was);
        if (!next.delete(fold.key)) next.add(fold.key);
        return next;
      });
    if (fold?.kind === "work" && !untrack(openWork).has(fold.key)) setOpenWork((was) => new Set(was).add(fold.key));
    const receipt = openReceiptFor(t.key, blockFor(t, hit));
    const el = await walkTo(i, t.key, live);
    if (!el || !live()) return null;
    // A fold just opened draws its words a frame later.
    if (fold || receipt) await frame();
    for (const sel of hitSelectors(hit)) {
      const n = el.querySelector(sel);
      if (n) return n;
    }
    return el;
  };
  /** How far down the scroller the Find bar (and the strip over it) reaches: a match is brought into view below it. */
  const findTop = () => {
    const f = sectionEl?.querySelector(".tf-float");
    return f && scroller ? Math.max(0, f.getBoundingClientRect().bottom - scroller.getBoundingClientRect().top) : 0;
  };
  const detached = createMemo(() => !!(window() as Window | undefined)?.detached);
  // Where the reader is, told to the window (`reading`): scrolled up, the earliest piece of any turn drawn (a message
  // drawn before its turn's header, a divider or a handoff stands before turns of earlier pieces), so live pieces coming
  // never cut the window from under what is drawn; back at the end (no jump on its way), none, and the window keeps to
  // its bound again. Told only as it changes: never once a piece while a reply streams, nor while the reader stays on
  // the same turns. Said afresh for each thread the pane shows, at the end too (the watch may be shared, and its last
  // reader up). Keyed by the thread of the window drawn, not `props.id`: switched to another thread, this effect may run
  // before `useThread` lets go of the old watch, and what it said for the new thread would go to the old one.
  let readingOf: string | null = null;
  let readingSent: number | null | undefined;
  createEffect(
    () => {
      const w = window() as Window | undefined;
      const of = w?.thread ?? props.id;
      if (!w || detached()) return [of, undefined] as const;
      // At the end: none, but not while a jump is on its way, nor while a match is being located (`locating`).
      if (!away()) return [of, w.jumping == null && locating() === 0 ? null : undefined] as const;
      const { start, end } = list.span();
      const ts = turns();
      const whole = (w.after ?? 0) + 1;
      if (start <= 0) return [of, whole] as const;
      // The earliest of the turns drawn (each turn `read` makes is stamped: background and discussion lines are blocks
      // in an agent's turn, never turns). None drawn holds one: the next turn below that does. None at all: the whole
      // window.
      let least: number | undefined;
      for (let i = start; i < Math.min(ts.length, end); i++) {
        const f = ts[i]!.firstSeq;
        if (f !== undefined && (least === undefined || f < least)) least = f;
      }
      if (least === undefined) for (let i = Math.max(start, end); i < ts.length && least === undefined; i++) least = ts[i]!.firstSeq;
      return [of, least ?? whole] as const;
    },
    ([id, seq]) => {
      if (readingOf !== id) {
        readingOf = id;
        readingSent = undefined;
      }
      if (seq === undefined || seq === readingSent) return;
      readingSent = seq;
      reading(seq);
    },
  );
  // Find opens a thread in its own project: the watched row, else the copy's or the hub's, a later press or a move
  // winning (`findThreadOpener`). Opened as a jump across the app (#31374).
  const openFound = findThreadOpener({
    gen: findOpens,
    known: (t) => watchedThreads().get(t) ?? peek("thread", t),
    fetch: (t) => threadOrFetched(the(), t),
    here: () => str(row()?.project) || null,
    open: openJump,
    onLeave: (fn) => onLeave(() => fn()),
  });
  const find = useThreadSearch({
    key: `th-${props.id}`,
    // None while the pane is out of sight: a search across threads never takes it up there.
    thread: () => (parked() ? null : props.id),
    parked,
    // A hidden check-in the hub opened with Hive is not the member's to search (the hub refuses it): nothing is asked.
    origin: () => (!parked() && searchableThread(row()) ? props.id : null),
    title: () => str(row()?.title) || t("thread.pane.newThread"),
    scroller: () => scroller,
    root: () => sectionEl,
    active: () => !hidden() && !paneIdle(),
    locate,
    isLoaded: (hit) => piecesHold(hit) && (hit.version == null || !untrack(versions).length || untrack(version) === hit.version),
    clear: () => ({ top: findTop(), bottom: untrack(detached) ? 64 : 0 }),
    // A match Find must scroll to (behind the bar, or off screen): the live thread lets go of its end then, and only
    // then (Review 1 P2-4: typing alone never unpins it).
    beforeReveal: () => {
      follow.stuck = false;
      follow.upAt = performance.now();
      if (!away()) setAway(true);
      follow.watchEnd();
    },
    panelOpen: () => findLinked(),
    panelOverlays: () => panelOverlays(),
    onLinked: (on) => {
      if (!on) return setFindLinked(false);
      setAssetsOpen(false);
      // The one side region: a file beside the thread goes first, once its close steps said go on (R-5).
      if (!beside()) return setFindLinked(true);
      void Promise.resolve(leaveBeside(props.id)).then((ok) => ok !== false && setFindLinked(true));
    },
    openThread: (t) => void openFound(t),
    here: () => {
      const at = place();
      return () => go(at);
    },
  });
  const findPanel = () => findLinked() && find.open() && !beside();
  // Where the linked results stand against the bar: beside the pane, over its end with the bar stepped aside of them,
  // or, where there is no room for the bar beside them (a pane under 680px), covering it dimmed under their scrim.
  const panelPlace = (): "beside" | "over" | "cover" | "sheet" => {
    const m = searchMode(layout.host(), phone());
    return m === "over" && layout.host() < COVER_UNDER ? "cover" : m;
  };
  /** The linked results lie over the thread (a sheet, or a cover): a match picked in them puts them away. */
  const panelOverlays = () => {
    const p = panelPlace();
    return p === "sheet" || p === "cover";
  };
  // A window jumped to: the day on screen, and the way back to the live tail.
  const viewAt = () => {
    const w = window() as Window | undefined;
    if (!w?.pieces.length) return 0;
    const p = w.pieces.find((x) => x.seq === w.jumped) ?? w.pieces[Math.floor(w.pieces.length / 2)];
    return p?.at ?? 0;
  };
  // Asked to go back to the live tail from a window jumped to, the window not yet swapped for it.
  let latestAsked = false;
  const toLatest = () => {
    endJump();
    latestAsked = untrack(detached);
    anchorDrop();
    jumpToLatest();
    follow.stuck = true;
    follow.upAt = -Infinity;
    follow.intent = -Infinity;
    setAway(false);
    toEnd(true);
  };
  // The live tail is put back by the engine a moment after it is asked for (`jumpToLatest` goes through the worker): the
  // end asked for above is the window's foot. The tail drawn in its place is a thread opened again at its end: its turns
  // are measured anew, and a turn shorter for a moment clamps the scroll, which would read as a scroll up (follow.ts
  // `onScroll`) and let go of the end (job_01MAB8FQCWH1G24VKPD3V90KVH: 152px up, then 1409 short). Once the window is
  // gone, the end is held as when the thread opened (`reopen`: only the reader's own input lets go of it, until it has
  // opened) and gone to now (`endNow` notes where it put it).
  createEffect(detached, (on) => {
    // A window jumped to (Find): its foot is no end of the thread's, and nothing sent is held over it.
    if (on) anchorDrop();
    if (on || !latestAsked) return;
    latestAsked = false;
    follow.stuck = true;
    follow.upAt = -Infinity;
    follow.intent = -Infinity;
    setAway(false);
    follow.reopen();
    // The live tail already in (its window not loading again): it opens in OPEN_MS from now, as a thread opened anew,
    // not OPEN_MAX_MS later for want of a load to end; older pieces are looked for once it has.
    const w = untrack(window) as Window | undefined;
    if (w && !w.loading) {
      follow.opened(OPEN_MS);
      fill();
    }
    follow.endNow();
    toEnd(true);
    follow.watchEnd();
  });
  // The foot of a window jumped to nearing the screen reads on into newer pieces, until it joins the live tail: as the
  // reader scrolls down to it (`own`), never on the jump's own walk to its match, nor because a short window fits.
  createEffect(detached, (on) => {
    const el = scroller;
    if (!on || !el) return;
    const near = () => {
      if (!own()) return;
      const w = untrack(window) as Window | undefined;
      if (!w?.detached || !w.newer || w.loadingNewer) return;
      if (el.scrollHeight - el.scrollTop - el.clientHeight < 600) moreNewer();
    };
    el.addEventListener("scroll", near, { passive: true });
    return () => el.removeEventListener("scroll", near);
  });
  // The preview coming or going moves the slot row onto the reading column or off it: measured again once it has.
  const slotShown = createMemo(() => cuaActive() && pipOn() && !previewHidden() && !hidden());
  createEffect(slotShown, () => void queueMicrotask(measurePane));
  createEffect(cuaTakeover.mine, () => void queueMicrotask(measurePane));
  // A metered session's preview coming or going moves the slot row too.
  const liveShown = createMemo(() => screens().length > 0 && !hidden());
  createEffect(liveShown, () => void queueMicrotask(measurePane));
  const stripPanel = () => !!shotsSession() && !beside() && !findPanel() && !hidden();
  // The thread's Deliverables and files in the one side region (Wave N13): never over a file beside, nor while covered.
  const assetsPanel = () => assetsOpen() && !beside() && !hidden();
  // The one side region beside the pane, read alike by the pane's measures, its drawing (`data-lin`, `--dl-w`) and the
  // Turn Scrubber's rail: the lineage panel, Find's linked results, Screenshots or Deliverables and files (PANEL_WIDTH;
  // the drawer stands where Find's results do, `assetsMode` being `searchMode`), or a file at its own width. Left out of
  // the pane's width, so the enlarged view's band and its head keep to the column the thread's head centres in (P2-1).
  const linBeside = () => layout.mode() === "beside" || ((findPanel() || stripPanel() || assetsPanel()) && searchMode(layout.host(), phone()) === "beside");
  const fileBeside = () => !!beside() && !beside()!.view && fileMode(layout.host(), phone()) === "beside";
  const sideWidth = createMemo(() => (linBeside() ? PANEL_WIDTH : fileBeside() ? panelWidth(fileWidthSettled(), layout.host()) : 0));
  // A side region opened or put away resizes neither the section nor the scroller: measured again once it is laid out.
  createEffect(sideWidth, () => scheduleMeasurePane());
  // The strip's session gone (stopped, reaped): the strip goes with it, and the side region is free again.
  createEffect(
    () => !!shotsOf() && !shotsSession(),
    (gone) => void (gone && setShotsOf(null)),
  );
  // Screenshots open in the one side region: a file beside steps out first, as Find's linked results do (R-5).
  const openShots = (id: string | null) => {
    if (!id) return void setShotsOf(null);
    setFindLinked(false);
    setAssetsOpen(false);
    if (!beside()) return void setShotsOf(id);
    void Promise.resolve(leaveBeside(props.id)).then((ok) => ok !== false && setShotsOf(id));
  };
  // ── Long-thread ergonomics (Wave N13, waves/active #38323) ────────────────────────────────────────────────────────
  // The Turn Scrubber's landmarks (turnScrubberModel.ts): the member's prompts as they read (no ask, brief, dictation or
  // list they carry), the asks raised here and the files made here, in the thread's order.
  // A chip in one by its live title (`entityOf` followed), as the sidebar and its own chip call it.
  const prompts = createPromptReader((id) => entityOf(id)?.title || titleNow(id));
  const markAskIds = createMemo(
    () => {
      const out = new Set<string>();
      const top = attachedAsk();
      if (top) out.add(top);
      for (const t of turns()) if (t.kind === "ag") for (const b of t.blocks) if (b.kind === "ask") out.add(b.ask);
      for (const id of looseAsks()) out.add(id);
      return [...out];
    },
    { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) },
  );
  const markAskRows = useRowsOf("ask", markAskIds);
  const markAsks = createMemo(() => new Map(markAskRows().map((a) => [str(a.id), a] as const)));
  const landmarks = createMemo<Landmark[]>(
    () => {
      const p = placed();
      // Each file on the revision its card is on in this thread (threadRevisionSeq), never another thread's newer one.
      const live = (list: readonly { mode: string; deliverable: { id: string; name: string } & Parameters<typeof threadRevisionSeq>[0] }[] | undefined) =>
        (list ?? []).filter((x) => x.mode === "live").map((x) => ({ id: x.deliverable.id, name: x.deliverable.name, revision_count: threadRevisionSeq(x.deliverable) }));
      const scrub: ScrubTurn[] = turns().map((t) => {
        if (t.kind === "me") {
          const w = prompts.read(t, attachedAsk());
          return { kind: "me", key: t.key, text: w.words, files: w.files };
        }
        if (t.kind === "ag") return { kind: "ag", key: t.key, asks: t.blocks.flatMap((b) => (b.kind === "ask" ? [b.ask] : [])), deliverables: live(p.at.get(t.key)) };
        return { kind: t.kind, key: t.key };
      });
      const rows = markAsks();
      const open = m.asks();
      return buildLandmarks({
        turns: scrub,
        attachedAsk: attachedAsk(),
        looseAsks: looseAsks(),
        looseDeliverables: p.loose.map((d) => ({ id: d.id, name: d.name, revision_count: threadRevisionSeq(d) })),
        ask: (id) => {
          const r = rows.get(id) ?? open.find((a) => str(a.id) === id);
          return r ? { title: str(r.title), state: str(r.state) } : null;
        },
      });
    },
    { equals: sameLandmarks },
  );
  // The thread's Deliverables and files (threadAssetsModel.ts): every deliverable (above Show earlier too), what its
  // replies drew, what went back and forth in it. Each turn's own read once while its words stay the same.
  const assetCache: AssetCache = new Map();
  createEffect(
    () => props.id,
    (_, was) => {
      if (was === undefined) return;
      prompts.clear();
      assetCache.clear();
    },
  );
  // The thread's own machine, apart: a row's other changes never read every turn's files again.
  const ownNode = createMemo(() => threadNode(props.id, row()));
  // Each file's signature state (NI-W6), read together with its cards' from the one shared store.
  const signatures = useSignatures(() => placed().all.map((d) => d.id));
  const assets = createMemo<Asset[]>(
    () => {
      const p = placed();
      const sigs = signatures();
      const turnOf = new Map<string, string>();
      for (const [key, list] of p.at) for (const x of list) if (x.mode === "live") turnOf.set(x.deliverable.id, key);
      const shownBeside = beside()?.target;
      const ds: AssetDeliverable[] = p.all.map((d) => ({
        id: d.id,
        name: d.name,
        media_type: d.media_type,
        revision_count: threadRevisionSeq(d),
        updated_at: threadTimes(d).live,
        node: d.source?.kind === "node" ? d.source.node : null,
        path: d.source?.kind === "node" ? d.source.path : null,
        attachment: d.source?.kind === "artifact" ? d.source.attachment : null,
        release: isReleaseDeliverable(d) && releaseCardWord(d),
        beside: sameTarget(shownBeside, { kind: "deliverable", id: d.id }),
        signature: signatureToken(sigs.get(d.id)),
        turnKey: turnOf.get(d.id) ?? null,
      }));
      const ts: AssetTurn[] = turns().map((t) => {
        if (t.kind === "ag") return { kind: "ag", key: t.key, at: t.at, texts: t.blocks.flatMap((b) => (b.kind === "text" ? [b.text] : [])) };
        if (t.kind === "me" || t.kind === "sys" || t.kind === "agent") {
          // Who sent it, and whether the hub says `thread.send_attached` wrote it: only then is its block read (`mayCarryAttached`).
          const via = t.kind === "me" ? t.via : undefined;
          return { kind: t.kind, key: t.key, at: t.at, text: t.text, files: t.files, from: t.from, ...(via ? { via } : {}), ...(typeof t.attached === "boolean" ? { attached: t.attached } : {}) };
        }
        return { kind: t.kind, key: t.key, at: 0 };
      });
      return buildAssets({ deliverables: ds, turns: ts, cache: assetCache, node: ownNode() });
    },
    { equals: sameAssets },
  );
  const turnKeys = createMemo(() => new Set(turns().map((t) => t.key)));
  // The drawer: in the one side region, beside the pane from 900px of host, over its end under that, a sheet on a phone.
  const assetsOver = () => assetsMode(layout.host(), phone()) !== "beside";
  // The one side region over the pane or as a sheet (a file Expanded or in Compare, a file, a panel or the lineage over
  // it): ⌘↑ / ⌘↓ are not the pane's then, the focus on the page itself too.
  const sideCovering = () =>
    sideCovers({
      host: layout.host(),
      phone: phone(),
      lineage: layout.mode(),
      fileOpen: !!beside(),
      fileExpanded: !!beside()?.view,
      panelOpen: !!(findPanel() || stripPanel() || assetsPanel()),
    });
  let assetsBtn: HTMLButtonElement | undefined;
  const assetsShown = createMemo(() => assetsPanel());
  createEffect(assetsShown, () => scheduleMeasurePane());
  const showAssets = () => {
    setAssetsOpen(true);
    requestAnimationFrame(() => sectionEl?.querySelector<HTMLElement>(".te-assets .te-t")?.focus({ preventScroll: true }));
  };
  // The one side region: Find's linked results and screenshots go; a file beside the thread steps out first, once its
  // close steps said go on (R-5); the lineage steps aside.
  const openAssets = () => {
    setFindLinked(false);
    setShotsOf(null);
    setOutlineOpen(false);
    if (!beside()) return showAssets();
    void Promise.resolve(leaveBeside(props.id)).then((ok) => ok !== false && showAssets());
  };
  const closeAssets = () => {
    const had = !!sectionEl?.querySelector(".te-assets")?.contains(document.activeElement);
    setAssetsOpen(false);
    if (had) queueMicrotask(() => assetsBtn?.isConnected && assetsBtn.focus({ preventScroll: true }));
  };
  const toggleAssets = () => (assetsPanel() ? closeAssets() : openAssets());
  // The Lineage control pressed while the drawer holds the region: the drawer goes; a lineage open under it comes back.
  const pressLineage = (e: Event) => {
    if (assetsOpen()) {
      // Closed even while a file beside has it stepped aside: it never comes back over the file once the file goes.
      setAssetsOpen(false);
      if (!beside() && layout.under() !== "closed") return;
    }
    layout.press(e);
  };
  // ── The rail, its Outline and the walk to a landmark ──
  // The pane beside the one side region (`sideWidth`, the pane's own measure): the rail stands in the end gutter left
  // beside the reading column, by the pane's end edge.
  const railWidth = () => Math.max(0, layout.host() - sideWidth());
  // A preview in its Tile form stands in the same end gutter (computer use, a metered session; cua.ts `formFor`): the
  // rail gives way to it whole, its Stop always in reach, and the Outline stays a press away in More and on the keys.
  // The previews' own measures (`paneRoom`, as CuaPreview and LiveSessionPreview are given), so the rail and the Tile
  // never both stand, nor neither, in the same gutter (Review 2 M-c).
  const tileShown = () =>
    (slotShown() || liveShown()) && formFor({ pane: paneRoom().width, coarse: coarse(), phone: phone(), gutter: paneRoom().gutter }) === "tile";
  // Where they stand goes with the reading width as well (`metrics()`), which another window may change.
  const railOn = createMemo(() => (sizesDrawn(), railShown({ phone: phone(), covered: !!covered(), width: railWidth(), height: msgsBox().height, coarse: finger(), landmarks: landmarks().length, tile: tileShown() })));
  const railBox = createMemo(
    () => {
      sizesDrawn();
      const w = finger() ? RAIL_SIZE.coarse.w : RAIL_SIZE.fine.w;
      const b = msgsBox();
      return { top: b.top + 8, height: Math.max(0, b.height - 16), end: sideWidth() + railEnd(railWidth(), w, finger()) };
    },
    { equals: (a, b) => a.top === b.top && a.height === b.height && a.end === b.end },
  );
  const [outlineOpen, setOutlineShown] = createSignal(false, { ownedWrite: true });
  const [outlinePinned, setOutlinePinned] = createSignal(false, { ownedWrite: true });
  const [outlineChosen, setOutlineFilter] = createSignal<OutlineFilter>("all", { ownedWrite: true });
  // What the Outline lists and the keys hop by. Worked out with the landmarks, so neither ever sees a kind with none left;
  // and that choice is over then: the kind come again never takes the list from under the reader.
  const outlineFilter = createMemo(() => listedFilter(landmarks(), outlineChosen()));
  createEffect(
    () => outlineFilter() !== outlineChosen(),
    (gone) => void (gone && setOutlineFilter("all")),
  );
  const olMode = () => outlineMode({ phone: phone(), rail: railOn() });
  const [activeMark, setActiveMark] = createSignal<string | null>(null, { ownedWrite: true });
  /** The reader is at that landmark's own top (⌘↑ goes to the one before), not further into it (⌘↑ goes to its top). */
  const [markAligned, setMarkAligned] = createSignal(true, { ownedWrite: true });
  /** The landmark just jumped to, held while the pane stays where the jump left it (one at the end may not reach the band). */
  let markHold: { id: string; top: number } | null = null;
  const MARKS = '[data-k], .mc[data-mc-key^="ask:"], .dlc[data-deliverable]';
  /** Each drawn landmark's top in the pane, the reading band, and where a landmark lands. */
  const readMarks = () => {
    if (!scroller) return null;
    // Laid out now for these reads, as the pane's own measure says (`measurePane`): a turn shorter for this moment that
    // clamped the scroll is the layout's, never read as the reader scrolling up (follow.ts lets go of the end for that).
    follow.noteMeasure(scroller.scrollHeight);
    const ids = new Set(untrack(landmarks).map((l) => l.id));
    const box = scroller.getBoundingClientRect();
    const tops = new Map<string, number>();
    for (const el of scroller.querySelectorAll<HTMLElement>(MARKS)) {
      const id = el.dataset.k !== undefined ? `p:${el.dataset.k}` : el.dataset.mcKey ? `a:${el.dataset.mcKey.slice(4)}` : `d:${el.dataset.deliverable ?? ""}`;
      if (!ids.has(id) || tops.has(id)) continue;
      tops.set(id, el.getBoundingClientRect().top - box.top);
    }
    const land = findTop() + 16;
    return { tops, band: land + Math.min(144, scroller.clientHeight * 0.25), land };
  };
  /** The landmark the reader is at, set and given back at once (a signal written here reads its new value only once flushed). */
  const readActive = () => {
    const r = readMarks();
    if (!r || !scroller) return null;
    const at = (id: string | null, aligned: boolean) => {
      setActiveMark(id);
      setMarkAligned(aligned);
      return { ...r, active: id, aligned };
    };
    // On its way to one: said at once and held to, never each landmark the walk passes.
    if (pendingMark !== null) return at(pendingMark, true);
    // Never one that has gone since (a file archived): the keys would take it for no place yet, and go to an end.
    const held = markHold;
    if (held && Math.abs(scroller.scrollTop - held.top) < 8 && untrack(landmarks).some((l) => l.id === held.id)) return at(held.id, true);
    markHold = null;
    // At the thread's own end the reader is at its last landmark, though a short last reply or an ask at the foot leaves
    // it under the band: the scrubber never says there is more below. Away from the live tail (Find) the end is not it.
    const all = untrack(landmarks);
    const atEnd = !untrack(detached) && scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop < 8;
    const id = atEnd ? (all[all.length - 1]?.id ?? null) : pickActive(all, r.tops, r.band, untrack(list.span).start);
    const top = id === null ? undefined : r.tops.get(id);
    return at(id, top !== undefined && top >= r.land - 24);
  };
  // The question being answered, once its own bubble has gone above the top (ReadingDock.tsx).
  const [docked, setDocked] = createSignal<{ question: string | null; gutter: number }>({ question: null, gutter: 0 }, { ownedWrite: true, equals: (a, b) => a.question === b.question && a.gutter === b.gutter });
  /** How far under the pane's top the dock reaches: a turn is read from there down. */
  const DOCK = 48;
  const readDock = () => {
    // Kept out of sight, nothing of it is read (a frame asked for before it went, too) and what it last said stands: read
    // again as it comes back.
    if (untrack(parked)) return;
    // The room the pane keeps for its scroll bar: the dock ends where the bubbles do, short of it.
    const gutter = scroller ? scroller.offsetWidth - scroller.clientWidth : 0;
    const none = { question: null, gutter };
    if (!scroller || untrack(covered)) return void setDocked(none);
    const box = scroller.getBoundingClientRect();
    const all = untrack(turns);
    let at = -1;
    let asksNext = false;
    for (const el of scroller.querySelectorAll<HTMLElement>(":scope > [data-k]")) {
      const r = el.getBoundingClientRect();
      if (at >= 0 && el.matches("article.me") && r.top < box.bottom) asksNext = true;
      // A question still in sight is its own: the dock never lies over the bubble it stands for (a short first message
      // at the thread's top ends about where the dock does).
      if (at < 0 && r.bottom > box.top + (el.matches("article.me") ? 24 : DOCK)) at = all.findIndex((t) => t.key === el.dataset.k);
    }
    if (at < 0) return void setDocked(none);
    let q = at;
    while (q >= 0 && all[q]!.kind !== "me") q--;
    // Held at the end with a later question on screen: that one is what is being answered, never the one above it.
    const mark = q >= 0 && q < at && !(follow.stuck && asksNext) ? `p:${all[q]!.key}` : null;
    const question = mark && untrack(landmarks).some((l) => l.id === mark) ? mark : null;
    setDocked({ question, gutter });
  };
  const dockedQuestion = createMemo(() => landmarks().find((l) => l.id === docked().question) ?? null);
  let dockFrame = 0;
  const scheduleDock = () => {
    if (untrack(parked)) return;
    dockFrame ||= requestAnimationFrame(() => {
      dockFrame = 0;
      readDock();
    });
  };
  onCleanup(() => dockFrame && cancelAnimationFrame(dockFrame));
  onSettled(() => {
    const el = scroller;
    if (!el) return;
    el.addEventListener("scroll", scheduleDock, { passive: true });
    const ro = typeof ResizeObserver === "function" ? new ResizeObserver(scheduleDock) : null;
    ro?.observe(el);
    return () => {
      el.removeEventListener("scroll", scheduleDock);
      ro?.disconnect();
    };
  });
  createEffect(
    () => [turns(), landmarks(), answersOnly(), !!covered()] as const,
    () => scheduleDock(),
  );
  // Read once a frame as the pane scrolls, only while the rail or the Outline is drawn; flung, a few times a second (every
  // landmark's place is read for it), and once more as the fling ends.
  const MARK_FLING_MS = 120;
  let markFrame = 0;
  let markWait: ReturnType<typeof setTimeout> | undefined;
  let markedAt = -Infinity;
  const scheduleActive = () => {
    if (untrack(parked) || markFrame || markWait !== undefined || !(untrack(railOn) || untrack(outlineOpen))) return;
    const wait = list.flinging() ? markedAt + MARK_FLING_MS - performance.now() : 0;
    if (wait > 0) {
      markWait = setTimeout(() => {
        markWait = undefined;
        scheduleActive();
      }, wait);
      return;
    }
    markFrame = requestAnimationFrame(() => {
      markFrame = 0;
      markedAt = performance.now();
      readActive();
    });
  };
  onCleanup(() => {
    if (markFrame) cancelAnimationFrame(markFrame);
    markFrame = 0;
    clearTimeout(markWait);
    markWait = undefined;
  });
  onSettled(() => {
    const el = scroller;
    if (!el) return;
    el.addEventListener("scroll", scheduleActive, { passive: true });
    return () => el.removeEventListener("scroll", scheduleActive);
  });
  createEffect(
    () => [landmarks(), railOn(), outlineOpen()] as const,
    () => scheduleActive(),
  );
  const setOutlineOpen = (on: boolean, pinned = true) => {
    setOutlineShown(on);
    setOutlinePinned(on && pinned);
    // Closed, its filter goes with it: a filter no longer in sight never narrows the keys' hop.
    if (!on) return void setOutlineFilter("all");
    // Over the pane or from the foot, it is the one thing over the thread.
    if (olMode() !== "pop" && assetsOpen()) setAssetsOpen(false);
    readActive();
  };
  // Another thread, or the thread covered by a run's screen or the phone's Lineage: the drawer and the Outline go.
  createEffect(
    () => props.id,
    (_, was) => {
      if (was === undefined) return;
      setAssetsOpen(false);
      setOutlineShown(false);
      setOutlineFilter("all");
      setActiveMark(null);
      markHold = null;
    },
  );
  createEffect(
    () => hidden(),
    (on) => {
      if (!on) return;
      setAssetsOpen(false);
      setOutlineOpen(false);
    },
  );
  createEffect(
    () => assets().length === 0,
    (none) => void (none && setAssetsOpen(false)),
  );
  /**
   * A landmark (or a deliverable, a chart) brought to the reading band: the list walked to its turn (virtual.ts draws
   * only the turns near the screen), its node found, its top put just under the Find bar, the end let go of only when
   * the pane moves, a calm ring that fades (none under reduced motion), and said aloud.
   */
  let jumpGen = 0;
  /** Under the dock for what is no question (its own question docks over it); at the top for a question, which undocks. */
  let landUnder = 0;
  /** How far below the pane's top a landing puts it. */
  const landingUnder = () => findTop() + landUnder + 16;
  /**
   * `turn`: the turn landed on, what holds the screen from here (null: none of them, the brief or an ask above them).
   * `walked`: the list brought it here, so it is held as any landing that moved the pane.
   */
  const landOn = async (first: HTMLElement, find: () => HTMLElement | null, live: () => boolean, turn: string | null, walked: boolean) => {
    let el: HTMLElement | null = first;
    let letGo = false;
    let moved = walked;
    // Said though nothing moves: a turn drawn already was not brought here (`walkTo`), and the last jump's still held.
    if (!follow.stuck) list.landed(turn);
    // All before the frame is drawn: each write drawn for at once (`list.landed`), so what is seen first is the landing.
    for (let n = 0; n < 8 && live() && scroller; n++) {
      if (!el?.isConnected) el = find();
      if (!el) return null;
      const off = offOf(el, landingUnder());
      if (Math.abs(off) <= 1) break;
      const before = scroller.scrollTop;
      scroller.scrollTop = before + off;
      // At either end of the pane, as near as it goes: a landmark already in sight at the live end leaves it held there.
      if (Math.abs(scroller.scrollTop - before) < 1) break;
      moved = true;
      // The pane moved up: the end is let go of, as the reader's own scroll up would (Jump to latest offered). A move
      // down only brings a held pane (a frame's growth above the end while a reply streams) to its end: still held.
      if (!letGo && scroller.scrollTop < before - 1) {
        letGo = true;
        follow.stuck = false;
        follow.upAt = performance.now();
        if (!away()) setAway(true);
        follow.watchEnd();
      }
      follow.noteTop(scroller.scrollTop);
      list.landed(turn);
    }
    // Held there while the turns around it are measured and drawn (taller or shorter than guessed), frame by frame until
    // it has held still a moment, the reader scrolls, or it is let be: as the way back from Expanded does (`toReading`).
    // Any landing that moved the pane, up or down (Review 2 R2-1), unless it rests held at the live end.
    const until0 = performance.now() + READING_SETTLE_MS;
    let still = 0;
    while (moved && !follow.stuck && live() && scroller && !own() && performance.now() < until0 && still < READING_STILL_FRAMES) {
      await frame();
      // The reader's hand on it in that frame: theirs from here, never put back (nor taken for the page's own scroll).
      if (follow.stuck || !live() || own()) break;
      // Looked for again: a card in the turn may be drawn a frame after it (until then, the turn stands for it).
      el = find();
      if (!el) break;
      still = holdAt(find, landingUnder) ? still + 1 : 0;
    }
    if (!el?.isConnected) el = find();
    if (el) {
      const at = el;
      at.removeAttribute("data-te-landed");
      void at.offsetWidth;
      at.setAttribute("data-te-landed", "");
      setTimeout(() => at.removeAttribute("data-te-landed"), 1500);
    }
    return el;
  };
  /** The landmark a walk is on its way to: the next key press steps from it, never from where the walk has got to. */
  let pendingMark: string | null = null;
  /** A jump on its way is let go of: the reader has gone somewhere else (Jump to latest, a match of Find's, a card from the group). */
  const endJump = () => {
    jumpGen++;
    pendingMark = null;
  };
  const goTo = async (key: string | null, place: "turn" | "top" | "bottom", find: () => HTMLElement | null, said: string, mark: string | null) => {
    const gen = ++jumpGen;
    pendingMark = mark;
    // Where it goes is said as it is pressed; the thread follows.
    if (mark) {
      setActiveMark(mark);
      setMarkAligned(true);
    }
    try {
      await walkAndLand(gen, key, place, find, said, mark);
    } finally {
      if (gen === jumpGen) pendingMark = null;
      scheduleActive();
    }
  };
  const walkAndLand = async (gen: number, key: string | null, place: "turn" | "top" | "bottom", find: () => HTMLElement | null, said: string, mark: string | null) => {
    const live = () => gen === jumpGen && !!scroller?.isConnected;
    if (!scroller) return;
    const stood = scroller.scrollTop;
    if (key) {
      const i = turns().findIndex((t) => t.key === key);
      if (i < 0 || !(await walkTo(i, key, live, landingUnder))) return;
    } else if (place === "top" && list.span().start > 0) {
      const first = turns()[0];
      if (first && !(await walkTo(0, first.key, live, landingUnder))) return;
    }
    let el = live() ? find() : null;
    // What stands outside the turns (the brief, an ask above them) may come a frame after the list reaches it.
    if (!el && !key && live()) {
      await frame();
      el = live() ? find() : null;
    }
    if (!el || !(await landOn(el, find, live, key, Math.abs(scroller.scrollTop - stood) >= 1)) || !live()) return;
    if (mark) {
      markHold = { id: mark, top: scroller!.scrollTop };
      setActiveMark(mark);
    }
    announce(said);
  };
  const markFind = (l: Landmark) => (): HTMLElement | null => {
    if (!scroller) return null;
    const turn = l.turnKey ? scroller.querySelector<HTMLElement>(`[data-k="${CSS.escape(l.turnKey)}"]`) : null;
    const t = l.target;
    const inner = t.kind === "ask" ? `[data-mc-key="${CSS.escape(`ask:${t.ask}`)}"]` : t.kind === "deliverable" ? `.dlc[data-deliverable="${CSS.escape(t.id)}"]` : null;
    if (!inner) return turn;
    return (turn ?? scroller).querySelector<HTMLElement>(inner) ?? turn;
  };
  const jumpToLandmark = (l: Landmark) => {
    landUnder = l.kind === "prompt" ? 0 : DOCK - 8;
    void goTo(l.turnKey, l.place, markFind(l), pair(KIND_WORD[l.kind], l.label), l.id);
  };
  /** A chart, table or view in its turn, by its place among the turn's own of that kind. */
  const VIZ = { chart: "figure.viz:not(.vtbl):not(.vhv)", table: "figure.viz.vtbl", view: ".viz.vhv, p.fdv" } as const;
  const jumpToAsset = (a: Asset) => {
    if (assetsOver()) setAssetsOpen(false);
    landUnder = DOCK - 8;
    const key = a.turnKey;
    const o = a.open;
    const find = (): HTMLElement | null => {
      if (!scroller) return null;
      if (!key) return o.kind === "deliverable" ? scroller.querySelector<HTMLElement>(`.dlc[data-deliverable="${CSS.escape(o.id)}"]`) : null;
      const turn = scroller.querySelector<HTMLElement>(`[data-k="${CSS.escape(key)}"]`);
      if (!turn) return null;
      if (o.kind === "viz") return [...turn.querySelectorAll<HTMLElement>(VIZ[o.viz])][o.nth] ?? turn;
      if (o.kind === "deliverable") return turn.querySelector<HTMLElement>(`.dlc[data-deliverable="${CSS.escape(o.id)}"]`) ?? turn;
      return turn;
    };
    void goTo(key, key ? "turn" : "bottom", find, pair(a.type, a.name), null);
  };
  /** A row of the drawer pressed: opened as its own card or chip opens it; a chart, a table or a view is gone to. */
  const openAsset = (a: Asset) => {
    const o = a.open;
    if (o.kind === "viz") return jumpToAsset(a);
    if (assetsOver()) setAssetsOpen(false);
    if (o.kind === "deliverable") return openDeliverable(props.id, o.id, layout.host);
    if (o.kind === "kept") return void openKeptFile(props.id, o.id, o.name, messageable());
    void openThreadFile(props.id, o.path, messageable(), o.node ? { node: o.node } : {});
  };
  // ⌘↑ / ⌘↓ (Ctrl+↑ / Ctrl+↓ off a Mac): the previous or next landmark in the Outline's filter, from the message pane or
  // an empty composer; never in a field, a list, a menu or a sheet that is open, never past either end.
  const onHopKey = (e: KeyboardEvent) => {
    const dir = scrubberHopDirection(e, onMac());
    if (!dir || untrack(hidden) || untrack(paneIdle) || !scroller?.isConnected || untrack(landmarks).length === 0) return;
    // The Outline open over the pane or as a sheet (behind its scrim) has the keys; beside the rail (pop) it leaves them.
    if (untrack(outlineOpen) && untrack(olMode) !== "pop") return;
    // So does the side region over the pane or as a sheet (a file Expanded, in Compare or over it, Find's linked results,
    // a session's screenshots, Deliverables and files, the lineage), the focus on the page itself too (a tap that focuses
    // nothing); beside the pane it leaves them.
    if (untrack(sideCovering)) return;
    // A session's screenshot enlarged covers the pane though its strip stands beside it (`aria-modal="false"`).
    if (untrack(stripPanel) && sectionEl?.querySelector(".ssp-big")) return;
    if (document.querySelector('[data-slot=menu-content]:popover-open:not([data-closed]), [role="dialog"][aria-modal="true"]:not([data-closed]), dialog[open]')) return;
    const at = e.target instanceof HTMLElement ? e.target : (document.activeElement as HTMLElement | null);
    if (at && at !== document.body && !sectionEl?.contains(at)) return;
    // So does the side region (a file, a panel) the focus is in.
    if (at?.closest(".dlp, .dlv, .lnp")) return;
    if (at) {
      const field = at.isContentEditable ? (at.closest<HTMLElement>('[contenteditable]:not([contenteditable="false"])') ?? at) : at;
      if (hopBlockedAt({ tag: at.tagName, editable: at.isContentEditable, empty: !(field.textContent ?? "").trim(), role: at.getAttribute("role"), renaming: !!at.closest(".th-title-in") })) return;
    }
    // The keys are the hop's here, at either end too: never the page's own jump to its top or its foot.
    e.preventDefault();
    stepMark(dir);
  };
  /** One landmark back or on: the keys' hop, and the Turn Scrubber's own presses. */
  const stepMark = (dir: -1 | 1) => {
    const r = readActive();
    // Pressed again while a walk is on its way: from the landmark it goes to.
    const active = pendingMark ?? r?.active ?? null;
    const next = hopTarget(untrack(landmarks), untrack(outlineFilter), active, dir, r?.aligned ?? false);
    if (next) jumpToLandmark(next);
  };
  whileShown(parked, () => {
    document.addEventListener("keydown", onHopKey);
    return () => document.removeEventListener("keydown", onHopKey);
  });
  // Whether the band covers the thread's foot (`deskOverAt`), worked out once an update: the thread's class reads it twice,
  // and a reply streaming in moves what it is worked out from (the Desk's line) on every piece. Made here, after
  // everything it reads (a memo is worked out as it is made).
  const deskOverFoot = createMemo(deskOverAt);
  /** How the file beside the thread stands in its pane (`data-dl`), if one is there. */
  const sideFile = () => (beside() ? (beside()!.view && !phone() ? "expanded" : fileMode(layout.host(), phone())) : undefined);
  // Drawn as the screen left New thread for it: its name keeps to one line while it stays on screen, so a longer one the
  // hub gives it never grows the head over the message just sent. It wraps as any other the next time it is opened.
  const madeHere = untrack(() => (startedHere(props.id) ? props.id : null));
  const [fresher, setFresher] = createSignal(madeHere !== null, { ownedWrite: true });
  createEffect(parked, (away) => void (away && setFresher(false)));
  const oneLine = () => fresher() && madeHere === props.id;
  // The hub has not made it yet, as far as the page knows.
  const startedNow = () => !!row() && Number(row()!.rev) === 0;
  /** Where the pane stands as it is made: which marks it starts with (`seedPane`). Read here, never in its `ref`. */
  const born = untrack(() => ({ split: props.split?.role, dl: sideFile(), lin: linBeside() ? "beside" : null }));
  return (
    <section
      // The same classes out of sight as on screen: a class that came and went would have every turn styled again, both
      // ways. What looks for the thread on screen leaves out `[data-parked]` (`parked.ts`).
      class="th pane"
      data-parked={parked() ? "" : undefined}
      aria-hidden={parked() ? "true" : undefined}
      inert={parked() ? true : undefined}
      aria-labelledby={phone() && lineageAddr() ? "lns-t" : runNow() ? "th-run-title" : titleId()}
      data-covered={covered() ? "" : undefined}
      ref={(el: HTMLElement) => {
        sectionEl = el;
        seedPane(el, born);
        layout.bind(el);
      }}
      data-lin={linBeside() ? "beside" : undefined}
      data-desked={row() ? "" : undefined}
      data-find-host=""
      data-find-active={hidden() || paneIdle() ? "false" : undefined}
      data-split-role={props.split?.role}
      data-split-thread={props.split ? props.id : undefined}
      data-split-active={props.split?.active() ? "" : undefined}
      onPointerDown={() => props.split?.onFocus()}
      onFocusIn={() => props.split?.onFocus()}
      data-tf-panel={findPanel() ? panelPlace() : undefined}
      data-dl={sideFile()}
      style={{ ...(fileBeside() ? { "--dl-w": `${panelWidth(fileWidthSettled(), layout.host())}px` } : {}), ...props.split?.share() }}
    >
      <Show when={phone() && lineageAddr()}>
        <LineageScreen
          lineage={shownLineage()}
          onShow={showFromLineageScreen}
        />
      </Show>
      <Show when={runNow() && !(phone() && lineageAddr()) ? runParam() : null} keyed>
        {/* Keyed by the run's address (M4): a child's screen starts afresh, its fold and its read its own. */}
        {(address) => <RunView thread={props.id} address={address} row={row()} at={runNow()} split={!!props.split} project={m.projects().find((p) => p.id === row()?.project)} control={lineageControl(true)} messageable={messageable()} />}
      </Show>
      {/* Two panes side by side: this pane's bar (its focus cue and its tools) above its head. */}
      <Show when={props.split}>{(sp) => sp().bar() as JSX.Element}</Show>
      <header class="thh u-trail-h" data-one-line={oneLine() ? "" : undefined}>
        {/* The screens above it, over its title. The second of two panes says the threads above its own, which open in it. */}
        <Show when={!secondPane()} fallback={<SecondPaneTrail id={props.id} project={routeProject()} />}>
          <ScreenTrail shape="stacked" frame={() => ({ split: !!props.split })} />
        </Show>
        <div class="who u-trail-who">
          <h1 id={titleId()} ref={(el) => (titleH = el)}>
            <Show
              when={naming()}
              fallback={
                <button
                  type="button"
                  class="th-title-btn"
                  title={threadTitle(row()?.title)}
                  aria-description={t(row()?.project ? "thread.pane.renameDiscussion" : "thread.pane.renameThread")}
                  onClick={startNaming}
                >
                  <span class="th-title-tx">{threadTitle(row()?.title)}</span>
                </button>
              }
            >
              <TitleRename id={props.id} title={str(row()?.title)} discussion={!!row()?.project} onEnd={endNaming} />
            </Show>
          </h1>
          {/* A settled thread says so once, as its quiet line's state word below. */}
          <Show when={!settled() && wake()}>
            <p class="sub tst">{t("thread.pane.snoozedUntil", { when: wakeLabel(wake() ?? now(), now()) })}</p>
          </Show>
          <Show when={nameWhy()}>{(why) => <p class="sub th-mvw">{why()}</p>}</Show>
          <Show when={forkParent()}>{(parent) => <ForkedFrom parent={parent()} />}</Show>
          {/* The quiet line: the thread's one state word (ruling 33), then the place it runs in where that says something.
              Its room is kept with no words to say, so the head is as tall before the thread's row is read as after. */}
          <p class="sub th-q">
            <Show when={row()}>
              <span class="th-word" data-bad={word() === "Failed" || word() === "Stuck" ? "" : undefined}>
                {headSaid(word())}
              </span>
              <Show when={word() === "Running" && Number(row()?.running_since)}>
                {(since) => (
                  <time class="th-el num" datetime={isoDuration(now() - since())} title={t("thread.pane.sinceTime", { when: fullTime(since()) })}>
                    {ran(now() - since())}
                  </time>
                )}
              </Show>
              <ExecWhere thread={row()} project={m.projects().find((p) => p.id === row()?.project)}>
                {(badge) => <span class="exw">{badge}</span>}
              </ExecWhere>
            </Show>
          </p>
        </div>
        {/* The head holds two tools and nothing else (7.2; Hive's ruling on P2-1): Copy thread ID, Snooze and Settle or
            Restore are in More on both frames. */}
        {/* The sync's calm words, before the tools, when no health mark says them (waves/active #19262): once, in the
            first pane, and not here while the line under a message just sent says them (`sentSays`). */}
        <Show when={!secondPane() && !parked() && !sentSays()?.line}>
          <SyncChromeStatus />
        </Show>
        {/* Find (Wave F): ⌘F or Ctrl+F on a keyboard; a finger has the head's Find control. */}
        <Show when={phone() || coarse()}>
          <FindButton find={find} />
        </Show>
        {/* Deliverables and files (Wave N13): one press to every deliverable and file of the thread, once it has any. */}
        <Show when={assets().length > 0 && !covered()}>
          <ThreadAssetsButton count={assets().length} open={assetsPanel()} onPress={toggleAssets} ref={(el) => (assetsBtn = el)} controls={`tea-${props.id}`} />
        </Show>
        {/* The Lineage control: a toggle for the panel on the desktop, a plain button that pushes "Lineage" on the phone. */}
        {lineageControl()}
        <Menu
          onAction={(v) => {
            if (v === "copy") void copyEntityId("thread", props.id);
            if (v === "popout") void openInNewWindow(threadPopoutTarget(props.id, str(row()?.project) || null, str(row()?.title)));
            if (v === "cua-hide") setPreviewHidden(true);
            if (v === "cua-show") setPreviewHidden(false);
            // At once, within the choice itself (a phone shows its keyboard only for a focus a tap made); the menu then
            // leaves the focus in the field (`finalFocus`), never takes it back to More.
            if (v === "rename") startNaming();
            if (v === "find") requestAnimationFrame(() => find.show(true));
            if (v === "outline") requestAnimationFrame(() => setOutlineOpen(true, true));
            if (v === "pin") pin(!row()?.pinned);
            if (v === "settle") settleSaid(props.id);
            if (v === "restore") restore(props.id);
            if (v === "wake") snooze(props.id, null);
            if (v === "move") requestAnimationFrame(() => setMoving(true));
            // After the menu has closed and given the focus back to More, so the confirm hands it back there too.
            if (v === "fork") requestAnimationFrame(() => requestFork(forkAt()));
            if (v.startsWith("deliverable:")) openDeliverable(props.id, v.slice("deliverable:".length), layout.host);
            if (v === "split-open") openSplitPicker();
            if (v === "split-swap") swapSplitPanes();
            if (v === "split-close") closeSplitPane();
            if (v === "mini") detachMiniPill(props.id, str(row()?.project) || null);
            if (v.startsWith("snooze:")) {
              const p = presets(Date.now()).find((c) => `snooze:${c.id}` === v);
              if (p) snoozeSaid([props.id], p.until);
            }
          }}
        >
          <MenuTrigger class="ib" aria-label={t("thread.menu.more")} ref={(el: HTMLElement) => (moreBtn = el)}>
            <Ic i="i-more" />
          </MenuTrigger>
          <MenuContent class="pop upop" side="bottom" align="end" sideOffset={4} collisionPadding={8} finalFocus={naming() ? "none" : "trigger"}>
            <MenuItem class="mi" value="rename">
              {t("thread.menu.rename")}
            </MenuItem>
            <MenuItem class="mi" value="find">
              <span>{t("thread.menu.find")}</span>
              {/* A phone has no keyboard to press it on; an iPad or a desktop does. */}
              <Show when={!mobile()}>
                <span class="mt num">{findKeyLabel()}</span>
              </Show>
            </MenuItem>
            {/* The Turn Outline (Wave N13) where the pane has no gutter for its rail: a narrow pane, a phone. */}
            <Show when={!railOn() && !covered() && landmarks().length >= 2}>
              <MenuItem class="mi" value="outline">
                <span>{t("thread.menu.outline")}</span>
                <Show when={!mobile()}>
                  <span class="mt num">{onMac() ? "⌘↑ ⌘↓" : "Ctrl+↑ Ctrl+↓"}</span>
                </Show>
              </MenuItem>
            </Show>
            <Show when={offersAnswers()}>
              <MenuCheckboxItem class="mi chk" value="answers" closeOnSelect checked={wantsAnswers()} onCheckedChange={(on: boolean) => void saveAnswers(on)}>
                <span>{t("thread.menu.answersOnly")}</span>
                <MenuItemIndicator class="mt chk-i">
                  <Ic i="i-check" class="ic s" />
                </MenuItemIndicator>
              </MenuCheckboxItem>
            </Show>
            <MenuItem class="mi" value="pin">
              {t(row()?.pinned ? "thread.menu.unpin" : "thread.menu.pin")}
            </MenuItem>
            <Show when={!settled() && autoSettles()}>
              {/* A tick when it is kept out; toggled, it says so in a toast. */}
              <MenuCheckboxItem class="mi chk" value="no-auto-settle" closeOnSelect checked={row()?.no_auto_settle === true} onCheckedChange={(on: boolean) => setAutoSettleSaid(props.id, !on)}>
                <span>{t("thread.menu.noAutoSettle")}</span>
                <MenuItemIndicator class="mt chk-i">
                  <Ic i="i-check" class="ic s" />
                </MenuItemIndicator>
              </MenuCheckboxItem>
            </Show>
            <MenuItem class="mi" value="copy">
              {t("thread.menu.copyId")}
            </MenuItem>
            {/* Its own window (Wave N3): the desktop app's, or the browser's; never on a phone, nor in its own pop-out. */}
            <Show when={offersPopout(`thread:${props.id}`)}>
              <MenuItem class="mi" value="popout">
                <span>{t("thread.menu.newWindow")}</span>
                <span class="mt num">{popoutShortcutLabel()}</span>
              </MenuItem>
            </Show>
            <Show when={canFork()}>
              <MenuItem class="mi" value="fork" disabled={forking()}>
                {t("thread.menu.fork")}
              </MenuItem>
            </Show>
            <Show when={caches()}>
              <PromptCacheItems ttl={str(row()?.prompt_cache_ttl)} roleTtl={str(role()?.prompt_cache_ttl)} onPick={(ttl, name) => setPromptCacheSaid(props.id, ttl, name)} />
            </Show>
            {/* One item however many projects there are; a sub-agent's run is part of its thread and has none. */}
            <MenuItem class="mi sep" value="move">
              {t("thread.menu.moveTo")}
            </MenuItem>
            <Show when={!settled()}>
              <Show when={wake()}>
                {(w) => (
                  <MenuItem class="mi sep snzi" value="wake">
                    <span>{t("thread.menu.unsnooze")}</span>
                    <span class="mt num">{wakeLabel(w(), now())}</span>
                  </MenuItem>
                )}
              </Show>
              <For each={presets(now())} keyed={(c) => c.id}>
                {(c, i) => (
                  <MenuItem class={i() === 0 && !wake() ? "mi sep snzi" : "mi snzi"} value={`snooze:${c().id}`}>
                    <span>{t("thread.menu.snooze", { when: c().label.charAt(0).toLowerCase() + c().label.slice(1) })}</span>
                    <span class="mt num">{wakeLabel(c().until, now())}</span>
                  </MenuItem>
                )}
              </For>
            </Show>
            <MenuItem class="mi sep" value={settled() ? "restore" : "settle"}>
              {t(settled() ? "thread.menu.restore" : "thread.menu.settle")}
            </MenuItem>
            {/* The thread's files, newest first, a choice away wherever their cards are (one above Show earlier too):
                opened as a card opens them. The head keeps its two tools. */}
            <Show when={placed().all.length > 0}>
              <div class="mi-lbl" aria-hidden="true">
                {t("thread.menu.deliverables")}
              </div>
            </Show>
            <For each={placed().all.slice(0, QUICK_MOST)} keyed={(d) => d.id}>
              {(d) => (
                <MenuItem class="mi dlmi" value={`deliverable:${d().id}`}>
                  <Ic i="i-doc" class="ic s dlmi-i" />
                  <span class="dlmi-n">{d().name}</span>
                  <Show when={quickMeta(d(), sameTarget(beside()?.target, { kind: "deliverable", id: d().id }))}>
                    {(meta) => <span class="mt num">{meta()}</span>}
                  </Show>
                </MenuItem>
              )}
            </For>
            <Show when={placed().all.length > QUICK_MOST}>
              <MenuItem class="mi dlmi dlmi-more" value="deliverable-more" disabled>
                {t("thread.menu.moreFiles", { n: `${placed().all.length - QUICK_MOST}${threadFiles.more() ? "+" : ""}` })}
              </MenuItem>
            </Show>
            {/* Two panes side by side (a desktop, an iPad held sideways) and the mini pill, which floats on every screen. */}
            <Show when={props.split || (canSplitPane() && !splitShown())}>
              <Show
                when={props.split}
                fallback={
                  <MenuItem class="mi sep" value="split-open">
                    <span>{t("thread.menu.splitOpen")}</span>
                    <Show when={!mobile()}>
                      <span class="mt num">{splitKeyLabel()}</span>
                    </Show>
                  </MenuItem>
                }
              >
                <Show when={shownSecondary()}>
                  <MenuItem class="mi sep" value="split-swap">
                    {t("thread.menu.splitSwap")}
                  </MenuItem>
                </Show>
                <MenuItem class={shownSecondary() ? "mi" : "mi sep"} value="split-close">
                  {t("thread.menu.splitClose")}
                </MenuItem>
              </Show>
            </Show>
            <MenuItem class={props.split || (canSplitPane() && !splitShown()) ? "mi" : "mi sep"} value="mini">
              {t("thread.menu.mini")}
            </MenuItem>
            {/* C8: only while this thread has the screen and the live preview is on; remembered on this device only. */}
            <Show when={cuaActive() && pipOn()}>
              <MenuItem class="mi sep" value={previewHidden() ? "cua-show" : "cua-hide"}>
                {t(previewHidden() ? "thread.menu.showPreview" : "thread.menu.hidePreview")}
              </MenuItem>
            </Show>
          </MenuContent>
        </Menu>
      </header>
      {/* The phone: the metered sessions of the other threads, an in-flow strip under the head (NI-P4). */}
      <Show when={!parked()}>
        <SessionChromeSlot at="thread" thread={props.id} />
      </Show>
      <Show when={!secondPane() && !parked()}>
        <SyncOfflineBar />
      </Show>
      {/* Find (Wave F): a linked thread looked at says its origin in the pane's flow, under the head; the bar floats
          under them, the pane's top kept clear of it while it is up. */}
      <OriginReturnStrip find={find} />
      <div class="tf-dock">
        <div class="tf-float">
          <FindBar find={find} />
        </div>
      </div>
      {/* What reached this Discussion from its siblings (Hive Mind v2): a decision it replaced, active ones that bear on
          it. A quiet strip of "from '<Discussion>', 2m ago" chips; nothing drawn when empty or on a thread that is no
          Discussion. */}
      <Show when={row()?.project ? str(row()?.project) : null}>
        {(p) => <ProvenanceChips thread={row()} project={p()} />}
      </Show>
      {/* S6: one line above the messages, in the flow's column, for a thread nobody has kept yet; its Pin keeps it. */}
      <Show when={unlisted()}>
        {(line) => (
          <div class="th-unl" role="note">
            <Ic i="i-pin" class="ic s" />
            <span class="th-unl-t">{line()}</span>
            <button type="button" class="btn" aria-label={t("thread.pane.pinNamed", { title: str(row()?.title) || t("thread.pane.thisThread") })} onClick={() => pin(true)}>
              {t("thread.menu.pin")}
            </button>
          </div>
        )}
      </Show>
      {/* The slot row (7.3): the live preview of the screen this thread has, placed by the pane's width. */}
      <div class="th-slot" ref={(el) => (slotEl = el)}>
        <Show when={slotShown()}>
          <CuaPreview
            thread={props.id}
            active={cuaActive()}
            machine={machine()}
            here={hereMachine()}
            elsewhere={cuaElsewhere()}
            offline={offline()}
            reconnecting={reconnecting()}
            stopping={cuaStopping()}
            stopWaits={stopWaits()}
            onStop={cuaStop}
            pane={paneRoom().width}
            room={paneRoom().room}
            gutter={paneRoom().gutter}
            band={paneRoom().band}
            onBeforeExpand={measurePane}
            coarse={coarse()}
            phone={phone()}
            step={lastStep()}
            liveBar={liveShown()}
            takeover={cuaTakeover}
            toMac={/^mac/i.test(str(node()?.os))}
          />
        </Show>
        {/* A metered session's live screen (NI-P4): computer use's grammar; its bar while computer use holds the row. */}
        <Show when={liveShown()}>
          <LiveSessionPreview
            thread={props.id}
            pane={paneRoom().width}
            room={paneRoom().room}
            gutter={paneRoom().gutter}
            band={paneRoom().band}
            onBeforeExpand={measurePane}
            coarse={coarse()}
            phone={phone()}
            underCua={slotShown()}
            working={running()}
            shotsOpen={stripPanel() ? shotsOf() : null}
            onShots={openShots}
          />
        </Show>
      </div>
      <Show when={!covered()}>
        <ReadingDock question={find.open() || msgsRoom() < MSGS_ROOM.length ? null : (dockedQuestion()?.label ?? null)} gutter={docked().gutter} scroller={() => scroller} onQuestion={() => dockedQuestion() && jumpToLandmark(dockedQuestion()!)} />
      </Show>
      <div
        class={{ msgs: true, "msgs-over": deskOverFoot(), "msgs-over-up": deskOverFoot() && desk() === "needs" && !mobile() && !crafted() }}
        ref={(el) => (scroller = el)}
        onScroll={follow.onScroll}
        onClick={openFile}
        onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && openFile(e)}
      >
        {/* The turns above those drawn: a spacer, not padding, so the list can still shrink to its pane. As tall as the
            turns above and what is drawn above the first one, less what the first turn drawn has before it (virtual.ts). */}
        <Show when={list.span().start > 0}>
          <div class="vsp" aria-hidden="true" style={{ height: `${list.span().spacer}px` }} />
        </Show>
        <Show when={list.span().start === 0 && attachedAsk()}>
          {(id) => (
            <div class="th-ask">
              <AskInThread id={id()} parent={row()} running={running()} />
            </div>
          )}
        </Show>
        {/* A thread the device does not hold yet: what is known of it, until its window comes. */}
        {/* (Never one just started here, nor one with a message of the reader's drawn in it: what is known of it is that.) */}
        <Show when={turns().length === 0 && !attachedAsk() && !startedNow() && sentAhead().length === 0 && uploading() === 0 && (window()?.loading || window()?.failed)}>
          <div class="th-wait" aria-busy={window()?.loading ? "true" : undefined}>
            <Show when={window()?.failed} fallback={<p class="th-wait-line">{str(row()?.last_line) || t("thread.pane.loading")}</p>}>
              <p class="nil">{t("thread.pane.threadNotOpened")}</p>
            </Show>
          </div>
        </Show>
        {/* Older turns not read in yet, where they will land: they come on their own while the top is near, and can
            always be asked for. One button the whole while, so a focus on it stays through the pages. */}
        <Show when={hasEarlier()}>
          <div
            class="th-earlier"
            ref={(el) => (earlierBar = el)}
            aria-busy={busy() ? "true" : undefined}
            onFocusIn={() => (earlierFocus = true)}
            onFocusOut={leftEarlier}
          >
            <button type="button" class="lk more" aria-disabled={busy() ? "true" : undefined} onClick={showEarlier}>
              {/* Its words alone pulse while it loads: the focus ring around them stays whole. */}
              <span class="th-earlier-l">{t(busy() ? "thread.pane.loadingEarlier" : "thread.pane.showEarlier")}</span>
            </button>
          </div>
        </Show>
        {/* A new project's setup discussion opens under its capsule, which came to rest here as the project was made. */}
        <Show when={list.span().start === 0 && !hasEarlier() && row()?.project_setup === true && str(row()?.project)}>
          {(p) => <SetupTop project={p()} />}
        </Show>
        <For each={shown()} keyed={(t) => t.key}>
          {(t) => {
            // Read once a draw, however many parts of the bubble read it: an ask-opened one's words are cut from the
            // ask by reading what it carries (`stripAskContext`), which parses its list.
            const meText = createMemo(() => {
              const turn = t();
              if (turn.kind !== "me") return "";
              const aid = attachedAsk();
              return aid ? stripAskContext(turn.text, aid) : turn.text;
            });
            // What goes unseen with a brief (`CONTEXT_MARK`: ids, paths, a spec) is the agent's: never drawn, nor put
            // in an edit's field, and sent on as it was when the words are edited. Only a member's own in-app message
            // carries one (`mayCarryBrief`): one a channel brought in, or a contact's, is drawn whole, as it came.
            const meBriefable = () => {
              const turn = t();
              return turn.kind === "me" && mayCarryBrief(turn);
            };
            const meCut = () => (meBriefable() ? stripBriefContext(meText()) : { shown: meText(), tail: "" });
            const meShown = () => meCut().shown;
            const meFiles = () => (t() as Extract<Turn, { kind: "me" }>).files;
            // Whether its block is read (`mayCarryAttached`): never in one that came in on a channel or from a contact,
            // whose block is its sender's words, drawn, copied and read for the dictated mark as written.
            const meAttachable = () => {
              const turn = t();
              return turn.kind === "me" && mayCarryAttached(turn);
            };
            // Whether its tokens, links and ids are chips (`mayCarryInline`) and its dictation signature the mark
            // (`mayCarryDictated`): never in one a channel brought in or a contact's, whose words are drawn as written.
            const meInline = () => {
              const turn = t();
              return turn.kind === "me" && mayCarryInline(turn);
            };
            const meDictatable = () => {
              const turn = t();
              return turn.kind === "me" && mayCarryDictated(turn);
            };
            // Its row holds the versions' switcher: the next turn takes no margin of its own (message-actions.css).
            const [versioned, setVersioned] = createSignal(false, { ownedWrite: true });
            // Read from the messages before it, so asked again with every piece that streams in: told only as it changes.
            const tagged = createMemo(() => taggedModels(turns(), t()), { equals: (a, b) => a.size === b.size && [...a].every((x) => b.has(x)) });
            return (
              <Switch
                fallback={
                  // Always a [data-k] node, empty or not: the virtual list measures each turn by it.
                  // A message of files alone (a line's photo) is drawn too: only one with neither is nothing.
                  <Show when={meText().length > 0 || (meFiles()?.length ?? 0) > 0} fallback={<div class="me-nil" data-k={t().key} aria-hidden="true" />}>
                    <article class="me" data-bub="" data-k={t().key} data-vsw={versioned() ? "" : undefined}>
                      <h3 class="sr">{youSaid()}</h3>
                      <EditableMessage
                        thread={props.id}
                        seq={seqOf(t().key)}
                        text={meShown()}
                        hiddenTail={meCut().tail}
                        version={version()}
                        at={(t() as Extract<Turn, { kind: "me" }>).at}
                        // An edit takes words alone: a message that carries anything else (a photo sent from a
                        // line, or from the composer with or without words; comments, references) is never edited,
                        // or what it carries would be dropped. As a queued message (`Composer`).
                        editable={
                          ownMessage((t() as Extract<Turn, { kind: "me" }>).from, status()?.member) &&
                          !settled() &&
                          meText().trim().length > 0 &&
                          !(meAttachable() && readAttached(meText())) &&
                          !meFiles()?.length
                        }
                        // Copy takes what is drawn: what went unseen is already cut from a briefed message's words
                        // (`meShown`), and one that carries no brief is copied whole, as it is drawn; so is a block in one that may
                        // carry none (`meAttachable`).
                        copy={messageWords(meShown(), { stripBrief: false, stripAttached: meAttachable(), stripPastes: meInline() }) || undefined}
                        fork={canFork() && seqOf(t().key) > 0 ? forkAt(seqOf(t().key)) : undefined}
                        switcher={switches().get(seqOf(t().key))}
                        dictated={dictatedMessage(meText(), t().key === briefTurn(), meAttachable(), meDictatable())}
                        allowDictated={meDictatable()}
                        allowPastes={meInline()}
                        onPick={(n) => setPicked(n === current() ? null : n)}
                        onVersions={setVersioned}
                        onEdited={() => {
                          setPicked(null);
                          sentHere();
                        }}
                      >
                        <Show when={t().key === briefTurn() && splitBrief(meText())} fallback={<Said text={meShown()} mentions={(t() as Extract<Turn, { kind: "me" }>).mentions} thread={props.id} messageable={messageable()} files={meFiles()} allowAttached={meAttachable()} allowInline={meInline()} allowDictated={meDictatable()} />}>
                          {(b) => (
                            <BriefedWords
                              brief={b()}
                              target={briefDeliverable(meText())}
                              mentions={(t() as Extract<Turn, { kind: "me" }>).mentions}
                              thread={props.id}
                              messageable={messageable()}
                              files={meFiles()}
                              allowAttached={meAttachable()}
                              allowInline={meInline()}
                              allowDictated={meDictatable()}
                              onOpen={openBriefDeliverable}
                            />
                          )}
                        </Show>
                      </EditableMessage>
                    </article>
                  </Show>
                }
              >
                {/* The hub's own word and another agent's message: quiet rows inline, never the member's bubble. */}
                <Match when={t().kind === "sys"}>
                  <SystemMessage turn={t() as Extract<Turn, { kind: "sys" }>} thread={props.id} messageable={messageable()} open={sysOpen(t().key)} onToggle={() => toggleSys(t().key)} />
                </Match>
                <Match when={t().kind === "agent"}>
                  <AgentMessage turn={t() as Extract<Turn, { kind: "agent" }>} thread={props.id} messageable={messageable()} open={sysOpen(t().key)} onToggle={() => toggleSys(t().key)} />
                </Match>
                <Match when={t().kind === "fresh"}>
                  <FreshSeam turn={t() as Extract<Turn, { kind: "fresh" }>} />
                </Match>
                <Match when={t().kind === "divider"}>
                  <SessionDivider turn={t() as Extract<Turn, { kind: "divider" }>} />
                </Match>
                <Match when={t().kind === "handoff"}>
                  <HandoffSeam turn={t() as HandoffTurn} open={openHandoffs().has(t().key)} onToggle={() => toggleHandoff(t().key)} />
                </Match>
                <Match when={t().kind === "ag"}>
                  <AgentTurn
                    turn={t() as Extract<Turn, { kind: "ag" }>}
                    name={name()}
                    thread={props.id}
                    harness={str(row()?.harness) || null}
                    model={str(row()?.model) || null}
                    messageable={messageable()}
                    tagged={tagged()}
                    workOpen={(key) => openWork().has(key)}
                    onToggleWork={toggleWork}
                    onInspect={openRun}
                    tellFailure={tellFailure}
                    row={row()}
                    assistant={assistantThread()}
                    running={running()}
                    waitingByAction={waitingByAction()}
                    onJob={openJob}
                    forkAt={canFork() ? forkAt : null}
                    requestAt={(key) => requests().at.get(key)}
                    deliverables={placed().at.get(t().key)}
                    host={layout.host}
                    answers={answersOnly()}
                    last={t().key === lastAg()?.key}
                  />
                </Match>
              </Switch>
            );
          }}
        </For>
        <Show when={list.span().below > 0}>
          <div class="vsp" aria-hidden="true" style={{ height: `${Math.max(0, list.span().below - BETWEEN)}px` }} />
        </Show>
        <For each={sentAhead()} keyed={(p) => p.id}>
          {(p) => {
            // As the hub's copy will be drawn: never what goes unseen with a brief (`stripBriefContext`). A new thread's
            // first message sent with what it carries shows it from the start (`shown`), its chips over the words.
            const raw = createMemo(() => {
              const text = p().shown ?? p().text;
              const aid = attachedAsk();
              return aid ? stripAskContext(text, aid) : text;
            });
            // As its copy will read (#44299 P1-2): a brief, a block, inline chips and a dictation signature only where the
            // message it stands for may carry each, by who sent it (`via`, `by`) and whether the hub wrote its block
            // (`attached`). A contact's or a channel's words handed to a turn are drawn as written, never as the member's.
            const pBriefable = () => mayCarryBrief(saidBy(p()));
            const pAttachable = () => mayCarryAttached(saidBy(p()));
            const pInline = () => mayCarryInline(saidBy(p()));
            const pDictatable = () => mayCarryDictated(saidBy(p()));
            // The discussion's first message (`pendingBriefId`): its brief drawn as its copy's will be (`BriefedWords`).
            const briefed = () => p().id === pendingBriefId() && pBriefable();
            const sentDictated = () => dictatedMessage(raw(), briefed(), pAttachable(), pDictatable());
            // Whether its copy may be edited (`EditableMessage`'s `editable`): the member's own words, carrying nothing. Sent
            // with what it carries (`attached`), its copy ends with the hub's block, though these words have none yet.
            const editsLater = () => (!p().by || ownMessage(p().by, status()?.member)) && !p().via && !settled() && !p().attached && raw().trim().length > 0 && !(pAttachable() && readAttached(raw()));
            // Drawn as the reader sends it (not already waiting as the thread opened) and held at the top: its words come in
            // there (`me-in`). Any other just sent, at the end, grows out of the composer's corner (`arriveSent`): one
            // entrance each, on what the message holds and never on its own box, whose place on screen the hold reads.
            const entering = primedFor === props.id && pendingN(p().id) !== null && goesTop(p());
            let bubble: HTMLElement | undefined;
            onSettled(() => {
              // Held at the top: its words' own entrance (`me-in`), never this one too.
              if (entering) return;
              // The member's own words alone: a contact's or a channel's, handed to the turn while the member types, did not
              // come from this composer.
              if (bubble && pDictatable()) arriveSent(bubble, p().id, p().at);
            });
            return (
              <article class={entering ? "me me-snt me-in" : "me me-snt"} data-bub="" data-pending={p().id}>
                <h3 class="sr">{youSaid()}</h3>
                <div class="me-b" data-dict={sentDictated() ? "" : undefined} lang={bodyLang(raw())} ref={(el: HTMLElement) => (bubble = el)}>
                  <Show
                    when={briefed() && splitBrief(raw())}
                    fallback={
                      <Said
                        text={pBriefable() ? stripBriefContext(raw()).shown : raw()}
                        mentions={p().mentions}
                        thread={props.id}
                        messageable={messageable()}
                        allowAttached={pAttachable()}
                        allowInline={pInline()}
                        allowDictated={pDictatable()}
                      />
                    }
                  >
                    {(b) => (
                      <BriefedWords
                        brief={b()}
                        target={briefDeliverable(raw())}
                        mentions={p().mentions}
                        thread={props.id}
                        messageable={messageable()}
                        allowAttached={pAttachable()}
                        allowInline={pInline()}
                        allowDictated={pDictatable()}
                        onOpen={openBriefDeliverable}
                      />
                    )}
                  </Show>
                  {/* Its dictated mark as its copy will carry it, so the bubble does not grow when the copy lands. */}
                  <MeDictated when={sentDictated()} />
                </div>
                {/* The row its copy will carry (its time and its actions), so the message does not grow when the copy takes its
                    place. */}
                <span class="me-tl" data-three={editsLater() && canFork() ? "" : undefined}>
                  <Stamp at={p().at} class="me-ts" />
                  {/* The same actions its copy will have, dimmed and not pressable yet (`soon`, message-actions.css): its time
                      stands where it will stay. */}
                  <For each={["i-copy", ...(editsLater() ? ["i-edit"] : []), ...(canFork() ? ["i-fork"] : [])]}>
                    {(i) => (
                      <span class={i === "i-copy" ? "ib me-copy soon" : "ib soon"} aria-hidden="true">
                        <Ic i={i} class="ic s" />
                      </span>
                    )}
                  </For>
                </span>
              </article>
            );
          }}
        </For>
        {/* Sent while its files upload (`uploadSend.ts`): the bubble it will be, until they are kept and it goes. */}
        <UploadBubbles thread={props.id} messageable={messageable()} />
        {/* The reply's sender, before its reply (`senderAhead`): the real turn's own markup and place, which takes over in the
            frame it comes, with no entrance. Unsaid to a reader: the live line under it says what goes on. */}
        <Show when={senderAhead()}>
          <article class="ag" data-ahead="" aria-hidden="true">
            <h3 class="hd">
              <Show when={assistantThread()} fallback={<Pg harness={str(row()?.harness) || str(runsAs()?.harness) || null} />}>
                <AssistantAvatar size={28} fallback={<Pg harness={str(row()?.harness) || null} />} />
              </Show>
              {name()} <Show when={senderModel()}>{(words) => <span class="role">{words()}</span>}</Show>
            </h3>
          </article>
        </Show>
        <For each={inlineCurrent()} keyed={(t) => t.key}>
          {(t) => inlineRow(t)}
        </For>
        {/* Files no turn read in holds (a thread with no agent turn): at the end, and only then. A file of a turn above
            Show earlier waits for that turn, never here (deliverablePlacement.ts); More opens it meanwhile. */}
        <LooseDeliverables thread={props.id} list={placed().loose} host={layout.host} />
        {/* Renders (NI-W7): a pre-flight's Approve, a live render's progress, a working asset's Preview. */}
        <MediaRenderCards
          renders={renders.list()}
          open={(id, compare) => openDeliverable(props.id, id, layout.host, compare)}
          revisionsOf={(id) => threadFiles.list().find((d) => d.id === id)?.revision_count ?? 0}
          onChanged={renders.refresh}
        />
        {/* Views and pins this thread suggested, not on the sidebar until the member pins one (Sidebar Pages S4). */}
        <DraftViewCards thread={props.id} />
        <For each={looseAsks()}>
          {(a) => (
            // One card whether or not the owner stands on it: the owner climbs off the moment it is answered (or another
            // ask comes), and a card drawn anew for that would lose what is typed in it and what it still takes.
            <div class={a === perchOn() ? "desk-perched" : "desk-loose"}>
              <Show when={a === perchOn()}>
                <span class="pal-perch" aria-hidden="true">
                  <DeskPal owner={owner()} size={DESK.perch} clip={deskClip()} facing="right" />
                </span>
              </Show>
              <AskInThread id={a} parent={row()} running={running()} />
            </div>
          )}
        </For>
        <For each={requests().loose}>{(id) => <AccessRequestCard id={id} />}</For>
        {/* The sign-in sheet a suggestion's Connect opens over the thread (Integrations 8.1). */}
        <SetupHost />
        <Show when={!parked()}>
          <ShownOnce />
        </Show>
        {/* Computer use at the end of the flow, in this order, directly above the live line: the recovery card, the
            wait line and the screen line (7.3; C3, C4). */}
        <Show when={access() || waiting() || (cuaActive() && (previewHidden() || !pipOn()))}>
          <div class="cua-end">
            <Show when={access()}>
              {(step) => (
                <section class="cua-rc" data-error={step().errorKind || undefined}>
                  <CuaAccessPanel
                    id={`cua-rc-${props.id}`}
                    node={str(node()?.id) || cuaNodeId()}
                    mode="recovery"
                    here={hereMachine()}
                    thread={props.id}
                    onTriedAgain={() => {
                      triedAgain(step().id);
                      sentHere();
                    }}
                  />
                </section>
              )}
            </Show>
            <Show when={waiting()}>
              {/* Only the words are a live region: Cancel wait, in one, would never be made inert behind a modal. */}
              <p class="cua-wl">
                <Ic i="i-clock" class="ic s" />
                <span class="cua-wl-t" role="status">
                  {waiting()}
                </span>
                <button type="button" class="btn" aria-disabled={cuaStopping() ? "true" : undefined} aria-busy={cuaStopping() ? "true" : undefined} onClick={() => !cuaStopping() && cuaStop()}>
                  {t("thread.pane.cancelWait")}
                </button>
              </p>
            </Show>
            <Show when={cuaActive() && (previewHidden() || !pipOn())}>
              <div class="cua-wl">
                <Ic i="i-laptop" class="ic s" />
                <span class="cua-wl-t" role="status" data-held={cuaTakeover.held() ? "" : undefined}>
                  {cuaTakeover.held() ? controlSaid(cuaTakeover) : screenLine(machine(), hereMachine())}
                </span>
                <Show when={pipOn()}>
                  <button type="button" class="lk" onClick={() => setPreviewHidden(false)}>
                    {t("thread.menu.showPreview")}
                  </button>
                </Show>
                {/* The agent held back with no picture at all: the person works on the machine itself. */}
                <Show when={cuaTakeover.offered() && cuaTakeover.owner()}>
                  <button
                    type="button"
                    class="btn lsp-takeover"
                    data-taken={cuaTakeover.held() && !cuaTakeover.elsewhere() ? "" : undefined}
                    aria-disabled={cuaTakeover.asking() ? "true" : undefined}
                    aria-busy={cuaTakeover.asking() ? "true" : undefined}
                    onClick={() => (cuaTakeover.held() ? cuaTakeover.handBack() : cuaTakeover.take())}
                  >
                    {t(cuaTakeover.held() ? "thread.live.handBack" : cuaTakeover.asking() === "human" ? "thread.live.takingOver" : "thread.live.takeOver")}
                  </button>
                </Show>
                <button type="button" class="btn" aria-disabled={cuaStopping() ? "true" : undefined} aria-busy={cuaStopping() ? "true" : undefined} onClick={() => !cuaStopping() && cuaStop()}>
                  {cuaStopping() ? t("thread.pane.stopping") : stopCuaWord()}
                </button>
                <Show when={stopWaits()}>
                  <p class="cua-wait q" role="status">
                    {stopWaitLine(machine())}
                  </p>
                </Show>
              </div>
            </Show>
          </div>
        </Show>
        <Show when={liveEndKind() === "waiting"} fallback={
          <Show when={ownLine()} fallback={<Show when={!trayWaits() || runsBeside() || sentSays() || senderAhead()}><Live turn={liveAg()} running={live()} thread={props.id} sent={sentSays()} hold={!!senderAhead()} sandbox={str(row()?.sandbox_status)} leaseWait={parseLeaseWait(row()?.lease_wait)} stop={!messageable()} stopping={stopping()} onStop={stop} /></Show>}>
            {(said) => (
              // The live end names exactly one thing (7.2): a question for the member, Stuck, or a question to another
              // thread. What holds the turn in the background group, and the group at rest, are the group's line.
              <div class="live in le" data-le={said().kind}>
                <p class="tk">
                  <Ic i={said().kind === "stuck" ? "i-fail" : said().kind === "you" ? "i-ask" : "i-clock"} class={said().kind === "stuck" ? "ic s tk-i bad" : "ic s tk-i"} />
                  <span class="pls le-t" role="status">
                    {said().text}
                  </span>
                  <Show when={said().kind === "stuck"}>
                    <span class="q le-s">{t("thread.pane.noActivity")}</span>
                  </Show>
                  {/* Its Stop only where the thread has no composer (as the running line's): one with a composer stops
                      from there, a single Stop on screen; pressed there, "Stopping" says so here too, no second button. */}
                  <Show
                    when={live() && !messageable()}
                    fallback={
                      <Show when={live() && stopping()}>
                        <span class="q" role="status">
                          {t("thread.pane.stopping")}
                        </span>
                      </Show>
                    }
                  >
                    <button type="button" class="btn" aria-label={t("thread.pane.stopTurn")} disabled={stopping()} aria-busy={stopping() ? "true" : undefined} onClick={() => stop()}>
                      {t(stopping() ? "thread.pane.stopping" : "thread.pane.stop")}
                    </button>
                  </Show>
                </p>
              </div>
            )}
          </Show>
        }>
          <SlotWait thread={props.id} project={str(row()?.project) || null} queued={(row()?.queued as Row[] | undefined) ?? []} composer={messageable()} wait={slotWait()} />
        </Show>
        {/* The room below a message just sent (Prompt-to-Top, `markAnchor`): out of the turns' flow, always last. */}
        <div class="sr th-reach" aria-hidden="true" ref={(el) => (reachBox = el)} />
      </div>
      {/* A window jumped to, away from the live tail (Find, Wave F): the day on screen and the way back. */}
      <div class="tf-foot">
        <HistoricalJumpBanner detached={detached()} at={viewAt()} onLatest={toLatest} />
      </div>
      <Show when={row()}>
        <Desk
          owner={owner()}
          clip={palMotion()}
          state={desk()}
          status={deskLine()}
          name={name()}
          purpose={purpose()}
          assistant={assistantThread()}
          composer={messageable()}
          perched={!!perchOn()}
          away={away() && !detached()}
          onJump={() => {
            if (!scroller) return;
            endJump();
            if (detached()) return toLatest();
            // A reply parked below the fold (or a prompt held at the top) let go of, its room with it: to the end.
            anchorDrop();
            // Jump to latest is the reader's own say: a flick just before it (`own()`, 1.2s) no longer counts, so the
            // scroll its band going makes is never read as the reader scrolling up again.
            follow.stuck = true;
            follow.upAt = -Infinity;
            follow.intent = -Infinity;
            setAway(false);
            // The page brought up to date now, before the end is read: not after, leaving it short (a band that keeps its
            // row gives its 44px back as it goes; one laid over the thread's foot moves nothing).
            flush();
            glideToEnd({
              now: true,
              // Held a moment as a thread opening is: a flick's scroll still coasting on the compositor after the tap
              // (no input of the reader's behind it) is put back at the end; their own next input lets go at once.
              done: () => {
                follow.reopen();
                follow.opened(250);
              },
            });
            follow.watchEnd();
          }}
          wide={wide()}
          mobile={mobile()}
          errorAtEnd={errorAtEnd()}
          pals={!crafted()}
          room={msgsRoom()}
          onWide={(w) => {
            if (w === wide()) return;
            setWide(w);
            // Told from the Desk's own resize watch, after the thread's: what its band moves is put right before the
            // frame is drawn, not a frame later. Once what told it is done: the Desk's first measure is told from its
            // `onSettled`, where the page may not be brought up to date (a dev build stops every update for it).
            queueMicrotask(() => {
              if (!follows() || !scroller || !scroller.isConnected) return;
              flush();
              endNow();
            });
          }}
        />
      </Show>
      {/* The background group (T4): one line above the composer that counts what is alive in the background, and says
          "Waiting on" while the thread waits on it. A thread with no composer has its Stop there while a turn waits.
          Above it, under the same one hairline, what waits for the next turn while one streams (`inlineNext`): folded
          to "Queued N" until opened, its rows still `data-q` (never `data-k`: the list measures only the turns). */}
      <div class="th-foot">
        <QueuedNext thread={props.id} items={inlineNext()} row={inlineRow} onGone={focusComposer} room={footRoom} field={composerField} />
        <Tray thread={props.id} items={trayItems()} waiting={trayWaits()} stop={!messageable() && live() && trayWaits()} onStop={stop} onJob={openJob} onShow={(b) => (b.startsWith(RENDER_BLOCK_PREFIX) ? showRender(b.slice(RENDER_BLOCK_PREFIX.length)) : showCard(b))} onGone={focusComposer} ready={trayReady()} room={footRoom} field={composerField} />
        <Show when={toVerify()}>
          {(turn) => (
            <Loading>
              <VerificationCard thread={props.id} turn={turn()} turns={turns()} waits={heldFailed(row())} project={str(row()?.project) || null} onSent={sentHere} onGone={focusComposer} />
            </Loading>
          )}
        </Show>
      </div>
      <JobSheet job={jobOpen()} onClose={() => setJobOpen(null)} />
      {/* "Fork thread?": the one confirm every Fork here asks through (requestFork), mounted once, open for this thread's. */}
      <Show when={!parked()}>
        <ForkConfirm thread={props.id} />
      </Show>
      <MoveTo
        open={moving()}
        thread={props.id}
        title={str(row()?.title)}
        current={str(row()?.project) || null}
        projects={m.projects()}
        onClose={() => setMoving(false)}
        row={row()}
        turns={turns()}
        stopping={stopping()}
        running={running()}
        queued={queued()}
        messageable={messageable()}
        settled={settled()}
        onResent={sentHere}
      />
      {/* A project's task, a helper or a routine's run is read here, not messaged: no composer, nothing to cite into. */}
      <Show when={messageable()}>
        <Show when={!parked()}>
          <SelectionMenu onCite={(excerpt, comment) => addCite(props.id, excerpt, comment)} within={() => scroller} />
        </Show>
        <Composer
          thread={props.id}
          row={row()}
          onSent={sentByComposer}
          drawn={sentAhead()}
          ahead={aheadNow}
          historyPage={composerHistoryPage}
          moreHistory={moreHistory}
          running={running()}
          ranAhead={ranAhead()}
          openSeq={activeOpenSeq()}
          name={name()}
          palIn={restIn()}
          pal={restIn() ? <DeskPal owner={owner()} size={DESK.rest} clip={palMotion()} facing="right" /> : undefined}
          // A thread with nothing in it yet, once read in: typing starts at once (a new discussion's own composer does
          // the same).
          autoFocus={fresh() && sentAhead().length === 0}
        />
      </Show>
      {/* The lineage panel: beside the pane from 900px of host, over its end under that; closed until opened (T6). */}
      {/* A file beside the thread (11.2): the Deliverable Surface in the Side Panel, in the lineage's place. */}
      <Show when={besideKey()} keyed>
        {(_key) => {
          /**
           * The file beside, or the last one while it goes: Close takes it out of the store before this host is gone, and
           * the shared surface may still read its props in that moment (never a read of nothing, P1-2).
           */
          let was: Beside | null = null;
          const b = (): Beside => (was = beside() ?? was)!;
          const machines = useSharedRows("node");
          /**
           * A machine's file's address in Files: none while its path is the thread's own (`out/index.html`) and the
           * thread's folder is not known here (its node chose one). Files can't read such a path; the thread can. None
           * either where its machine is no paired one (`pairedMachine`): a thread's cloud sandbox's link, so a file there
           * is never offered Files (Open in Files, Expanded at its Files address) or a pin to the sidebar.
           */
          const nodeFilesAt = (t: DeliverableTarget) => {
            const at = t.kind === "node" ? filesPlaceAt(props.id, t.path, t.node) : null;
            return at && pairedMachine(at.node, machines.rows(), machines.loaded()) ? at : null;
          };
          /** Goes to that address. It is a file, shown here already: Files opens it in its reader, no folder read first. */
          const toFiles = (at: { node: string; path: string }, view?: "expanded" | "compare") => {
            markFile(at.node, at.path);
            go({ project: null, screen: { kind: "files", node: at.node, path: at.path, ...(view ? { view } : {}) } });
          };
          /** Open in Files, for a file that has that address. */
          const openFiles = () => {
            const at = nodeFilesAt(b().target);
            return at ? () => toFiles(at) : undefined;
          };
          /** Whether the file has an address of its own to be Expanded at (else it is Expanded in place). */
          const routedOf = (t: DeliverableTarget) => t.kind === "deliverable" || t.kind === "page" || !!nodeFilesAt(t);
          /** Expanded (or Compare) from beside the thread: to the file's own address where it has one, else in place. */
          const expand = async (p: "fullpage" | "compare") => {
            const t = b().target;
            const at = nodeFilesAt(t);
            const routed = routedOf(t);
            if (!routed || phone()) return setBesideView(props.id, p === "compare" ? "compare" : "expanded");
            // Expanding from beside the thread pushes an entry: Back returns here, with the file still beside. A
            // deliverable (or a page) Expanded is the same shared surface at its own address (2.2, 2.3): no close steps,
            // nothing mounted again, the sheet, scroll, zoom, selection, draft and Notes as they were.
            if (t.kind === "deliverable") keepBehind(t.id);
            // The thread goes from the screen: where the reader was is kept, so Back lands there (`#31183`).
            if (t.kind !== "node") keepForBack(props.id, readingNow(), (sc) => sc.kind === "deliverable" && sc.id === (t.kind === "deliverable" ? t.id : (t as { page: string }).page));
            if (t.kind === "deliverable") go({ project: routeProject(), screen: { kind: "deliverable", id: t.id, ...(b().rev ? { rev: b().rev! } : {}), ...(p === "compare" ? { view: "compare" as const } : {}) } });
            else if (t.kind === "page") go({ project: routeProject(), screen: { kind: "deliverable", id: t.page, page: true } });
            else if (at) {
              // Files shows the file with its own reader: the thread's screen and its file go, close steps first (R-5).
              if (!(await mayLeaveBeside(props.id))) return;
              keepForBack(props.id, readingNow(), (sc) => sc.kind === "files" && sc.path === at.path);
              toFiles(at, p === "compare" ? "compare" : "expanded");
            }
          };
          // On a phone a file opens its Full screen, never a panel over the thread (2.1).
          const surfacePlacement = (): DeliverablePlacement => (phone() ? "mobile" : b().view === "compare" ? "compare" : b().view === "expanded" ? "fullpage" : "panel");
          /**
           * A move in place that ran the surface's close steps (Compare from the panel or a phone) mounts the file again,
           * as a close would (`#14990` P2-N1). Expand and back run none: the same mount (`#59658`).
           */
          const movedInPlace = (from: DeliverablePlacement, to: DeliverablePlacement) => {
            if (placementCloses(from, to)) remountSurface();
          };
          /**
           * Expanded in place, the file takes the window as one at its own address does: the sidebar folds, back as it was
           * once the file is in the panel again, closed, or the thread is left. Never one of two panes: the other thread is
           * read beside it.
           */
          const focus = useExpandedFocus(() => !!beside()?.view && !props.split && !isPopoutWindow());
          /** Compare in place back to the Side Panel, its close steps already run: the file is mounted again. */
          const toPanel = () => {
            setBesideView(props.id, undefined);
            remountSurface();
          };
          /** Expanded in place back to the Side Panel: nothing closes, the file stays as it is (`#59658`). */
          const backToPanel = () => (b().view === "expanded" && !phone() ? () => setBesideView(props.id, undefined) : undefined);
          /** Escape's way back, as the bar's: from Compare the close steps come first. */
          const collapse = async () => {
            const back = backToPanel();
            if (back) return back();
            if (await mayLeaveBeside(props.id)) toPanel();
          };
          /** What the file is called before it is read: as the thread's list, its message or its path has it. */
          const hintOf = (t: DeliverableTarget): string | null => {
            if (t.kind === "deliverable") return threadFiles.list().find((d) => d.id === t.id)?.name ?? null;
            if (t.kind === "node") return t.path.split(/[\\/]/).pop() || null;
            return t.kind === "page" ? null : t.name;
          };
          // Pin to sidebar from beside the thread (Sidebar Pages S4, Surface 5), as Expanded and Files offer it: a
          // Deliverable on its own project's sidebar (Home's for one of no project), once read so whether it is archived
          // is known; a machine's file on Home's. A page an agent made before the terms were locked is no Deliverable.
          const [record, setRecord] = createSignal<DeliverableRecord | null>(null, { ownedWrite: true });
          const views = useViews();
          const shownRecord = () => {
            const t = b().target;
            const r = record();
            return t.kind === "deliverable" && r?.id === t.id ? r : null;
          };
          const pinScope = () => shownRecord()?.project ?? null;
          const deliverablePin = () => {
            const t = b().target;
            return t.kind === "deliverable" && shownRecord() ? pinOf(views(), t.id, pinScope()) : null;
          };
          const sidebarPin = () => {
            const t = b().target;
            if (t.kind === "deliverable") {
              const r = shownRecord();
              return r ? deliverablePinState(deliverablePin(), r.archived) : null;
            }
            const at = nodeFilesAt(t);
            return at ? { pinned: !!filePin(views(), at.node, at.path, null) } : null;
          };
          const toggleSidebarPin = (pinned: boolean) => {
            const t = b().target;
            if (t.kind === "deliverable") return void toggleDeliverablePin(views, t.id, pinScope(), pinned);
            const at = nodeFilesAt(t);
            if (at) void toggleFilePin(views, { node: at.node, path: at.path, name: at.path.split("/").pop() || at.path }, null, pinned);
          };
          return (
            <FileFrame host={layout.host} phone={phone()} expanded={!!b().view && !phone()} empty={fresh()} onClose={() => leaveBeside(props.id)} onCollapse={collapse}>
              {/* The app's one shared surface (sharedSurface.tsx): Expanded at its own address takes the same mount. */}
              <SharedSurface
                // False once the file was closed (Close, Escape, the lineage): the shared surface lets it go at once.
                held={!!beside()}
                target={b().target}
                rev={b().rev ?? null}
                // The thread's own list read the file's newest state as its turn settled: the panel reads it again at
                // once, never on its next timed read (an agent's V2 shows as soon as it is committed or proposed).
                refreshKey={besideRefresh()}
                // Version history's `Rev N ▾` beside the thread: the panel shows that revision, and Expanded carries it.
                onPickRevision={(r, opts) => setBesideRev(props.id, opts?.latest ? null : String(r.seq))}
                note={b().note ?? null}
                notesOpen={!!b().note}
                placement={surfacePlacement()}
                context="thread"
                closeCheck={(c) => setBesideCheck(props.id, c)}
                // The surface ran its close steps already: the file goes, however it is shown (`i-beside` puts it back in the panel).
                onClose={() => closeBeside(props.id)}
                siblings={besideFiles()}
                nameHint={hintOf(b().target)}
                onPlacementChange={(p) => {
                  const from = surfacePlacement();
                  if (p === "panel") {
                    setBesideView(props.id, undefined);
                    return movedInPlace(from, p);
                  }
                  if (p !== "fullpage" && p !== "compare") return;
                  // In place (a phone, a file with no address of its own): the same frame.
                  const inPlace = phone() || !routedOf(b().target);
                  // Expanded at its own address: the same mount.
                  void expand(p);
                  if (inPlace) movedInPlace(from, p);
                }}
                canShowBeside={!!b().view && fileMode(layout.host() - sidebarReturns(), false) === "beside"}
                onOpenInFiles={openFiles()}
                onSaid={(w) => toast(w)}
                onLoaded={(l) => setRecord(l.deliverable)}
                onPhase={focus.onPhase}
                appSidebar={focus.appSidebar()}
                sidebarPin={sidebarPin()}
                onToggleSidebarPin={toggleSidebarPin}
                onUnpinSidebar={deliverablePin() ? () => void unpinRow(deliverablePin()!) : undefined}
              />
            </FileFrame>
          );
        }}
      </Show>
      {/* Find's linked results (Locked Option A): the one side region's 320px, the lineage stepped aside. */}
      <Show when={findPanel()}>
        <SearchFrame host={layout.host} phone={phone()} onClose={() => find.toggle("linked")}>
          <SearchSidePanel find={find} thread={props.id} onClose={() => find.toggle("linked")} id={`tfp-${props.id}`} />
        </SearchFrame>
      </Show>
      {/* A metered session's screenshots (NI-P4): the one side region's 320px, as Find's linked results stand. */}
      <Show when={stripPanel() ? shotsSession() : null}>
        {(s) => <SessionScreenshotStrip session={s()} host={layout.host} phone={phone()} onClose={() => setShotsOf(null)} />}
      </Show>
      {/* The thread's Deliverables and files (Wave N13): the one side region's 320px, as Find's linked results stand. */}
      <Show when={assetsPanel()}>
        <AssetsFrame host={layout.host} phone={phone()} onClose={closeAssets} id={`tea-${props.id}`}>
          <ThreadAssetsDrawer assets={assets()} onClose={closeAssets} onOpen={openAsset} onJump={jumpToAsset} canJump={(a) => !!a.turnKey && turnKeys().has(a.turnKey)} />
        </AssetsFrame>
      </Show>
      {/* The Turn Scrubber (Wave N13): the rail in the end gutter and its Turn Outline. */}
      <Show when={!covered()}>
        <TurnScrubber
          id={`teo-${props.id}`}
          landmarks={landmarks}
          active={activeMark}
          aligned={markAligned}
          more={() => !!window()?.more}
          busy={busy}
          onEarlier={showEarlier}
          rail={railOn}
          box={railBox}
          coarse={finger}
          open={outlineOpen}
          setOpen={setOutlineOpen}
          pinned={outlinePinned}
          mode={olMode}
          filter={outlineFilter}
          setFilter={setOutlineFilter}
          mac={onMac()}
          onJump={jumpToLandmark}
          onStep={stepMark}
          returnFocus={() => moreBtn}
        />
      </Show>
      <LineageFrame layout={layout}>
        <LineagePanel lineage={shownLineage()} current={runLin()?.own()?.key ?? null} onHide={(e) => layout.press(e)} onShow={showFromLineage} onFollow={followFromLineage} id={`lnp-${props.id}`} />
      </LineageFrame>
    </section>
  );
}

function createEffectAfter<T>(compute: () => T, apply: (v: T) => void) {
  createEffect(compute, apply);
}

export type { Row };
export { canMessageThread };
