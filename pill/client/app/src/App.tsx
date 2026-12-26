import { LaunchLayer } from "./craft/LaunchLayer";
import { ShipHost } from "./craft/ShipLayer";
import { REVIEW, ReviewBar } from "./craft/ReviewBar";
import { For, Match, Show, Switch, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Runs } from "./runs/Runs";
import { Wiki } from "./wiki/Wiki";
import { contactWiki, projectWiki } from "./wiki/scope";
import { ReviewHost } from "./review/Review";
import { DeliverableOverlayHost } from "./deliverables/DeliverableOverlay";
import { HiveReviewModal } from "./wiki/HiveReviewModal";
import { WikiMoveDialog } from "./wiki/WikiMove";
import { DismissHost } from "./asks/DismissAsk";
import { SettingsHost, SettingsPlace } from "./settings/Settings";
import { VaultAddHost } from "./settings/VaultAdd";
import { Roles } from "./roles/Roles";
import { Project } from "./project/Project";
import { Search, searching } from "./search/Search";
import { GoTo } from "./files/GoTo";
import { ModelContext, makeModel, useModel } from "./model";
import { AskCard } from "./asks/AskCard";
import { cleanWords } from "./attach/entityMeta";
import { ShownOnce, holdsOnce } from "./asks/ShownOnce";
import { attached, back, brief, canGoBack, canGoForwardHistory, drawer, go, goForward, hashOf, onNavTransition, openThread, outcomeKey, parseHash, phone, place, setAttached, settingsAt, shownEntry } from "./route";
import { installNavKeys } from "./shell/navKeys";
import { installAppShortcuts } from "./shell/shortcuts";
import { backLabel } from "./shell/backLabel";
// Loaded with the app: it tells the router what stands above each screen (`registerStructure`).
import "./shell/breadcrumbs";
import { clearShownFrame, publishShownFrame, sameShownFrame, type ShownFrame } from "./shell/shownPlace";
import type { Screen } from "./route";
import { Column, Foot, Header, Rail, useChatThreadIds } from "./shell/Sidebar";
import { SidebarEdges, sidebarCollapsing, sidebarOff, sidebarStyle } from "./shell/SidebarResize";
import { Dock, dockOn } from "./shell/Dock";
import { seedPane, watchPane } from "./shell/viewport";
import { inboxWide, setInboxBeside } from "./shell/inboxSplit";
import { isReviewQueueActive } from "./asks/reviewQueue";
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
import { OnboardingHost } from "./onboarding/Onboarding";
import { LISTS } from "@pill/sync";
import { mode } from "./theme";
import { the, useList, useRow, warm } from "./sync";
import "./features";
import { inboxHistoryActive } from "./asks/historyOffered";
import { terminalAway, terminalOffered } from "./terminal/offered";
import { ASSISTANT_NAME, Ic, now, str } from "./ui";
import { lastTurnAt, lastTurnTitle, shortAgo, threadTitle } from "./shell/threadOrder";
import { hasDraft } from "./drafts";

