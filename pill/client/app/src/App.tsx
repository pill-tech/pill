import { REVIEW, offered } from "./craft/which";
import { For, Match, Show, Switch, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { contactWiki, projectWiki } from "./wiki/scope";
import { SentPasteHost } from "./thread/PasteModal";
import { startedHere } from "./thread/pendingCreate";
import { Project } from "./project/Project";
import { searching, setSearching } from "./search/state";
import { closeGoTo, goToOpen, isGoToShortcut, openGoTo } from "./files/goToState";
import { ModelContext, makeModel, useModel } from "./model";
import { cleanWords } from "./attach/entityMeta";
import { ShownOnce, holdsOnce } from "./asks/ShownOnce";
import { back, brief, canGoBack, canGoForwardHistory, drawer, go, goForward, hashOf, onNavTransition, openThread, outcomeKey, parseHash, phone, place, settingsAt, shownEntry } from "./route";
import { installNavKeys } from "./shell/navKeys";
import { installAppShortcuts, installHoldToggle, isSearchShortcut } from "./shell/shortcuts";
import { ScreenTrail } from "./shell/ScreenTrail";
// Loaded with the app: it tells the router what stands above each screen (`registerStructure`).
import "./shell/breadcrumbs";
import { clearShownFrame, publishShownFrame, sameShownFrame, type ShownFrame } from "./shell/shownPlace";
import type { Place, Screen } from "./route";
import { Column, Foot, Header, HealthPanel, Rail, SettingsSide, useChatThreadIds } from "./shell/Sidebar";
import { SidebarEdges, sidebarCollapsing, sidebarOff, sidebarStyle } from "./shell/SidebarResize";
import { Dock, MoreSheet, dockOn } from "./shell/Dock";
import { seedPane, watchPane } from "./shell/viewport";
import { inboxWide, setInboxBeside } from "./shell/inboxSplit";
import { isReviewQueueActive } from "./asks/reviewQueue";
import { collapseExpandedAsk, expandedAskId, isAskExpanded } from "./asks/askExpand";
import { openedFromList } from "./asks/focusQueue";
import { frameStill } from "./kit/motion";
import { playPhoneTransition } from "./shell/spatialTransition";
import { startPressTint } from "./shell/pressTint";
import { useArriving } from "./kit/arriving";
import { BulkBar, SweepPill, ThreadActions, settleManySaid, settleSaid, useThreadGroups } from "./shell/settle";
import { createSweep, lastPointerType } from "./shell/sweep";
import { swipeable } from "./shell/swipe";
import { SwipeLead, swipeLeadFull } from "./kit/SwipeLead";
import { PendingRow, Windowed } from "./shell/window";
import { Notices, WaitingOnYou, WorkingNow } from "./glance/Glance";
import { HomeOverview } from "./glance/HomeOverview";
import { today } from "./glance/model";
import { GettingStarted } from "./home/GettingStarted";
import { LISTS } from "@pill/sync";
import { mode } from "./theme";
import { status, the, useList, useListLoaded, useRow, warm } from "./sync";
import "./features";
import { inboxHistoryActive } from "./asks/historyOffered";
import { visiting } from "./asks/inboxVisit";
import { inboxScopeOf } from "./asks/inboxScope";
import { keepOverview, overviewOffered, overviewSaid } from "./project/overviewOffered";
import { terminalAway, terminalOffered } from "./terminal/offered";
import { t } from "./i18n/t";
import { reuseLeft } from "./terminal/projectTarget";
import { ASSISTANT_NAME, Ic, now, str } from "./ui";
import { lastTurnAt, lastTurnTitle, shortAgo, threadTitle } from "./shell/threadOrder";
import { hasDraft } from "./drafts";

import { Composer, SnippetModal, VaultPicker, mayAutoFocusPointer } from "./thread/Composer";
import { UpdateBanner, desktopStanding, desktopUpdate } from "./shell/Update";
import { countsDown, standingOf } from "./shell/desktopStanding";
import { AppImageCard, AppImageSaid } from "./shell/appImageHome";
import { UpdatingHub, updatingOverDock } from "./shell/Updating";
import { confirmMobileOtaBoot } from "./shell/mobileOtaBoot";
import { exposeSplitHooks, focusOtherSplitPane, isSplitShortcut, mini, paneFocusKey, splitShown, toggleSplitPane } from "./shell/splitPane";
import { PriorityDialog } from "./outcome/Priority";
import { CopyToast } from "./CopyId";
import { UndoToast } from "./asks/UndoToast";
import { Announcer } from "./shell/Announcer";
import { registerDeliverableMic, registerDeliverableVoiceHost } from "./deliverables/mic";
import { NoteRefPicker } from "./deliverables/notes/noteRefPicker";
import { overlayShown } from "./deliverables/overlayStore";
import { VoiceButton } from "./dictation/VoiceButton";
import { VoiceBar, VoiceNotice, useVoiceHost } from "./dictation/voiceHost";
import { BridgeRuntime, leftRowOf } from "./shell/BridgeRuntime";
import { peeking, setPeeking } from "./shell/swipePeek";
import { appLocked } from "./shell/appLockState";
import { InitialSyncGate, SyncChromeHost, SyncChromeStatus, SyncOfflineBar, bindSyncChrome } from "./shell/InitialSync";
import { SessionChromeHost } from "./shell/SessionChromePill";
import { syncSettled, useSync } from "./shell/hub";
import { FRESH_PANE, focusAfterNew, focusFreshComposer, hasBlockingDialog, isApplePlatform, isNewThreadShortcut } from "./shell/newShortcut";
import { NewTargetPicker } from "./shell/NewTargetPicker";
import { useOpenOnBoot } from "./settings/openOnBoot";
import { onSettingsRecord } from "./settings/state";
import { readSettingsRecord } from "./settings/accountsRead";
import { asked as addingToVault } from "./settings/vaultAddState";
import { isOpen as addingProject } from "./project/newProjectState";
import { isPopoutWindow, takePopoutClick, threadPopoutTarget, usePopoutNavigation } from "./shell/popout";
import { PopoutBar } from "./shell/PopoutBar";
import { nameDir } from "./hive/nameDir";
import { host, later, nothing } from "./kit/later";
import { ahead, wakeOn } from "./shell/ahead";
import type { Part } from "./shell/ahead";
import { composerSyncFirst } from "./composerSyncLater";
// The mark of a running thread (`.mk`) is drawn by the making screens' sheet too: with the first list that shows one.
import "./design/making.css";

// Screens off the first screen's path, each fetched after it: the boot parses and runs only what it draws. Two waves,
// one part after another, once the launch is over (`shell/ahead.ts`). `SOON`: the composer's sync, ahead of every screen
// (`composerSyncLater.ts` says why), the thread pane, what any screen may open over itself (Search, the menus, a review, a
// file), then the screens a press on the sidebar opens. `LATER`: the rest. One needed sooner is asked for by what opens it
// (`wakeOn`, and `wanted` in the app below). A page opened at one of the first wave's addresses waits for it before
// anything is drawn (`firstScreen`), as when it came with the app.
const ThreadPane = later(() => import("./shell/SplitWorkspace"), "PrimaryThreadPane");
const AskCard = later(() => import("./asks/AskCard"), "AskCard", nothing);
const NoticeView = later(() => import("./asks/NoticeView"), "NoticeView");
const DeliverablePage = later(() => import("./deliverables/DeliverablePage"), "DeliverablePage");
const Wiki = later(() => import("./wiki/Wiki"), "Wiki");
const Runs = later(() => import("./runs/Runs"), "Runs");
const RolesScreen = later(() => import("./roles/RolesScreen"), "RolesScreen");
// A project's own page, where the hub offers it: small, and alone, as it is the first screen of a page opened at a project.
const ProjectOverview = later(() => import("./project/ProjectOverview"), "ProjectOverview", undefined, true, true);
const SettingsPlace = later(() => import("./settings/Settings"), "SettingsPlace");
const ViewRoute = later(() => import("./views/ViewRoute"), "ViewRoute");
// What the frame mounts once and draws only when something opens it (`host`).
const Search = host(() => import("./search/Search"), "Search");
const GoTo = host(() => import("./files/GoTo"), "GoTo");
const EntityHoverHost = host(() => import("./attach/EntityHover"), "EntityHoverHost");
const ContextMenuHost = host(() => import("./kit/ContextMenuHost"), "ContextMenuHost");
const SettingsHost = host(() => import("./settings/Settings"), "SettingsHost");
const VaultAddHost = host(() => import("./settings/VaultAdd"), "VaultAddHost");
const NewProjectHost = host(() => import("./project/NewProject"), "NewProjectHost");
const OnboardingHost = host(() => import("./onboarding/Onboarding"), "OnboardingHost");
const HiveReviewModal = host(() => import("./wiki/HiveReviewModal"), "HiveReviewModal");
const WikiMoveDialog = host(() => import("./wiki/WikiMove"), "WikiMoveDialog");
const DismissHost = host(() => import("./asks/DismissAsk"), "DismissHost");
const ReviewHost = host(() => import("./review/Review"), "ReviewHost");
const DeliverableOverlayHost = host(() => import("./deliverables/DeliverableOverlay"), "DeliverableOverlayHost");
const SharedSurfaceHost = host(() => import("./deliverables/sharedSurface"), "SharedSurfaceHost");
const DesktopCountdownHost = host(() => import("./shell/DesktopCountdown"), "DesktopCountdownHost");
const WhatsNewHost = host(() => import("./shell/WhatsNew"), "WhatsNewHost");
const MobileOtaHost = host(() => import("./shell/MobileOtaModal"), "MobileOtaHost");
const MobilePushPromptHost = host(() => import("./shell/MobilePushPrompt"), "MobilePushPromptHost");
const SplitWorkspace = host(() => import("./shell/SplitWorkspace"), "SplitWorkspace");
const MiniActivityPill = host(() => import("./shell/MiniActivityPill"), "MiniActivityPill");
const LaunchLayer = host(() => import("./craft/LaunchLayer"), "LaunchLayer");
const ShipHost = host(() => import("./craft/ShipLayer"), "ShipHost");
// A review build's own, in no other.
const ReviewBar = later(() => import("./craft/ReviewBar"), "ReviewBar", nothing);
const SOON = [composerSyncFirst, ProjectOverview, ThreadPane, SplitWorkspace, Search, GoTo, EntityHoverHost, ContextMenuHost, SharedSurfaceHost, DeliverableOverlayHost, ReviewHost, DismissHost, AskCard, NoticeView, MiniActivityPill, DesktopCountdownHost, WhatsNewHost, MobileOtaHost, MobilePushPromptHost, OnboardingHost, NewProjectHost, VaultAddHost, VaultPicker, SnippetModal, MoreSheet, HealthPanel, LaunchLayer, ShipHost, DeliverablePage, NoteRefPicker, Wiki, WikiMoveDialog, HiveReviewModal, Runs, RolesScreen, SettingsHost, SettingsPlace, SettingsSide];
/** What the first wave draws at an address: the screen, and what stands on it or beside it from the first paint. */
const FIRST: Partial<Record<Screen["kind"], readonly Part[]>> = {
  // A split put back as it was, its second pane beside the first.
  thread: [ThreadPane, SplitWorkspace],
  // A file's own page is the surface's too: its host is part of that first screen, or the page is drawn empty first.
  deliverable: [DeliverablePage, SharedSurfaceHost],
  // A View's address may be a pinned file's, drawn in the same surface (which the route brings with it).
  view: [ViewRoute, SharedSurfaceHost],
  wiki: [Wiki],
  runs: [Runs],
  roles: [RolesScreen],
  // Settings' list of areas is the sidebar's body beside its page.
  "settings-page": [SettingsPlace, SettingsSide, SettingsHost],
  // The setup guide lies over Home: without it, Home alone is drawn first.
  onboarding: [OnboardingHost],
};

/**
 * The chunk of the screen an address opens, for main.tsx to have before it draws: a page opened at a thread is drawn with
 * its pane, never an empty one first. At once for a screen that came with the app, or one that draws its own wait; one
 * that fails to come is drawn as any other late screen is, so the start never waits on it for good.
 */
export function firstScreen({ project, screen }: Place): Promise<unknown> {
  const parts: Part[] = [...(screen.kind === "needs" && screen.notice ? [NoticeView] : (FIRST[screen.kind] ?? []))];
  // The thread left floating over every screen floats there again.
  if (untrack(mini)) parts.push(MiniActivityPill);
  // A project's own page: beside its list, or on a phone at its Overview, whose bare address is the list.
  if (project && (screen.kind === "overview" || (screen.kind === "none" && (!untrack(phone) || isPopoutWindow()))) && untrack(overviewOffered)) parts.push(ProjectOverview);
  return Promise.all(parts.map((p) => p.preload().catch(() => undefined)));
}

const NeedsYou = later(() => import("./asks/NeedsYou"), "NeedsYou");
const InboxHistory = later(() => import("./asks/InboxHistory"), "InboxHistory");
const AskPanes = later(() => import("./asks/AskPanes"), "AskPanes");
const Outcome = later(() => import("./outcome/Outcome"), "Outcome");
const Board = later(() => import("./board/Board"), "Board");
const Usage = later(() => import("./usage/Usage"), "Usage");
const Assistant = later(() => import("./assistant/Assistant"), "Assistant");
const Files = later(() => import("./files/Files"), "Files");
const TerminalScreen = later(() => import("./terminal/TerminalScreen"), "TerminalScreen");
const Queue = later(() => import("./queue/Queue"), "Queue");
const AgentDiscussions = later(() => import("./agents/AgentDiscussions"), "AgentDiscussions");
const ChannelChat = later(() => import("./chat/ChannelChat"), "ChannelChat");
const ViewsIndex = later(() => import("./views/ViewsIndex"), "ViewsIndex");
const DeliverablesIndex = later(() => import("./deliverables/DeliverablesIndex"), "DeliverablesIndex");
const InAppChat = later(() => import("./chat/InAppChat"), "InAppChat");
const LATER = [NeedsYou, InboxHistory, AskPanes, Outcome, Board, Files, TerminalScreen, Assistant, Usage, Queue, AgentDiscussions, ChannelChat, ViewsIndex, DeliverablesIndex, ViewRoute, InAppChat];

/**
 * The rest of the app, fetched by itself after its launch (`SOON`, then `LATER`), so opening any of it later draws at
 * once. A chunk that fails to come is met as any other (main.tsx's `vite:preloadError`: the page reloads if its own
 * `/healthz` answers, and stays, offering to, where nothing does or words would be lost), and its screen asks for it
 * again when opened. Under the tests
 * nothing waits for idle: what a screen's module gives them (`__pillAskView`…) follows the first screen in a moment.
 */
const rest = ahead({
  soon: () => SOON.filter((part) => part !== ProjectOverview || untrack(overviewOffered)),
  // A project's Overview (above) only where the hub offers it, and the Terminal's, with xterm.js in it, only where it can
  // be opened: opened elsewhere later, each loads then.
  later: () => LATER.filter((screen) => screen !== TerminalScreen || terminalOffered()),
  test: !!(globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__,
  settled: () => !!untrack(status)?.caughtUp,
  painted: afterPaint,
});

/** Resolves once every later screen is in (or failed to come): for a test to know their modules' hooks are there. */
export const screensReady = rest.allIn;
/** Resolves once the first wave is in and what the frame mounts from it is drawn: for the tests' hooks (main.tsx). */
export const frameReady = rest.soonIn.then(() => flush());

/** Once what is drawn now is on screen; a page in the background, which paints nothing, waits a moment instead. */
function afterPaint(): Promise<void> {
  return new Promise((done) => {
    requestAnimationFrame(() => setTimeout(done, 0));
    setTimeout(done, 300);
  });
}

/** Whether the setup guide opens by itself where macOS quit Pill to apply a permission, as `resumeStep` has it (`onboarding/state.ts`). */
function guideResumes(): boolean {
  try {
    const at = (JSON.parse(localStorage.getItem("pill.onboarding") ?? "null") as { resume?: { at?: number } } | null)?.resume?.at;
    return typeof at === "number" && Date.now() - at < 30 * 60_000;
  } catch {
    return false;
  }
}

/**
 * What the main pane shows. A thread the device holds is drawn at once; one
 * it does not hold yet keeps the screen that was there until its window
 * comes, never a spinner. On a phone every move is drawn at once: the pane
 * slides in with the thread's header and composer (read from its row) as
 * its window comes, and a tap that waited would look like one not taken.
 */
function useShown() {
  // The screen with the project it is shown in, as one frame: a screen still waiting for its thread never pairs with
  // the project being moved to (an outcome screen keyed on its project, "Other", is never drawn for the wrong one).
  // The screens read their own part of the address and their Back from the same frame (`shell/shownPlace`): the entry
  // behind and what it was opened under, so a Board, a wiki doc, an open task or a Back button waits with them.
  // `under`: the Inbox's list (or nothing) is behind it, so an ask or a notice there may stand beside the list; one
  // opened from a thread, an overview, a doc or Inbox History fills the page, its Back naming where it was opened. One
  // opened from another ask stands as that one did.
  const underOf = (f: ShownFrame, was: boolean): boolean => {
    const s = f.previous?.screen;
    if (!s) return true;
    if (s.kind !== "needs" || untrack(() => inboxHistoryActive(s))) return false;
    return s.ask || s.notice ? was : true;
  };
  // What is behind is the entry of the place itself, a close's step back still on its way included (`shownEntry`).
  const now = (): ShownFrame => ({ place: place(), ...shownEntry() });
  // A tick of the stack that moves none of the three (a screen's own up-place said) is no move.
  const live = createMemo(now, { equals: sameShownFrame });
  // The move whose wait is over (its thread came, or 150ms went by): drawn from then on.
  const [released, setReleased] = createSignal<ShownFrame | null>(null, { ownedWrite: true });
  // Worked out as the address moves, never a step after it: any move but one to a thread not held yet is drawn at once.
  const frame = createMemo<ShownFrame>((was) => {
    const v = live();
    const s = v.place.screen;
    // (One just started from New thread has its row and its first message already: nothing to wait for.)
    if (!was || s.kind !== "thread" || untrack(phone) || released() === v || startedHere(s.id) || untrack(() => !!the().thread(s.id))) return v;
    return was;
  });
  const view = createMemo<{ project: string | null; screen: Screen; under: boolean }>((was) => {
    const f = frame();
    // The Terminal's address where the hub does not offer it (or has not said yet) draws Home, the address kept.
    return { project: f.place.project, screen: terminalAway(f.place.screen) ? { kind: "none" } : f.place.screen, under: underOf(f, was?.under ?? true) };
  });
  const owner = {};
  publishShownFrame(owner, frame);
  onCleanup(() => clearShownFrame(owner));
  // Keyed on the move alone, never on the wait's end: the watch is kept until the next move, so the window that came is
  // still held when the thread's pane starts its own (let go as the wait ended, it was dropped and asked for again, and
  // the pane drew empty: a Back to a thread no longer warm).
  createEffect(live, (v) => {
    if (untrack(frame) === v) return;
    const p = the();
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      setReleased(v);
    };
    const w = p.watchThread((v.place.screen as { id: string }).id, () => finish(), 200);
    const timer = setTimeout(finish, 150);
    return () => {
      clearTimeout(timer);
      w.stop();
    };
  });
  return { shown: () => view().screen, shownProject: () => view().project, underInbox: () => view().under };
}

/**
 * A new thread (10h "New discussion"): its title, the project it starts in, the composer. The same screen at Home and in
 * a project (no pal stands at either), one composition in the middle of the pane until a brief or a value shown once stands there.
 */
function NewThread(props: { project: string | null }): JSX.Element {
  const m = useModel();
  const assistant = () => str(m.workspace()?.assistant_name) || ASSISTANT_NAME;
  /** Nothing to read stands here yet: the title and the composer are the whole screen (`new-start.css`). */
  const calm = () => brief()?.project !== props.project && !holdsOnce();
  const title = () => (props.project ? t("common.newDiscussion") : t("common.newThread"));
  return (
    <section class="th pane fresh" ref={(el: HTMLElement) => seedPane(el)} data-calm={calm() ? "" : undefined} aria-labelledby="nt-t">
      {/* On a phone, the head its thread will have, at its height: the trail, the title, and where it starts on the line that
          will say how the thread stands. So nothing under it moves as the first message is sent. */}
      <Show
        when={phone()}
        fallback={
          <header class="thh">
            <ScreenTrail />
            {/* Where it starts, switched in place beside the title (Cmd+J): the draft goes along. */}
            <div class="who nt-who">
              <h1 id="nt-t">{title()}</h1>
              <NewTargetPicker project={props.project} />
            </div>
            <SyncChromeStatus />
          </header>
        }
      >
        <header class="thh u-trail-h">
          <ScreenTrail shape="stacked" />
          <div class="who u-trail-who">
            <h1 id="nt-t">{title()}</h1>
            <div class="sub th-q">
              <NewTargetPicker project={props.project} quiet />
            </div>
          </div>
          <SyncChromeStatus />
        </header>
      </Show>
      <SyncOfflineBar />
      <div class="msgs">
        <ShownOnce />
      </div>
      <Composer thread={null} project={props.project} name={props.project ? "Hive" : assistant()} />
    </section>
  );
}

/**
 * Home (board 10j), a briefing: what waits on the member anywhere, what is being worked on now, the latest notices, then
 * the threads outside any project, with a composer at the foot to start one. The sidebar beside it lists those threads
 * already, so the page leads with what the sidebar cannot say.
 */
function HomeThreads(): JSX.Element {
  const m = useModel();
  const anyThread = useList(() => ({ kind: "thread", limit: 1 }));
  // A contact's conversations are the Assistant's (its full thread opens them): the ones it lists, and only those. Snoozed and settled ones wait in the column.
  const away = useChatThreadIds();
  const groups = useThreadGroups(() => LISTS.threads(), away);
  const keys = () => groups().active;
  const assistant = () => str(m.workspace()?.assistant_name) || ASSISTANT_NAME;
  // Picked threads (⌘-click, or Select from a row's sheet, then taps), settled or snoozed together from the bulk bar.
  const [picked, setPicked] = createSignal<ReadonlySet<string>>(new Set<string>());
  const pickedNow = createMemo(() => {
    const listed = new Set(keys());
    return [...picked()].filter((k) => listed.has(k));
  });
  const togglePick = (id: string) => {
    const next = new Set(untrack(picked));
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setPicked(next);
  };
  const clearPicked = () => setPicked(new Set<string>());
  /** Picking by touch: once a finger has picked a thread, a tap on one picks or unpicks it. */
  const toggling = () => untrack(pickedNow).length > 0 && lastPointerType() !== "mouse";
  // A mouse drawing a row's Settle tick down or up, or a finger held on a swiped row's Settle pill then drawn, settles every
  // row it passes.
  const sweep = createSweep({
    // The list starts at the pane's top: the count stands on the header, between Threads and New thread.
    head: () => document.querySelector(".home-th > .thh"),
    key: "home",
    order: keys,
    // A mouse pressed on a tick and let go on its row: that one row, as the tick's click settles it (#20442 P1-1). Its
    // title read once, at the press, for the toast: a row swept is one this list draws, so the copy holds it.
    one: (id) => settleSaid(id, str(the().row("thread", id)?.title) || undefined),
    settle: (ids) => {
      settleManySaid(ids);
      clearPicked();
    },
  });
  const onEsc = (e: KeyboardEvent) => {
    if (e.key === "Escape" && !e.defaultPrevented && untrack(pickedNow).length > 0) {
      e.preventDefault();
      clearPicked();
    }
  };
  window.addEventListener("keydown", onEsc);
  onCleanup(() => window.removeEventListener("keydown", onEsc));
  return (
    <section class="th pane home-th" ref={(el: HTMLElement) => seedPane(el)} aria-labelledby="ht-t">
      <header class="thh">
        {/* Home is a root: its trail is a pop-out's alone. */}
        <ScreenTrail />
        <div class="who">
          <h1 id="ht-t">{today(now())}</h1>
        </div>
        <SyncChromeStatus />
        <button type="button" class="btn" aria-keyshortcuts="Meta+N Control+N" onClick={() => go({ project: null, screen: { kind: "new" } })}>
          {t("common.newThread")}
        </button>
      </header>
      <SyncOfflineBar />
      <div class="msgs home-msgs">
        <GettingStarted />
        <AppImageCard />
        <div class="gl ht-gl">
          <WaitingOnYou project={null} />
          <WorkingNow project={null} />
          <Notices project={null} />
        </div>
        <Show when={keys().length > 0}>
          <h2 class="ht-h">{t("common.threads")}</h2>
        </Show>
        <BulkBar ids={pickedNow()} onClear={clearPicked} />
        {/* With Getting started on screen (no thread at all yet), it says what comes next. */}
        <Show when={keys().length > 0} fallback={anyThread().length > 0 ? <p class="nil">{t("common.app.noThreads")}</p> : null}>
          <Windowed class="htl" keys={keys()} rowHeight={56}>
              {(key, sits) => {
                const held = useRow("thread", () => key);
                return (
                  <Show when={held()} fallback={<PendingRow at={sits} />}>
                    {(row) => {
                      const live = () => row().state === "running";
                      const needs = () => m.needsThread().has(key);
                      const at = () => lastTurnAt(row());
                      const pinned = () => row().pinned === true;
                      return (
                        <li
                          class={{ swr: true, swept: sweep.swept().has(key) }}
                          data-sweep="home"
                          data-row-id={key}
                          data-selected={picked().has(key) ? "true" : undefined}
                          aria-posinset={sits.pos()}
                          aria-setsize={sits.size()}
                          ref={(li: HTMLLIElement) => {
                            swipeable(li, {
                              off: () => sweep.active(),
                              full: () => settleSaid(key),
                              // Swiped right: Pin and Unread; a long swipe pins (or unpins), with Undo.
                              fullLead: () => swipeLeadFull({ thread: key, name: str(row().title) || t("common.newThread"), pinned: pinned(), row: row() }),
                            });
                          }}
                        >
                          <button
                            type="button"
                            class="htr"
                            onClick={(e: MouseEvent) => {
                              // ⌘⇧Click: its own window, before ⌘-click picks it (shell/popout.ts).
                              if (takePopoutClick(e, () => threadPopoutTarget(key, null, str(row().title)))) return;
                              if (e.metaKey || e.ctrlKey || toggling()) {
                                e.preventDefault();
                                return togglePick(key);
                              }
                              if (untrack(pickedNow).length > 0) clearPicked();
                              openThread(key, null);
                            }}
                            onPointerEnter={() => warm(key)}
                            onPointerDown={() => warm(key)}
                          >
                            <span class="ht-top">
                              <span class="ht-name one" dir={nameDir(threadTitle(row().title))}>{threadTitle(row().title)}</span>
                              <Show when={hasDraft(key)}>
                                <span class="dft">{t("common.draft")}</span>
                              </Show>
                              <Show when={pinned()}>
                                <span class="sr">{t("common.app.pinned")}</span>
                              </Show>
                              <Show when={live() || needs()}>
                                <span class="mk" aria-hidden="true">
                                  <Show when={live()} fallback={<span class="dt" />}>
                                    <span class="run mv">
                                      <i />
                                    </span>
                                  </Show>
                                </span>
                              </Show>
                              <Show when={at() > 0}>
                                <span class="ht-at num" title={lastTurnTitle(at())}>
                                  {shortAgo(at(), now())}
                                </span>
                              </Show>
                            </span>
                            {/* Its last words as a preview reads them: a table's pipes and separator rows (one cut
                                short too) and Markdown's marks dropped (UX-37(3)); nothing drawn when none are left. */}
                            <Show when={cleanWords(str(row().last_line))}>
                              {(line) => <span class="ht-line one" dir={nameDir(line())}>{line()}</span>}
                            </Show>
                          </button>
                          <SwipeLead thread={key} name={str(row().title) || t("common.newThread")} pinned={pinned()} row={row()} />
                          <ThreadActions
                            id={key}
                            project={null}
                            name={str(row().title) || t("common.newThread")}
                            pinned={pinned()}
                            noAutoSettle={row().no_auto_settle === true}
                            onSettlePointerDown={(e) => sweep.startTick(key, e)}
                            // Select in the row's sheet: a finger's way into the bulk bar (a held row lifts, #26877).
                            onSelect={() => {
                              if (!untrack(picked).has(key)) togglePick(key);
                            }}
                            onSettleClick={() => {
                              // The click a sweep's release made on a tick: it settled already, or was let go.
                              if (sweep.takeClick()) return;
                              settleSaid(key, str(row().title) || undefined);
                            }}
                          />
                          <Show when={sweep.swept().has(key)}>
                            <span class="swp-ck" aria-hidden="true">
                              <Ic i="i-check" />
                            </span>
                          </Show>
                        </li>
                      );
                    }}
                  </Show>
                );
              }}
          </Windowed>
        </Show>
      </div>
      <Composer thread={null} project={null} name={assistant()} autoFocus />
      <SweepPill sweep={sweep} />
    </section>
  );
}

/**
 * The metered sessions' stand-in (`demo/sessionFixtures.ts`, its own chunk), for the tests and the screenshots:
 * `__pill.sessions.fixture(name)` puts a scenario's rows and frames in, `clear()` takes them out, `sent()` reads the
 * stops pressed, `control(to)` has a screen taken over or handed back elsewhere, `lose(ms)` drops every screen's line. Never in a shipped build: only in dev, or when a test harness sets `__PILL_TEST__` before the page loads.
 */
function exposeSessionHooks(): void {
  if (!(import.meta.env.DEV || import.meta.env.MODE === "test" || (globalThis as { __PILL_TEST__?: unknown }).__PILL_TEST__ === true)) return;
  const sessions = {
    fixture: async (name: string, opts: Record<string, unknown> = {}) => (await import("./demo/sessionFixtures")).install(name, opts),
    clear: async () => (await import("./demo/sessionFixtures")).remove(),
    sent: async () => (await import("./demo/sessionFixtures")).sent(),
    control: async (to: "human" | "agent") => (await import("./demo/sessionFixtures")).control(to),
    lose: async (ms: number) => (await import("./demo/sessionFixtures")).loseLines(ms),
    scenarios: async () => (await import("./demo/sessionFixtures")).SCENARIOS,
  };
  // `main.tsx` puts `__pill` up right after the first draw: the hooks join it once it is there.
  setTimeout(() => {
    const w = window as unknown as { __pill?: Record<string, unknown> };
    if (w.__pill) w.__pill.sessions = sessions;
    else w.__pill = { sessions };
  }, 0);
}

export function App(props: { mode: "ink" | "paper" }): JSX.Element {
  // Which models take pictures, files and sound, read with the settings record whoever asks for it (`settings/Auth.tsx`).
  onSettingsRecord(readSettingsRecord);
  // A deliverable's note fields speak through the app's own mic (Open point 12), and take spoken words as the
  // composer does: the live waveform bar across the field while its mic records (waves/active #32206).
  registerDeliverableMic(VoiceButton);
  registerDeliverableVoiceHost({ useVoiceHost, VoiceBar, VoiceNotice });
  const model = makeModel();
  const { shown, shownProject, underInbox } = useShown();
  // A pop-out window (`?popout=1`, Wave N3): the one screen under its bar, none of the frame's sidebar, dock or prompts.
  const pop = isPopoutWindow();
  const side = () => !pop && phone() && (drawer() || shown().kind === "none");
  // The rail and the column are on screen: always at desktop width, on a phone only with the drawer, or drawn under a
  // pane that moves (a swipe back or a push, `shell/swipePeek.ts`), told as they are, so their scroll is put back first.
  const sideShown = () => !pop && (!phone() || side() || peeking());
  // The Inbox's list and what is open from it, side by side: never a pop-out, one opened from
  // elsewhere (its Back leads there), Inbox History (a page of its own), a Quick review, which is one ask at a time by
  // design, nor an ask expanded (`askExpand.ts`), which has the column until it is put back.
  const inboxSplit = () => !pop && !phone() && shown().kind === "needs" && !inboxHistoryActive(shown()) && inboxWide() && !(inboxOpen() && (!underInbox() || isReviewQueueActive() || isAskExpanded((shown() as { ask?: string }).ask ?? (shown() as { notice?: string }).notice)));
  const inboxOpen = () => (shown() as { ask?: string; notice?: string }).ask || (shown() as { notice?: string }).notice;
  createEffect(() => inboxSplit() && !!inboxOpen(), (on) => void setInboxBeside(on));
  // A project's Terminal left before it was there: the next move that names its folder opens a new one, as it says.
  createEffect(place, reuseLeft);
  // Which Overview a project has, kept for the next start.
  createEffect(overviewSaid, keepOverview);
  // An ask is expanded only while it is the one shown: another ask, any other screen, or a Quick review taking it ends
  // that. Read as the screen moves, never as an ask is expanded: that is said a moment before its screen is put up.
  createEffect(
    () => {
      const s = shown();
      // A notice expands as an ask does.
      const ask = s.kind === "needs" && !inboxHistoryActive(s) ? (s.ask ?? s.notice ?? null) : null;
      return ask && isReviewQueueActive() && openedFromList() === ask ? null : ask;
    },
    (ask) => {
      const was = untrack(expandedAskId);
      if (was && was !== ask) collapseExpandedAsk();
    },
  );
  // A window made narrower while something is open beside the list: the open one has the page, and the list it stood
  // beside is kept, out of sight, until that one is closed. Wider again, or closed, the list is as it was left (where it
  // was scrolled, its cursor). One opened in a narrow window takes the list's place, as ever: nothing is kept for it. Kept
  // by whose list it is (a project's, Home's own, or every place's): another's ask opened meanwhile lets it go, and never
  // draws that one's own list out of sight (drawn, it would count as looked at: `m.seen.look`).
  const inboxOf = () => inboxScopeOf({ project: shownProject(), screen: shown() }) ?? "__all";
  // A visit to an Inbox, for the list to open the first thing that waits beside it once (`asks/inboxVisit.ts`).
  createEffect(
    () => {
      const s = shown();
      return s.kind === "needs" && !inboxHistoryActive(s) ? `${inboxOf()}\u0001${inboxOpen() ? 1 : 0}` : "";
    },
    (at) => {
      if (!at) return visiting("away");
      const [scope, open] = at.split("\u0001");
      visiting({ scope: scope === "__all" ? null : scope!, open: open === "1" });
    },
  );
  const inboxKept = createMemo<string | null>((was) => (shown().kind === "needs" && !inboxHistoryActive(shown()) && !!inboxOpen() && !pop && !phone() && underInbox() && !isReviewQueueActive() && (inboxSplit() || was === inboxOf()) ? inboxOf() : null));
  /** Whose list the Inbox draws, in sight or kept; none with something open alone. One key, so no list is made on the way to none. */
  const inboxList = createMemo<string | null>(() => (!inboxOpen() || inboxKept() === inboxOf() ? inboxOf() : null));
  /** The thread on screen, or none where the screen is no thread's. */
  const shownThread = createMemo<string | null>(() => (shown().kind === "thread" ? (shown() as { id: string }).id : null));
  /** From the first one opened on; its chunk still on its way, only while a thread is what is on screen. */
  const threadsOpened = createMemo<boolean>((was) => shownThread() !== null || (was === true && ThreadPane.here()));
  // Which header says the sync follows the frame's own `side` and the phone's Search laid over it. The sidebar's health
  // mark is icon-only (its words in its title), so the active screen's header always says the sync, once.
  bindSyncChrome({ side, overlay: searching, footSays: () => false });
  // A newly paired device's first sync covers the app until its first screen has come; the app runs under it.
  const sync = useSync();
  // What the frame mounts, needed before it is in, or after it failed to come: fetched now, by itself, and it opens as
  // it lands (what was asked is kept in its state, never in the sheet). The first sync's drawing once that sync has had
  // the page a moment; the setup guide where it may open by itself, on a workspace with no thread yet or after macOS quit Pill to
  // apply a permission; the thread taken out to float; the surface a file is drawn in, at its own address or a pin's,
  // however it was gone to; and a file opened over the page, a chip pressed in the composer among them.
  const threads = useListLoaded(() => ({ kind: "thread", limit: 1 }));
  const [waiting, setWaiting] = createSignal(false, { ownedWrite: true });
  createEffect(
    () => sync().gate && offered(),
    (on) => {
      setWaiting(false);
      if (!on) return;
      const t = setTimeout(() => setWaiting(true), 250);
      return () => clearTimeout(t);
    },
  );
  const wanted = createMemo(() => ({
    search: searching(),
    goTo: goToOpen(),
    project: addingProject(),
    vault: !!addingToVault(),
    guide: place().screen.kind === "onboarding" || (syncSettled() && threads()?.length === 0) || guideResumes(),
    launch: waiting(),
    mini: !!mini(),
    surface: place().screen.kind === "deliverable" || place().screen.kind === "view",
    overlay: !!overlayShown(),
    // Half a minute at most: said at once, on a page just opened too.
    restart: !pop && (countsDown(standingOf(desktopUpdate(), true, null)) || countsDown(desktopStanding(model.workspace()))),
  }), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
  createEffect(wanted, (w) => {
    const parts: Part[] = [];
    if (w.search) parts.push(Search);
    if (w.goTo) parts.push(GoTo);
    if (w.project) parts.push(NewProjectHost);
    if (w.vault) parts.push(VaultAddHost);
    if (w.guide) parts.push(OnboardingHost);
    if (w.launch) parts.push(LaunchLayer);
    if (w.mini) parts.push(MiniActivityPill);
    if (w.surface) parts.push(SharedSurfaceHost);
    if (w.overlay) parts.push(DeliverableOverlayHost);
    if (w.restart) parts.push(DesktopCountdownHost);
    for (const p of parts) if (!p.here()) void p.preload().catch(() => undefined);
  });
  // Opened on no address of its own: where this device's Open on says (Settings, General, This device).
  useOpenOnBoot();
  // The pane's width, measured for what decides by it in code (spec 3.2; ruling 4): the app lives as long as the page.
  let frame: HTMLDivElement | undefined;
  // The keys' listener goes with the app (a test's or a hot reload's unmount), never left on the window.
  let stopNavKeys: (() => void) | undefined;
  onCleanup(() => stopNavKeys?.());
  let stopShortcuts: (() => void) | undefined;
  onCleanup(() => stopShortcuts?.());
  onSettled(() => {
    if (frame) watchPane(frame);
    rest.start();
    // Cmd+[ and Cmd+] (Alt with an arrow) and a mouse's own Back and Forward: the app's one Back and its Forward, the keys
    // anywhere but in a field, both never under a sheet.
    stopNavKeys?.();
    stopNavKeys = installNavKeys(window, document, { back, forward: goForward, canBack: canGoBack, canForward: canGoForwardHistory, paused: () => untrack(sync).gate || appLocked() });
    // ⌘1–9 a project, ⌘, Settings, ⌘⇧H / ⌘⇧I / ⌘⇧F Home, Inbox, Files, and the iPad app's key commands (`pill:shortcut`,
    // each pressed as its chord, so Back, Search, ⌘N and the sidebar's ⌘\ are their own listeners').
    stopShortcuts?.();
    stopShortcuts = installAppShortcuts(window, document, {
      apple: isApplePlatform(),
      paused: () => untrack(sync).gate || appLocked(),
      projects: () => untrack(model.projects).map((p) => ({ id: str(p.id), state: p.state })),
      openProject: (id) => go({ project: id, screen: { kind: "none" } }, { under: null }),
      home: () => go({ project: null, screen: { kind: "none" } }, { under: null }),
      inbox: () => go({ project: untrack(place).project, screen: { kind: "needs" } }, { under: null }),
      files: () => go({ project: null, screen: { kind: "files" } }, { under: null }),
      settings: () => go(settingsAt(), { under: null }),
    });
    exposeSessionHooks();
    exposeSplitHooks();
  });
  // ⌘K (Ctrl+K) opens and closes Search; held down, it toggles once (`installHoldToggle`). Heard here, not by Search, which
  // may still be on its way: it opens as it lands. Under the first sync's screen the app is out of reach: a search would
  // open behind it.
  onSettled(() => installHoldToggle(window, { match: isSearchShortcut, ready: () => !untrack(sync).gate, toggle: () => setSearching(!untrack(searching)) }));
  // ⌘P (Ctrl+P) opens Go to file and closes it, heard here for the same reason. The phone has no keyboard shortcut.
  onSettled(() => {
    const key = (e: KeyboardEvent) => {
      if (!isGoToShortcut(e) || phone() || sync().gate) return;
      e.preventDefault();
      if (goToOpen()) closeGoTo();
      else openGoTo();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  });
  onSettled(() => wakeOn(document, rest, { thread: ThreadPane, hover: EntityHoverHost, menu: ContextMenuHost }));
  // ⌘⇧\ (Ctrl+Shift+\): two threads side by side, or back to one; ⌘⌥[ / ⌘⌥] the other pane takes the keyboard
  // (Wave N12, shell/splitPane.ts). Not under the first sync's screen, the App lock or a dialog.
  onSettled(() => {
    const apple = isApplePlatform();
    const key = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || sync().gate || appLocked() || hasBlockingDialog(document)) return;
      if (isSplitShortcut(e, apple)) {
        // Heard first (capture, below) and taken ahead of the window's other key listeners: one key, one move. The
        // sidebar's ⌘\ refuses Shift without Option too (`isToggleShortcut`, shell/sidebarResize.ts).
        if (toggleSplitPane()) (e.preventDefault(), e.stopImmediatePropagation());
        return;
      }
      if (paneFocusKey(e, apple) && splitShown()) {
        e.preventDefault();
        focusOtherSplitPane();
      }
    };
    // In the capture phase, so it is heard ahead of the window's other key listeners.
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  });
  // A phone's drill-down slides (Wave N9b): each move is told as it is made, read then as the screen it leaves and played,
  // before it is first painted, as the one it goes to (`shell/spatialTransition.ts`). Off a phone, or with less motion,
  // none. A push from the list keeps it drawn under the pane; one into another project (or to
  // Settings), whose own list the column turns to, goes over a still picture of it, as any other screen left does.
  // Every other move (Wave N9d-2): the mark of the place open glides to it, and its screen comes up (`kit/navMotion.ts`).
  const arriving = useArriving(() => frame, place, () => ({ project: shownProject(), screen: shown() }), phone);
  onSettled(() =>
    onNavTransition((dir, from, to, carried) => {
      arriving.move(dir, from, to, carried);
      playPhoneTransition(dir, frame, {
        under: from.project === to.project,
        onPeek: (on) => setPeeking(on, "push"),
        still: frameStill,
        // Lit in the list gone back to, as under a swipe back (`swipeLeftRow`).
        left: leftRowOf(from, to),
      });
    }),
  );
  onSettled(() => startPressTint());
  // The iOS / Android app: these screens started, so an update just swapped in is kept.
  onSettled(() => confirmMobileOtaBoot());
  // The desktop app alone says which machine it is on (`hereMachine`): its own screen is linked to it, once.
  onSettled(() => void ("__pillHere" in globalThis && import("./shell/deviceNode").then((m) => m.linkThisDevice()).catch(() => undefined)));
  // Where the desktop shell tells this window to go (a pop-out asked again on another route, "Open in main").
  onSettled(() => usePopoutNavigation((hash) => go(parseHash(hash), { under: null })));
  // ⌘N (Ctrl+N off Apple devices): a new thread, a new discussion in a project (shell/newShortcut.ts).
  onSettled(() => {
    const apple = isApplePlatform();
    /** Calls off the focus still waiting for the last ⌘N's composer. */
    let stopFocus: (() => void) | undefined;
    const key = (e: KeyboardEvent) => {
      if (!isNewThreadShortcut(e, apple)) return;
      // Under the first sync's screen or the App lock the app is out of reach; over a dialog it would open behind it.
      if (sync().gate || appLocked() || hasBlockingDialog(document)) return;
      e.preventDefault();
      stopFocus?.();
      stopFocus = undefined;
      const at = place();
      if (at.screen.kind === "new") return void focusFreshComposer(document);
      // The focus leaves the words it is in (a thread's composer, say) first: a composer drawn never takes the focus
      // from a field, so the new discussion's could not take it on their own.
      const held = document.activeElement;
      if (held instanceof HTMLElement && held !== document.body) held.blur();
      go({ project: at.project, screen: { kind: "new" } });
      // Under Solid 2.0 the move is not read back until it settles: settled now, the screen read below is the new one.
      flush();
      // A mouse's or a trackpad's screen has its composer take the focus itself, as it is drawn: left to it, so the focus
      // is marked as given on its own (`data-autofocused`); taken here first, inside the key press, it never would be. A
      // touch screen's (an iPad with a keyboard) does not, so it is put there at once, or each frame for a moment until
      // it lands.
      stopFocus = focusAfterNew(mayAutoFocusPointer(), {
        isNew: () => place().screen.kind === "new",
        focus: () => (focusFreshComposer(document), !!document.activeElement?.closest(FRESH_PANE)),
        isBodyFocused: () => {
          const a = document.activeElement;
          return !a || a === document.body || a === document.documentElement;
        },
        raf: (cb) => requestAnimationFrame(cb),
        cancelRaf: (id) => cancelAnimationFrame(id),
      });
    };
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("keydown", key);
      stopFocus?.();
    };
  });
  return (
    <ModelContext value={model}>
      <div class="bd">
        <InitialSyncGate sync={sync} />
        <div
          ref={(el: HTMLDivElement) => (frame = el)}
          // `dock`: the phone's dock is up (S3), and the frame keeps its room at the foot.
          class={{ scr: true, pd: true, app: true, r27: true, "ib-on": inboxSplit() && !!inboxOpen(), popout: pop, phn: phone(), side: side(), dock: dockOn(), "uph-on": updatingOverDock(), "sb-off": sidebarOff(), "sb-collapsing": sidebarCollapsing(), isync: sync().gate, "sp-on": splitShown() }}
          style={phone() ? undefined : sidebarStyle()}
          data-mode={mode()}
          // The screen drawn, written with it: a phone's move waits for this to change, so it never slides the one left.
          data-screen={hashOf({ project: shownProject(), screen: shown() })}
          // Under the first sync's screen or the App lock: out of reach of the keyboard, a shortcut and a reader alike.
          inert={sync().gate || appLocked() ? true : undefined}
          aria-hidden={sync().gate || appLocked() ? "true" : undefined}
        >
          {/* The sync's one hairline, and which header says it (waves/active #19262). */}
          <SyncChromeHost sync={sync} />
          {/* The metered sessions' one pill in the active screen's header while the sidebar is put away (NI-P4). */}
          <SessionChromeHost />
          <Show when={!pop} fallback={<PopoutBar />}>
            <Header />
            <Rail visible={sideShown} />
            <Column visible={sideShown} />
          </Show>
          {/* The phone's Home is its list: a workspace with no thread yet shows its first steps under it, not an empty page. */}
          <Show when={phone() && side() && shown().kind === "none" && !shownProject()}>
            <GettingStarted compact />
            <AppImageCard compact />
          </Show>
          {/* The member and the health at the sidebar's foot; on the phone they are More's (its sheet and its dot). */}
          <Show when={!pop}>
            <Show when={!phone()}>
              <Foot />
            </Show>
            <SidebarEdges />
          </Show>
          <Switch fallback={<div class="main" />}>
            {/* Home and a project's list are the sidebar's on a phone. A pop-out has none, so as narrow as a phone it shows
                their overview, as a wide one shows their page. */}
            <Match when={(shown().kind === "overview" || ((shown().kind === "none" || shown().kind === "onboarding") && (!phone() || pop))) && shownProject()}>
              <Show when={shownProject()} keyed>
                {(id) => (
                  <Show when={overviewOffered()} fallback={<Project id={id} />}>
                    <ProjectOverview project={id} />
                  </Show>
                )}
              </Show>
            </Match>
            <Match when={(shown().kind === "none" || shown().kind === "onboarding" || shown().kind === "overview") && !shownProject() && !phone()}>
              <HomeThreads />
            </Match>
            <Match when={(shown().kind === "overview" || (pop && (shown().kind === "none" || shown().kind === "onboarding"))) && !shownProject() && phone()}>
              <HomeOverview />
            </Match>
            {/* A thread's pane is drawn after this, where it stays mounted under every other screen. */}
            <Match when={shown().kind === "thread"}>{null}</Match>
            <Match when={shown().kind === "deliverable"}>
              <Show when={shown().kind === "deliverable" ? `${(shown() as { id: string }).id}\u0001${(shown() as { page?: boolean }).page ? 1 : 0}` : null} keyed>
                {(k) => {
                  const s = () => shown() as { id: string; page?: boolean; rev?: string; compare?: string; view?: "compare"; note?: string };
                  return <DeliverablePage id={k.split("\u0001")[0]!} page={k.endsWith("\u00011")} rev={s().rev} compare={s().compare} view={s().view} note={s().note} />;
                }}
              </Show>
            </Match>
            {/* On a hub that does not offer it, its address is the Inbox below, and nothing of it is read. */}
            <Match when={inboxHistoryActive(shown())}>
              <Show when={inboxOf()} keyed>
                {(where) => <InboxHistory project={where === "__all" ? null : where} />}
              </Show>
            </Match>
            <Match when={shown().kind === "needs"}>
              {/* The Inbox at every width, in one place, so a window resized across the reading pane's width draws neither the
                  list nor what is open afresh. A wide window has them side by side (`shell/inboxSplit.ts`); a narrower one has
                  the open one alone, the list it stood beside kept out of sight (`inboxKept`). */}
              <Show when={inboxList()} keyed>
                {(where) => <NeedsYou project={where === "__all" ? null : where} away={!!inboxOpen() && !inboxSplit()} />}
              </Show>
              <Show when={(shown() as { notice?: string }).notice} keyed>
                {(id) => <NoticeView id={id} />}
              </Show>
              {/* The ask open, and the next ones drawn ahead of it out of sight, so an answer only shows the next. Afresh in
                  another Inbox: each pane keeps to the order of the one it was drawn in. */}
              <Show when={(shown() as { ask?: string }).ask ? inboxOf() : null} keyed>
                {(_where) => <AskPanes id={(shown() as { ask?: string }).ask} />}
              </Show>
            </Match>
            <Match when={shown().kind === "outcome"}>
              {/* "Other" (`o/other`) has the same id in every project: keyed on its project too, so another project's
                  "Other" opens afresh. An outcome's own id names it alone. */}
              <Show when={outcomeKey(shownProject(), (shown() as { id: string }).id)} keyed>
                {(key) => <Outcome id={key.slice(key.indexOf("\u0001") + 1)} project={shownProject()} />}
              </Show>
            </Match>
            <Match when={shown().kind === "runs"}>
              <Show when={shownProject() ?? "home"} keyed>
                {(where) => <Runs project={where === "home" ? null : where} />}
              </Show>
            </Match>
            <Match when={shown().kind === "queue"}>
              <Show when={shownProject() ?? "home"} keyed>
                {(where) => <Queue project={where === "home" ? null : where} />}
              </Show>
            </Match>
            <Match when={shown().kind === "files"}>
              <Show when={shownProject() ?? "home"} keyed>
                {(_where) => <Files />}
              </Show>
            </Match>
            {/* The Terminal: Home's, under no project, as Files are. */}
            <Match when={shown().kind === "terminal"}>
              <TerminalScreen />
            </Match>
            <Match when={shown().kind === "board" && shownProject()}>
              <Show when={shownProject()} keyed>
                {(id) => <Board project={id} />}
              </Show>
            </Match>
            {/* A contact's wiki (`#/assistant/wiki/<contact>`): the Assistant's, full-bleed, the same engine as a project's. */}
            <Match when={shown().kind === "wiki" && (shown() as { contact?: string }).contact}>
              <Show when={(shown() as { contact?: string }).contact} keyed>
                {(id) => <Wiki scope={contactWiki(id)} />}
              </Show>
            </Match>
            <Match when={shown().kind === "wiki" && shownProject()}>
              <Show when={shownProject()} keyed>
                {(id) => <Wiki scope={projectWiki(id)} />}
              </Show>
            </Match>
            <Match when={shown().kind === "usage"}>
              <Usage />
            </Match>
            <Match when={shown().kind === "assistant"}>
              <Assistant />
            </Match>
            <Match when={shown().kind === "roles" && shownProject()}>
              <Show when={shownProject()} keyed>
                {(id) => <RolesScreen project={id} />}
              </Show>
            </Match>
            <Match when={shown().kind === "agent-discussions" && shownProject()}>
              <Show when={shownProject()} keyed>
                {(id) => <AgentDiscussions project={id} />}
              </Show>
            </Match>
            {/* Settings is a place (7.12; Settings 1): the page at its address, the list of areas the sidebar's body. */}
            <Match when={shown().kind === "settings-page"}>
              <SettingsPlace />
            </Match>
            <Match when={shown().kind === "chat"}>
              <Show when={shown().kind === "chat" ? `${(shown() as { channel: string }).channel}\u0001${(shown() as { contact: string }).contact}` : null} keyed>
                {(k) => <ChannelChat channel={k.split("\u0001")[0]!} contact={k.split("\u0001")[1]!} />}
              </Show>
            </Match>
            {/* Views and pinned Deliverables (Sidebar Pages S4): a sidebar's All views, and one View or pin on its own. */}
            <Match when={shown().kind === "views"}>
              <Show when={shownProject() ?? "home"} keyed>
                {(where) => <ViewsIndex project={where === "home" ? null : where} />}
              </Show>
            </Match>
            {/* Everything delivered, by day: a project's, or every project's from Home. */}
            <Match when={shown().kind === "deliverables"}>
              <Show when={shownProject() ?? "home"} keyed>
                {(where) => <DeliverablesIndex project={where === "home" ? null : where} />}
              </Show>
            </Match>
            <Match when={shown().kind === "view"}>
              <Show when={shown().kind === "view" ? `${shownProject() ?? ""}\u0001${(shown() as { slug: string }).slug}` : null} keyed>
                {(k) => <ViewRoute project={k.split("\u0001")[0] || null} slug={k.split("\u0001")[1]!} />}
              </Show>
            </Match>
            {/* The member's In-app chat with their assistant (`#/in-app`): Home's, under no project. */}
            <Match when={shown().kind === "in-app"}>
              <InAppChat />
            </Match>
            <Match when={shown().kind === "new"}>
              <Show when={shownProject() ?? "home"} keyed>
                {(where) => <NewThread project={where === "home" ? null : where} />}
              </Show>
            </Match>
          </Switch>
          {/* The thread on screen, and the last few opened, kept out of sight for coming back to (shell/keptPanes.ts): from
              the first thread opened on. */}
          <Show when={threadsOpened()}>
            <ThreadPane id={shownThread()} />
          </Show>
          {/* A pop-out (Wave N3) shows its one target alone: no split, Dock or mini pill. */}
          <Show when={!pop}>
            {/* A second thread beside the first (Wave N12): drawn only while the split is up, its panes the frame's own. */}
            <SplitWorkspace primary={() => (shown().kind === "thread" ? { id: (shown() as { id: string }).id, project: shownProject() } : null)} />
            <Dock />
            {/* One thread floating over every screen, in its corner (Wave N12). */}
            <MiniActivityPill />
          </Show>
          <Search />
          <GoTo />
          <EntityHoverHost />
          <ContextMenuHost />
          <SettingsHost />
          <VaultAddHost />
          <SentPasteHost />
          <NewProjectHost />
          <PriorityDialog />
          <Show when={!pop}>
            <OnboardingHost />
          </Show>
          <HiveReviewModal />
          <WikiMoveDialog />
          <DismissHost />
          <UndoToast />
          <ReviewHost />
          <DeliverableOverlayHost />
          <Show when={!pop}>
            <UpdateBanner />
            <DesktopCountdownHost paused={() => sync().gate || appLocked()} />
            <AppImageSaid />
            <WhatsNewHost />
            <MobileOtaHost paused={() => sync().gate || appLocked()} />
            <MobilePushPromptHost />
          </Show>
          <UpdatingHub />
          <CopyToast />
          <Announcer />
          {/* The one Deliverable Surface beside a thread and Expanded share: moved between them, never mounted again. */}
          <SharedSurfaceHost />
        </div>
        {/* This device's focus, notifications, push, links, shares and the App lock (platform/bridgeRuntime.ts): the
            lock beside the frame, never under the first sync's inert gate. */}
        <div class="cft-top" data-mode={mode()} inert={appLocked() ? true : undefined} aria-hidden={appLocked() ? "true" : undefined}>
          <LaunchLayer gate={() => sync().gate} />
          <ShipHost />
          {REVIEW && <ReviewBar />}
        </div>
        <BridgeRuntime side={side} onPeek={(on) => (setPeeking(on), flush())} />
      </div>
    </ModelContext>
  );
}