import { Composer, mayAutoFocusPointer } from "./thread/Composer";
import { UpdateBanner } from "./shell/Update";
import { EntityHoverHost } from "./attach/EntityHover";
import { ContextMenuHost } from "./kit/ContextMenuHost";
import { UpdatingHub } from "./shell/Updating";
import { WhatsNewHost } from "./shell/WhatsNew";
import { ThreadPane } from "./thread/Thread";
import { SplitWorkspace, primarySplit } from "./shell/SplitWorkspace";
import { MiniActivityPill } from "./shell/MiniActivityPill";
import { exposeSplitHooks, focusOtherSplitPane, isSplitShortcut, paneFocusKey, splitShown, toggleSplitPane } from "./shell/splitPane";
import { PriorityDialog } from "./outcome/Priority";
import { CopyToast } from "./CopyId";
import { UndoToast } from "./asks/UndoToast";
import { Announcer } from "./shell/Announcer";
import { DeliverablePage } from "./deliverables/DeliverablePage";
import { SharedSurfaceHost } from "./deliverables/sharedSurface";
import { bootDeliverables } from "./deliverables/boot";
import { registerDeliverableMic, registerDeliverableVoiceHost } from "./deliverables/mic";
import { bootNoteAttach } from "./deliverables/notes/noteAttachRegistry";
import { VoiceButton } from "./dictation/VoiceButton";
import { VoiceBar, VoiceNotice, useVoiceHost } from "./dictation/voiceHost";
import { NoticeView } from "./asks/NoticeView";
import { BridgeRuntime } from "./shell/BridgeRuntime";
import { peeking, setPeeking } from "./shell/swipePeek";
import { appLocked } from "./shell/appLockState";
import { InitialSyncGate, SyncChromeHost, SyncChromeStatus, SyncOfflineBar, bindSyncChrome } from "./shell/InitialSync";
import { SessionChromeHost } from "./shell/SessionChromePill";
import { useSync } from "./shell/hub";
import { NewProjectHost } from "./project/NewProject";
import { FRESH_PANE, focusAfterNew, focusFreshComposer, hasBlockingDialog, isApplePlatform, isNewThreadShortcut } from "./shell/newShortcut";
import { NewTargetPicker } from "./shell/NewTargetPicker";
import { useOpenOnBoot } from "./settings/OpenOnRow";
import { isPopoutWindow, takePopoutClick, threadPopoutTarget, usePopoutNavigation } from "./shell/popout";
import { PopoutBar } from "./shell/PopoutBar";
import { nameDir } from "./hive/provenance";

// Screens off the first screen's path, each its own chunk: loaded the first time it is opened, or once the app is
// idle after its first screen (`preloadScreens`), so the boot parses and runs only what it draws. Settings, Runs,
// the wiki and a project's page stay in the boot chunk: the sidebar and the composer reach them anyway.
const NeedsYou = later(() => import("./asks/NeedsYou"), "NeedsYou");
const InboxHistory = later(() => import("./asks/InboxHistory"), "InboxHistory");
const AskView = later(() => import("./asks/AskView"), "AskView");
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
const ViewRoute = later(() => import("./views/ViewRoute"), "ViewRoute");
const InAppChat = later(() => import("./chat/InAppChat"), "InAppChat");
const LATER = [NeedsYou, InboxHistory, AskView, Outcome, Board, Files, TerminalScreen, Assistant, Usage, Queue, AgentDiscussions, ChannelChat, ViewsIndex, DeliverablesIndex, ViewRoute, InAppChat];

/**
 * A screen from a chunk of its own, as the component `name` that `load` brings. Loaded, it draws at once, as if it
 * were in the boot chunk: no boundary, nothing async in between, so the screen reads its rows exactly as before. Opened
 * before its chunk has come, the empty pane stands in for the moment it takes (never a spinner). A chunk that fails
 * leaves that empty pane: nothing is wedged (the next open asks for it again), but a browser may answer the same failed
 * fetch again, so the real recovery is main.tsx's `vite:preloadError`, which reloads a page with nothing to lose or
 * offers "Update ready" where words would be lost (a failed idle preload can so offer it with no new release behind it).
 */
function later<M extends Record<string, unknown>, K extends keyof M & string>(load: () => Promise<M>, name: K): M[K] & { preload: () => Promise<unknown> } {
  let got: ((props: Record<string, unknown>) => JSX.Element) | undefined;
  let loading: Promise<unknown> | undefined;
  const [ready, setReady] = createSignal(false);
  const preload = (): Promise<unknown> =>
    (loading ??= load().then(
      (m) => {
        got = m[name] as typeof got;
        setReady(true);
      },
      (e: unknown) => {
        loading = undefined;
        throw e;
      },
    ));
  const draw = (props: Record<string, unknown>): JSX.Element => {
    const C = got!;
    return <C {...props} />;
  };
  const View = (props: Record<string, unknown>): JSX.Element => {
    if (!got) void preload().catch(() => undefined);
    return (
      <Show when={ready()} fallback={<div class="main" />}>
        {draw(props)}
      </Show>
    );
  };
  return Object.assign(View, { preload }) as unknown as M[K] & { preload: () => Promise<unknown> };
}

/**
 * Every screen chunk loaded once the first screen is drawn and the page is idle, one after another, so opening any
 * of them later draws at once. A chunk that fails to come is met as any other (main.tsx's `vite:preloadError`: the
 * page is stale, so it reloads, or offers to where words would be lost), and its screen asks for it again when opened.
 * Under the tests every chunk is asked for as the app starts: what a screen's module gives them (`__pillAskView`…) is
 * there with the app.
 */
function preloadScreens(): void {
  whenIdle(loadScreens);
}

function loadScreens(): void {
  void (async () => {
    // The Terminal's, with xterm.js in it, only where it can be opened: opened elsewhere later, it loads then.
    for (const screen of LATER) if (screen !== TerminalScreen || terminalOffered()) await screen.preload().catch(() => undefined);
  })();
}
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) loadScreens();

/** `run` when the page has nothing else to do (or after a second and a half, where there is no idle callback). */
function whenIdle(run: () => void): void {
  const w = globalThis as { requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number };
  if (w.requestIdleCallback) w.requestIdleCallback(run, { timeout: 4000 });
  else setTimeout(run, 1500);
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
  // behind and whether it was a jump, so a Board, a wiki doc, an open task or a Back button waits with them.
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
    if (!was || s.kind !== "thread" || untrack(phone) || released() === v || untrack(() => !!the().thread(s.id))) return v;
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
 * a project (no pal stands at either), one composition in the middle of the pane until an ask, a brief or a value shown once stands there.
 */
function NewThread(props: { project: string | null }): JSX.Element {
  const m = useModel();
  const assistant = () => str(m.workspace()?.assistant_name) || ASSISTANT_NAME;
  const ask = () => {
    const a = attached();
    return a && a.project === props.project ? a.ask : null;
  };
  /** Nothing to read stands here yet: the title and the composer are the whole screen (`new-start.css`). */
  const calm = () => !ask() && brief()?.project !== props.project && !holdsOnce();
  return (
    <section class="th pane fresh" ref={(el: HTMLElement) => seedPane(el)} data-calm={calm() ? "" : undefined} aria-labelledby="nt-t">
      <header class="thh">
        {/* A phone's Back; none on a desktop or an iPad, the sidebar folded or not, as Home's threads have none (#53300). */}
        <Show when={phone()}>
          <button type="button" class={{ ib: true, bk: true, "bk-on": true }} aria-label={backLabel()} title={backLabel()} onClick={() => void back()}>
            <Ic i="i-back" />
          </button>
        </Show>
        {/* Where it starts, switched in place beside the title (Cmd+J): the draft goes along. */}
        <div class="who nt-who">
          <h1 id="nt-t">{props.project ? "New discussion" : "New thread"}</h1>
          <NewTargetPicker project={props.project} />
        </div>
        <SyncChromeStatus />
      </header>
      <SyncOfflineBar />
      <div class="msgs">
        <Show when={ask()}>
          {(id) => (
            <div class="th-ask fresh-ask">
              <div class="th-ask-bar">
                <span>Discussing ask</span>
                <button type="button" class="ib" aria-label="Remove the ask" title="Remove the ask" onClick={() => setAttached(null)}>
                  <Ic i="i-x" />
                </button>
              </div>
              <AskCard id={id()} inThread noDiscuss />
            </div>
          )}
        </Show>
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
        <div class="who">
          <h1 id="ht-t">{today(now())}</h1>
        </div>
        <SyncChromeStatus />
        <button type="button" class="btn" aria-keyshortcuts="Meta+N Control+N" onClick={() => go({ project: null, screen: { kind: "new" } })}>
          New thread
        </button>
      </header>
      <SyncOfflineBar />
      <div class="msgs home-msgs">
        <GettingStarted />
        <div class="gl ht-gl">
          <WaitingOnYou project={null} />
          <WorkingNow project={null} />
          <Notices project={null} />
        </div>
        <Show when={keys().length > 0}>
          <h2 class="ht-h">Threads</h2>
        </Show>
        <BulkBar ids={pickedNow()} onClear={clearPicked} />
        {/* With Getting started on screen (no thread at all yet), it says what comes next. */}
        <Show when={keys().length > 0} fallback={anyThread().length > 0 ? <p class="nil">No threads yet</p> : null}>
          <Windowed class="htl" keys={keys()} rowHeight={56}>
              {(key, sits) => {
                const t = useRow("thread", () => key);
                return (
                  <Show when={t()} fallback={<PendingRow at={sits} />}>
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
                              fullLead: () => swipeLeadFull({ thread: key, name: str(row().title) || "New thread", pinned: pinned(), row: row() }),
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
                                <span class="dft">Draft</span>
                              </Show>
                              <Show when={pinned()}>
                                <span class="sr">, pinned</span>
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
                          <SwipeLead thread={key} name={str(row().title) || "New thread"} pinned={pinned()} row={row()} />
                          <ThreadActions
                            id={key}
                            project={null}
                            name={str(row().title) || "New thread"}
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
 * stops pressed. Never in a shipped build: only in dev, or when a test harness sets `__PILL_TEST__` before the page loads.
 */
function exposeSessionHooks(): void {
  if (!(import.meta.env.DEV || import.meta.env.MODE === "test" || (globalThis as { __PILL_TEST__?: unknown }).__PILL_TEST__ === true)) return;
  const sessions = {
    fixture: async (name: string, opts: Record<string, unknown> = {}) => (await import("./demo/sessionFixtures")).install(name, opts),
    clear: async () => (await import("./demo/sessionFixtures")).remove(),
    sent: async () => (await import("./demo/sessionFixtures")).sent(),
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
  // Every deliverable adapter, registered once at startup (DL-2C): a file of any kind opens in every placement.
  bootDeliverables();
  // A deliverable's note fields carry files and references through the app's own upload and Attach window.
  bootNoteAttach();
  // A deliverable's note fields speak through the app's own mic (Open point 12), and take spoken words as the
  // composer does: the live waveform bar across the field while its mic records (waves/active #32206).
  registerDeliverableMic(VoiceButton);
  registerDeliverableVoiceHost({ useVoiceHost, VoiceBar, VoiceNotice });
  const model = makeModel();
  const { shown, shownProject, underInbox } = useShown();
  // A pop-out window (`?popout=1`, Wave N3): the one screen under its bar, none of the frame's sidebar, dock or prompts.
  const pop = isPopoutWindow();
  const side = () => !pop && phone() && (drawer() || shown().kind === "none");
  // An edge swipe back to the project's list draws the list under the pane as it moves (`shell/swipeBack.ts`): told
  // as it is drawn, so the rail and the column are put back where they were scrolled before they are seen.
  // The rail and the column are on screen: always at desktop width, on a phone only with the drawer (or its peek, under
  // a swipe back or a push).
  const sideShown = () => !pop && (!phone() || side() || peeking());
  // The Inbox's list and what is open from it, side by side: never a pop-out, one opened from
  // elsewhere (its Back leads there), Inbox History (a page of its own), nor a Quick review, which is one ask at a time
  // by design.
  const inboxSplit = () => !pop && !phone() && shown().kind === "needs" && !inboxHistoryActive(shown()) && inboxWide() && !(inboxOpen() && (!underInbox() || isReviewQueueActive()));
  const inboxOpen = () => (shown() as { ask?: string; notice?: string }).ask || (shown() as { notice?: string }).notice;
  createEffect(() => inboxSplit() && !!inboxOpen(), (on) => void setInboxBeside(on));
  // A window made narrower while something is open beside the list: the open one has the page, and the list it stood
  // beside is kept, out of sight, until that one is closed. Wider again, or closed, the list is as it was left (where it
  // was scrolled, its cursor). One opened in a narrow window takes the list's place, as ever: nothing is kept for it. Kept
  // by the project whose list it is: another project's ask opened meanwhile lets it go, and never draws that project's own
  // list out of sight (drawn, it would count as looked at: `m.seen.look`).
  const inboxOf = () => shownProject() ?? "home";
  const inboxKept = createMemo<string | null>((was) => (shown().kind === "needs" && !inboxHistoryActive(shown()) && !!inboxOpen() && !pop && !phone() && underInbox() && !isReviewQueueActive() && (inboxSplit() || was === inboxOf()) ? inboxOf() : null));
  /** Whose list the Inbox draws, in sight or kept; none with something open alone. One key, so no list is made on the way to none. */
  const inboxList = createMemo<string | null>(() => (!inboxOpen() || inboxKept() === inboxOf() ? inboxOf() : null));
  // Which header says the sync follows the frame's own `side` and the phone's Search laid over it. The sidebar's health
  // mark is icon-only (its words in its title), so the active screen's header always says the sync, once.
  bindSyncChrome({ side, overlay: searching, footSays: () => false });
  // A newly paired device's first sync covers the app until its first screen has come; the app runs under it.
  const sync = useSync();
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
    preloadScreens();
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
    onNavTransition((dir, from, to, _behind, carried) => {
      arriving.move(dir, from, to, carried);
      playPhoneTransition(dir, frame, {
        under: from.project === to.project,
        onPeek: (on) => setPeeking(on, "push"),
        still: frameStill,
        left: from.screen.kind === "thread" ? from.screen.id : null,
      });
    }),
  );
  onSettled(() => startPressTint());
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
          class={{ scr: true, pd: true, app: true, r27: true, "ib-on": inboxSplit() && !!inboxOpen(), popout: pop, phn: phone(), side: side(), dock: dockOn(), "sb-off": sidebarOff(), "sb-collapsing": sidebarCollapsing(), isync: sync().gate, "sp-on": splitShown() }}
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
          </Show>
          {/* The member and the health at the sidebar's foot; on the phone they are More's (its sheet and its dot). */}
          <Show when={!pop}>
            <Show when={!phone()}>
              <Foot />
            </Show>
            <SidebarEdges />
          </Show>
          <Switch fallback={<div class="main" />}>
            <Match when={(shown().kind === "overview" || ((shown().kind === "none" || shown().kind === "onboarding") && !phone())) && shownProject()}>
              <Show when={shownProject()} keyed>
                {(id) => <Project id={id} />}
              </Show>
            </Match>
            <Match when={(shown().kind === "none" || shown().kind === "onboarding" || shown().kind === "overview") && !shownProject() && !phone()}>
              <HomeThreads />
            </Match>
            <Match when={shown().kind === "overview" && !shownProject() && phone()}>
              <HomeOverview />
            </Match>
            <Match when={shown().kind === "thread"}>
              <Show when={(shown() as { id: string }).id} keyed>
                {(id) => <ThreadPane id={id} split={splitShown() ? primarySplit : undefined} />}
              </Show>
            </Match>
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
              <Show when={shownProject() ?? "home"} keyed>
                {(_where) => <InboxHistory />}
              </Show>
            </Match>
            <Match when={shown().kind === "needs"}>
              {/* The Inbox at every width, in one place, so a window resized across the reading pane's width draws neither the
                  list nor what is open afresh. A wide window has them side by side (`shell/inboxSplit.ts`); a narrower one has
                  the open one alone, the list it stood beside kept out of sight (`inboxKept`). */}
              <Show when={inboxList()} keyed>
                {(where) => <NeedsYou project={where === "home" ? null : where} away={!!inboxOpen() && !inboxSplit()} />}
              </Show>
              <Show when={(shown() as { notice?: string }).notice} keyed>
                {(id) => <NoticeView id={id} />}
              </Show>
              <Show when={(shown() as { ask?: string }).ask} keyed>
                {(id) => <AskView id={id} />}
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
                {(id) => <Roles project={id} />}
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
            <WhatsNewHost />
          </Show>
          <UpdatingHub />
          <CopyToast />
          <Announcer />
          {/* The one Deliverable Surface beside a thread and Expanded share: moved between them, never mounted again. */}
          <SharedSurfaceHost />
        </div>
        {/* This device's focus, notifications, push, links, shares and the App lock (platform/bridgeRuntime.ts): the
            lock beside the frame, never under the first sync's inert gate. */}
        <div class="cft-top" data-mode={mode()}>
          <LaunchLayer gate={() => sync().gate} />
          <ShipHost />
          {REVIEW && <ReviewBar />}
        </div>
        <BridgeRuntime side={side} onPeek={(on) => (setPeeking(on), flush())} />
      </div>
    </ModelContext>
  );
}
