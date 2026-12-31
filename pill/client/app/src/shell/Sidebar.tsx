// The sidebar, as board 9c draws it: the header row (the lockup is Home),
// the rail of projects, the project's column, and the foot.

import { RailPlace } from "../craft/rail";
import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { LISTS, mergeMemberUiPrefs, resolveMemberUiPrefs } from "@pill/sync";
import type { Json, ListSpec, MemberUiPrefsPatch, Row } from "@pill/sync";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/solid/menu";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { useModel } from "../model";
import { useWaiting } from "../assistant/act";
import { AssistantAvatar } from "../assistant/AssistantAvatar";
import { type GoOpts, type Place, OTHER_OUTCOME, discussBrief, drawer, go as goTo, hashOf, isOtherOutcome, openChat, openThread as openThreadAt, phone, place, settingsAt } from "../route";
import { armedDragProps, clearOwnDrag, dragProps, dropProps, onAction, pointerDragEndedAt, pointerDragging, pointerRefDrag, putRef, readRef, refDropTarget } from "../attach/drag";
import type { PointerReorder } from "../attach/drag";
import type { PendingRef } from "../attach/format";
import { rankAt } from "./rank";
import { startWith } from "../attach/Chips";
import { useWarmTop } from "../hive/warmTop";
import { cancelWarmIntent, hubConfig, send, status, the, useHealth, useList, useOtherItemCount, usePage, usePicks, useRow, useRows, useRowsLoaded, warm, warmIntent } from "../sync";
import type { PageHandle } from "../sync";
import { terminalOffered } from "../terminal/offered";
import { askReuse, projectTerminalPlace, resolveProjectTerminalTarget } from "../terminal/projectTarget";
import { sessionsSure } from "../terminal/sessions";
import { nodeOnline } from "../files/online";
import { useMoreKept } from "./moreKept";
import { foldCount } from "../paging";
import { sendSaid } from "./sendSaid";
import { viaWords } from "../hubConfig";
import { toast } from "../kit/Toast";
import { READING_PICK_FIELDS, hiddenThreadsReading, hiddenThreadsUnreadCount, readTeller, readThread, useHubMarks, useThreadReading, visited } from "../seen";
import type { Reading } from "../seen";
import { clearDraft, draftSummary, hasDraft, newDraftKey } from "../drafts";
import type { DraftSummary } from "../drafts";
import { carriedLabel } from "../attach/userText";
import { setSearching } from "../search/state";
import { useSettings } from "../settings/state";
import { arrived, arriving, openNewProject } from "../project/newProjectState";
import { failing, runsOf } from "../runs/model";
import { listedRoutine } from "../runs/listed";
import { OUTCOME_PAGE, OUTCOME_STEP, heldFolds } from "./outcomeFolds";
import { ASSISTANT_NAME, Ic, Pg, ProjectIcon, LOCKUP, harnessName, now, str } from "../ui";
import { REMOVED, chatsOf } from "../chat/chat";
import { BulkBar, DRAG_TYPE, SnoozeMenu, SweepPill, ThreadActions, dragging, restore, setDragging, settleManySaid, settleSaid, useThreadGroups, wakeLabel } from "./settle";
import { createSweep, lastPointerType, sweepActive } from "./sweep";
import type { Sweep } from "./sweep";
import { CopyIdButton } from "../CopyId";
import { closeSwiped, swipeable } from "./swipe";
import { SwipeLead, swipeLeadFull } from "../kit/SwipeLead";
import { DOUBLE_TAP_MS, DOUBLE_TAP_PX, bindRename, doubleTaps, focusRename, holdRestHeight, sendRename, trailingClick } from "./inlineRename";
import { giveFocusBack } from "../thread/keysTaken";
import { sandboxStatusLine } from "../thread/sandboxStatus";
import { type FleetRollout, updateFields } from "../fleet/data";
import { plainVersion } from "../fleet/words";
import { foldOpening } from "./foldOpen";
import type { RenameEnd } from "./inlineRename";
import { PendingRow, Windowed } from "./window";
import { keepScroll } from "./sidebarScroll";
import { halfName, headAlone, hiddenSettled, halvesShown, jobWaiters, moveHalf, movedWords, outcomesShown, settledFoldHidden, sidebarSections, splitSidebarThreads, threadMark } from "./grouping";
import type { Half, HiddenSettled, SidebarSections, SidebarSplit } from "./grouping";
import { lastTurnAt, lastTurnTitle, reorderWithinGroup, shortAgo, splitPinned, stepWithinGroup, threadTitle, visibleThreadKeys } from "./threadOrder";
import { swipePeeking } from "./swipePeek";
import type { Mark } from "./grouping";
import type { RowAt } from "./window";
import { StopsDialog } from "./Stops";
import { PriorityInfo } from "../outcome/Priority";
import { overviewOffered } from "../project/overviewOffered";
import { useWikiPages } from "../wiki/pages";
import { freshness, wantsLook } from "../wiki/freshness";
import "./sidebar-reorder.css";
import "./health.css";
import "../design/first-over-settings.css";
import { useSync } from "./hub";
import { lineMs, lowBandwidthRead } from "../lowBandwidth";
import { leaveOther } from "./leave";
import { desktopMode } from "./workspace";
import { desktopStanding, mayRestart, pressRestart } from "./Update";
import { inHand, standingLine } from "./desktopStanding";
import type { DesktopStanding } from "./desktopStanding";
import { hubLines, lineFault, healthNote, lineNote, lowBandwidthFacts, lowBandwidthNote, showSignInAgain, signInAgain, signsItselfIn } from "./link";
import { getPlatform } from "../platform";
import { newKeys, searchKeys } from "./keyHints";
import { takePopoutClick, threadPopoutTarget } from "./popout";
import type { SyncProgress } from "./link";
import { SyncChromeStatus, SyncOfflineBar } from "./InitialSync";
import { SessionChromeSlot } from "./SessionChromePill";
import { linkWordSaid } from "./link";
import type { LinkWord } from "./link";
import { plainWords } from "./refusals";
import "../i18n/catalogs/en/shell";
import { localeNow } from "../i18n/current";
import { t } from "../i18n/t";
import { announce } from "./Announcer";
import { useProjectRoles, useRoleLoads } from "../roles/load";
import { lagWords, memoryWords } from "./lag";
import { checkFacts, checkName, checkRef, checkWord } from "./checks";
import { diagnosisOf, fixBrief, forAgent } from "./fix";
import type { Diagnosis } from "./fix";
import { inboxCountAt, inboxCounts } from "./inbox";
import { integrationRows } from "../settings/integrations/rows";
import { placeState } from "../settings/placesWords";
import type { InboxCounts } from "./inbox";
import { columnNavShown, inAppRowShown } from "./columnNav";
import { useInAppOn, useInAppUnread } from "../chat/inAppData";
import { badgeText } from "../chat/inApp";
import { hubListsDiscussion } from "../thread/messageable";
import { SidebarSlot } from "../views/SidebarSlot";
import { useViews } from "../views/data";
import { hasPinned, openWikiPin } from "../views/model";
import { nameDir } from "../hive/nameDir";
import { lessMotion } from "../appearance/motion";
import { later, nothing } from "../kit/later";

/** Settings' list of areas, the column's body while the member is in Settings: asked for ahead with Settings (`App.tsx`, `SOON`). */
export const SettingsSide = later(() => import("../settings/Settings"), "SettingsSide", nothing);

// What the sidebar opens stands under its default parent, whatever the pane beside it shows: a pick from a list is no step
// down from the screen it replaces (`GoOpts.under`).
const go = (to: Place, opts?: GoOpts): void => goTo(to, { under: null, ...opts });
const openThread = (id: string, project: string | null): void => openThreadAt(id, project, { under: null });

const SHOWN = 6;

/** The Inbox's counts as the Inbox lists them (`inbox.ts`): never an ask from a channel's thread; access requests too. */
export function useInbox(): () => InboxCounts {
  const m = useModel();
  const integrations = integrationRows();
  return createMemo(() => inboxCounts(m.asks(), m.askThreads(), m.projectOf, integrations.requests() as unknown as Row[]));
}

export function Header(): JSX.Element {
  return (
    <header class="sh">
      <a class="wmk" href="#/" aria-label={t("common.home")} data-tips="off" innerHTML={LOCKUP} onClick={(e) => (e.preventDefault(), go({ project: null, screen: { kind: "none" } }))} />
      {/* The phone's drawer says the sync across from the lockup; offline, a row of its own under it (#19262). */}
      <SyncChromeStatus at="side" />
      <button type="button" class="ib tn" aria-label={t("common.search")} data-tip={t("common.search")} data-tip-keys={searchKeys()} aria-haspopup="dialog" onClick={() => setSearching(true)}>
        <Ic i="i-search" />
      </button>
      <button type="button" class="ib tn" aria-label={place().project ? t("common.newDiscussion") : t("common.newThread")} data-tip={place().project ? t("common.newDiscussion") : t("common.newThread")} data-tip-keys={newKeys()} aria-keyshortcuts="Meta+N Control+N" onClick={() => go({ project: place().project, screen: { kind: "new" } })}>
        <Ic i="i-compose" />
      </button>
      {/* The metered sessions, a row of their own under the drawer's header on a phone (NI-P4). */}
      <SessionChromeSlot at="drawer" />
      <SyncOfflineBar at="side" />
    </header>
  );
}

/**
 * Keeps the focus on a row moved with the keyboard: the list is drawn again when the record answers, which can drop
 * the focus, so the row is found again (by `find`) and focused, for a few seconds and only while the focus is lost or
 * still in `within`.
 */
function keptFocus(within: string, find: (id: string) => string) {
  let held: { id: string; until: number } | null = null;
  const put = () => {
    const h = held;
    if (!h || performance.now() > h.until) return void (held = null);
    const at = document.activeElement;
    if (at && at !== document.body && !at.closest(within)) return void (held = null);
    const el = document.querySelector<HTMLElement>(find(h.id));
    if (el && at !== el) el.focus();
  };
  return {
    hold(id: string) {
      held = { id, until: performance.now() + 3000 };
      requestAnimationFrame(put);
    },
    again() {
      if (held) requestAnimationFrame(put);
    },
  };
}

export function Rail(props: { visible?: () => boolean }): JSX.Element {
  const m = useModel();
  const inbox = useInbox();
  // Away from Home (in a project, or Files), Home's button carries the assistant's unread In-app messages, which
  // Home's own row says while Home is shown. Never on a phone: its dock's Home says them.
  const inAppOn = useInAppOn();
  const inAppUnread = useInAppUnread();
  const homeHere = () => place().project === null && place().screen.kind !== "files";
  const homeUnread = () => (!phone() && !homeHere() && inAppOn() ? badgeText(inAppUnread()) : null);
  // A phone's drawer hides the rail while a screen is open: it comes back scrolled where it was.
  const kept = keepScroll(() => props.visible?.() ?? true);
  const open = createMemo(() => m.projects().filter((p) => p.state !== "archived"));
  const settings = useSettings();
  // As the system window offers it: where the record lets a project be made.
  const canCreate = () => (settings() ?? []).some((x) => str(x.name) === "Create");
  // A reference dropped on Home starts a thread with it; on a project, a discussion there.
  const [over, setOver] = createSignal<string | null>(null);
  const mark = (key: string) => (on: boolean) => setOver((o) => (on ? key : o === key ? null : o));
  const target = (key: string, project: string | null) => dropProps((r) => startWith(project, r), mark(key));
  // A drag called off over the rail (Escape, a lift let go) may end with no `dragleave`: no button stays marked for it.
  const unmark = () => setOver(null);
  window.addEventListener("dragend", unmark);
  onCleanup(() => window.removeEventListener("dragend", unmark));
  // The same, for a reference dragged on the pointer (`pointerRefDrag`). A project is never dropped on a project: along
  // the rail a project's drag puts it in order (on the desktop's own drag), never starts a discussion in its neighbour.
  // Home still takes one, as on the desktop.
  const pointerTarget = (key: string, project: string | null) => (el: HTMLElement) =>
    refDropTarget(el, { accepts: (r) => project === null || r.kind !== "project", over: mark(key), drop: (r) => startWith(project, r) });
  // A project dragged along the rail is put in a new place among the others (`project.rank`); dropped anywhere else
  // it is a reference, as before.
  const [moving, setMoving] = createSignal<string | null>(null);
  const [slot, setSlot] = createSignal<{ id: string; after: boolean } | null>(null);
  // Any drag that starts (heard first, in the capture phase, before its source's own `dragstart`) forgets a rail drag
  // whose `dragend` never came (iOS/WebKit may not send it): a thread or an outcome dragged over the rail later is a
  // reference, never taken for that project being put in order. The rail's own drag sets `moving()` after this.
  const forgetMove = () => {
    setMoving(null);
    setSlot(null);
  };
  window.addEventListener("dragstart", forgetMove, true);
  onCleanup(() => window.removeEventListener("dragstart", forgetMove, true));
  const moveTo = (target: string, after: boolean) => {
    const from = moving();
    setMoving(null);
    setSlot(null);
    if (!from || from === target) return;
    const order = open().map((p) => str(p.id));
    const rest = order.filter((id) => id !== from);
    const to = rest.indexOf(target) + (after ? 1 : 0);
    if (order.indexOf(from) === to) return;
    const rankOf = (id: string) => str(open().find((p) => str(p.id) === id)?.rank) || null;
    void sendSaid("project.rank", { project: from, rank: rankAt(order, from, to, rankOf) }, t("shell.side.project.notMoved"));
  };
  // A phone's rail runs across (`.phn > .rail`): a project lands before or after another by the pointer's side of it,
  // left or right, and its line stands upright.
  const sideOf = (box: DOMRect, x: number, y: number) => (phone() ? x > box.left + box.width / 2 : y > box.top + box.height / 2);
  // The same order on the pointer (iPadOS, a finger held): over the rail's projects the project is put in order (itself
  // included: it is never dropped on itself), between them the line stays where it was; anywhere else (Home, Files,
  // a composer) the drag is a reference again.
  const railOrder = (from: string): PointerReorder | null => {
    if (open().length < 2) return null;
    const over = (x: number, y: number): boolean => {
      const hit = document.elementFromPoint(x, y);
      const b = hit?.closest<HTMLElement>("button[data-project]");
      if (b && railEl?.contains(b)) {
        const to = b.dataset.project!;
        if (to === from) setSlot(null);
        else setSlot({ id: to, after: sideOf(b.getBoundingClientRect(), x, y) });
        return true;
      }
      if (hit === railEl) return true;
      setSlot(null);
      return false;
    };
    return {
      start: () => setMoving(from),
      move: over,
      drop: (x, y) => {
        if (!over(x, y)) return false;
        const s = slot();
        if (s) moveTo(s.id, s.after);
        return true;
      },
      cancel: () => {
        setMoving(null);
        setSlot(null);
      },
      scroller: () => railEl ?? null,
    };
  };
  // Alt+Up and Alt+Down move the focused project one place; the move is said (the app's announcer), and the focus stays
  // on it.
  const keep = keptFocus(".rail", (id) => `.rail button[data-project="${CSS.escape(id)}"]`);
  createEffect(
    () => open().map((p) => str(p.id)).join(),
    () => keep.again(),
  );
  const keyMove = (id: string, by: -1 | 1) => {
    const order = open().map((p) => str(p.id));
    const at = order.indexOf(id);
    const to = at + by;
    if (at < 0 || to < 0 || to >= order.length) return;
    const rankOf = (x: string) => str(open().find((p) => str(p.id) === x)?.rank) || null;
    keep.hold(id);
    void sendSaid("project.rank", { project: id, rank: rankAt(order, id, to, rankOf) }, t("shell.side.project.notMoved"));
    announce(t("shell.side.moved", { name: str(open()[at]?.name) || t("common.project"), n: String(to + 1), of: String(order.length) }));
  };
  // A project just made here is added at the rail's end, which scrolls: once its button is drawn, it is brought into
  // view (in place under reduced motion), whichever way New project was opened.
  let railEl: HTMLElement | undefined;
  createEffect(
    () => [arriving(), open().length] as const,
    ([id]) => {
      if (!id || !railEl) return;
      const at = railEl.querySelector<HTMLElement>(`button[data-project="${CSS.escape(id)}"]`);
      if (!at) return;
      const still = lessMotion();
      requestAnimationFrame(() => at.scrollIntoView({ block: "nearest", inline: "nearest", behavior: still ? "auto" : "smooth" }));
      arrived(id);
    },
  );
  return (
    <nav
      ref={(el: HTMLElement) => {
        railEl = el;
        kept(el);
      }}
      class="rail"
      aria-label={t("shell.side.rail")}
      // A phone's rail scrolls sideways on purpose (layout-lint's data-scroll-x); desktop/tablet rails stay unmarked
      // (vertical only — shell-fits-window.test.mjs guards their scrollWidth <= clientWidth).
      data-scroll-x={phone() ? "" : undefined}
      // Each button's tip (kit/tooltip.ts): at once, and beside it, over the sidebar.
      data-tips="now"
      data-tip-side="end"
    >
      <button
        type="button"
        ref={pointerTarget("home", null)}
        class={{ hmi: true, dpo: over() === "home" }}
        aria-label={homeUnread() ? t(inAppUnread() === 1 ? "shell.side.homeUnread.one" : "shell.side.homeUnread.many", { n: String(inAppUnread()) }) : t("common.home")}
        data-tip={t("common.home")}
        aria-current={homeHere() ? "page" : undefined}
        onClick={() => go({ project: null, screen: { kind: "none" } })}
        {...target("home", null)}
      >
        <Ic i="i-home" />
        <Show when={homeUnread()}>
          {(n) => (
            <b class="rail-n num" aria-hidden="true">
              {n()}
            </b>
          )}
        </Show>
      </button>
      {/* Files belong to no project: every paired node's, from anywhere. */}
      <button type="button" class="hmi fxr" aria-label={t("common.files")} data-tip={t("common.files")} aria-current={place().screen.kind === "files" ? "page" : undefined} onClick={() => go({ project: null, screen: { kind: "files" } })}>
        <Ic i="i-folder" />
      </button>
      <For each={open()} keyed={(p) => str(p.id)}>
        {(p) => {
          const id = () => str(p().id);
          const needs = () => inboxCountAt(inbox(), id()) > 0;
          const drop = target(id(), id());
          return (
            <button
              type="button"
              ref={(el: HTMLButtonElement) => {
                pointerTarget(id(), id())(el);
                // iPadOS: a press dragged with no drag of the browser's own puts the project in order along the rail, and
                // carries it as a reference off it.
                pointerRefDrag(el, { ref: () => ({ kind: "project", id: id(), title: str(p().name) }), reorder: () => railOrder(id()) });
              }}
              class={{ dpo: over() === id() && !moving(), drg: moving() === id(), dpb: slot()?.id === id() && !slot()!.after, dpa: slot()?.id === id() && slot()!.after }}
              draggable="true"
              onDragStart={(e: DragEvent) => {
                if (!e.dataTransfer) return;
                e.dataTransfer.effectAllowed = "all";
                putRef(e, { kind: "project", id: id(), title: str(p().name) });
                e.dataTransfer.setData(PROJECT_DRAG, id());
                document.documentElement.dataset.dragging = "ref";
                setMoving(id());
              }}
              onDragEnd={() => {
                delete document.documentElement.dataset.dragging;
                clearOwnDrag();
                setMoving(null);
                setSlot(null);
              }}
              onDragOver={(e: DragEvent) => {
                // A project of the rail's own being dragged: `moving()`, which only this rail's drag sets, and the drag
                // under the event is that project's (`isDragOf`). WebKit may leave `PROJECT_DRAG` out of `types`: read
                // from them, the drag would fall through to the reference's drop below and start a discussion in the
                // neighbour.
                if (isDragOf(e, "project", moving())) {
                  e.preventDefault();
                  if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
                  if (moving() === id()) return setSlot(null);
                  setSlot({ id: id(), after: sideOf((e.currentTarget as HTMLElement).getBoundingClientRect(), e.clientX, e.clientY) });
                  return;
                }
                drop.onDragOver(e);
              }}
              onDragLeave={() => {
                setSlot((s) => (s?.id === id() ? null : s));
                drop.onDragLeave();
              }}
              onDrop={(e: DragEvent) => {
                if (isDragOf(e, "project", moving())) {
                  e.preventDefault();
                  const s = slot();
                  moveTo(id(), s?.id === id() ? s.after : false);
                  return;
                }
                drop.onDrop(e);
              }}
              aria-label={needs() ? t("shell.side.project.needs", { name: str(p().name) }) : str(p().name)}
              aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
              data-project={id()}
              title={str(p().name)}
              data-tip={needs() ? `${str(p().name)} · ${t("common.needsYourAnswer")}` : str(p().name)}
              // A name's own brackets are its own, never a shortcut.
              data-tip-keys=""
              aria-current={place().project === id() ? "page" : undefined}
              onClick={() => go({ project: id(), screen: { kind: "none" } })}
              onKeyDown={(e: KeyboardEvent) => {
                if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
                e.preventDefault();
                keyMove(id(), e.key === "ArrowUp" ? -1 : 1);
              }}
            >
              <RailPlace project={id()}>
                <ProjectIcon name={str(p().name)} icon={p().icon} />
              </RailPlace>
            </button>
          );
        }}
      </For>
      <Show when={canCreate()}>
        <button type="button" class="npr" aria-label={t("shell.side.project.new")} title={t("shell.side.project.new")} onClick={() => openNewProject()}>
          <Ic i="i-plus" />
        </button>
      </Show>
    </nav>
  );
}

/** An outline mark before a row's words (a draft's files): its icon, and how many it stands for (drawn past one). */
interface RowLead {
  icon: string;
  count: number;
}

/** What a row's mark says on hover, where the row itself has to: the mark makes way for the row's actions. */
const MARK_TIPS = { needs: "common.needsYourAnswer", stuck: "common.stuck", failed: "common.failed", queued: "shell.side.slot", running: "common.running" } as const;
const markTip = (m: Mark | undefined): string | null => (m && m in MARK_TIPS ? t(MARK_TIPS[m as keyof typeof MARK_TIPS]) : null);

/**
 * One row of the column: the name, then a count, then at most one mark. `starved` (the Roles row) names the roles
 * whose turns wait for their room: the layers mark, and the names on hover over the row's words, count and mark. The
 * count says them to a screen reader (`countSr`), so the button itself carries no title to say them twice.
 */
function SideRow(props: { name: string; icon?: string; lead?: RowLead | null; tip?: string; count?: number | null; countSr?: string; yours?: boolean; mark?: Mark; starved?: string | null; said?: string; draft?: boolean; pinned?: boolean; when?: string; current?: boolean; more?: boolean; shortcuts?: string; onClick?: (e: MouseEvent) => void; onHover?: () => void; onIntent?: () => void; onIntentEnd?: () => void }): JSX.Element {
  return (
    <button
      type="button"
      class={props.more ? "row mo" : props.icon ? "row nvw" : "row"}
      aria-keyshortcuts={props.shortcuts}
      aria-current={props.current ? "true" : undefined}
      // Its mark is hidden under the pointer, so the row says what an updating one waits for.
      title={(props.mark === "updating" ? sandboxStatusLine("updating") : props.when || props.tip) || undefined}
      // The same of any other mark hidden there: its words, then the time. Never in the title, which a screen reader would
      // say after the row's own ", stuck".
      data-tip={markTip(props.mark) ? [markTip(props.mark), props.when || props.tip].filter(Boolean).join(" · ") : undefined}
      // Beside the sidebar: over the row it would hide the one above. The Roles row's stand on its words and its count.
      data-tip-side={props.starved ? undefined : "end"}
      onClick={(e) => props.onClick?.(e)}
      // A pointer passing over only means to open it once it rests (`warmIntent`); a press and focus warm at once.
      onPointerEnter={() => (props.onIntent ? props.onIntent() : props.onHover?.())}
      onPointerLeave={() => props.onIntentEnd?.()}
      onPointerDown={() => props.onHover?.()}
      onFocus={() => props.onHover?.()}
    >
      {/* A place's icon stands beside its name too: the name runs its own way, the icon with the page. */}
      <Show when={props.icon}>{(i) => <Ic i={i()} class="ic nvi" />}</Show>
      {/* Beside the words, never in them: it stands at the column's start, whichever way the words run. */}
      <Show when={props.lead}>
        {(l) => (
          // Said by the row's own words for a screen reader (`said`); the count drawn, never part of its words.
          <span class="nda" aria-hidden="true" data-n={l().count > 1 ? String(l().count) : undefined}>
            <Ic i={l().icon} class="ic s" />
          </span>
        )}
      </Show>
      {/* The name runs its own way, so its two lines are cut at its own end; never `dir="auto"` (see `nameDir`). */}
      <span class={props.more ? "one num" : "one"} dir={nameDir(props.name)} title={props.starved || undefined}>
        {props.name}
      </span>
      <Show when={props.draft}>
        <span class="dft">{t("common.draft")}</span>
      </Show>
      <Show when={props.pinned}>
        <span class="sr">{t("shell.side.said.pinned")}</span>
      </Show>
      <Show when={props.when}>
        <span class="sr">, {props.when}</span>
      </Show>
      <Show when={props.count !== undefined && props.count !== null}>
        <span class={props.yours ? "np num" : "rc num"} title={props.starved || undefined}>
          {props.count}
          <Show when={props.countSr}>
            <span class="sr">{props.countSr}</span>
          </Show>
        </span>
      </Show>
      <Show when={props.mark === "needs"}>
        <span class="mk ny" aria-hidden="true" title={t("common.needsYourAnswer")}>
          <Ic i="i-ask" />
        </span>
        <span class="sr">{t("shell.side.said.needs")}</span>
      </Show>
      <Show when={props.mark === "stuck"}>
        <span class="mk" title={t("common.stuck")}>
          <Ic i="i-fail" />
        </span>
        <span class="sr">{t("shell.side.said.stuck")}</span>
      </Show>
      <Show when={props.mark === "failed"}>
        <span class="mk" title={t("common.failed")}>
          <Ic i="i-fault" />
        </span>
        <span class="sr">{t("shell.side.said.failed")}</span>
      </Show>
      <Show when={props.mark === "queued"}>
        <span class="mk mk-wait" aria-hidden="true" title={t("shell.side.slot")}>
          <Ic i="i-clock" />
        </span>
        <span class="sr">{t("shell.side.said.slot")}</span>
      </Show>
      <Show when={props.starved}>
        <span class="mk lyr" aria-hidden="true" title={props.starved!}>
          <Ic i="i-layers" />
        </span>
      </Show>
      <Show when={props.mark === "running"}>
        <span class="mk" title={t("common.running")}>
          <span class="run mv">
            <i />
          </span>
        </span>
        <span class="sr">{t("shell.side.said.running")}</span>
      </Show>
      <Show when={props.mark === "updating"}>
        <span class="mk mk-upd" aria-hidden="true">
          <Ic i="i-dl" />
        </span>
        <span class="sr">{t("shell.side.said.sandbox")}</span>
      </Show>
      <Show when={props.said}>
        <span class="sr">{props.said}</span>
      </Show>
    </button>
  );
}

/**
 * A list's own way to show more of it or less (Show N more, Show less, a hub's next page): an outline arrow on the
 * column's start edge, its words in the muted ink of a control (never weighed as an unread thread's name), then at
 * most one quiet token on the end edge: how many of the rows it folds away are unread, or how many there are.
 */
function MoreRow(props: { name: string; icon: "i-arrow-d" | "i-up"; toggle?: "expand" | "collapse"; unread?: number; meta?: string | null; onClick: () => void }): JSX.Element {
  return (
    <button type="button" class="row mo sb-more" data-more-toggle={props.toggle} onClick={() => props.onClick()}>
      <Ic i={props.icon} class="ic s sb-more-ic" />
      <span class="one">{props.name}</span>
      <Show when={props.unread && props.unread > 0 ? props.unread : null}>
        {(n) => (
          <>
            <span class="sr">, </span>
            <span class="sb-unread num">
              <bdi>{t("shell.side.unread", { n: String(n()) })}</bdi>
            </span>
          </>
        )}
      </Show>
      <Show when={props.meta}>
        {(m) => (
          <>
            <span class="sr">, </span>
            <span class="sb-meta num">
              <bdi>{m()}</bdi>
            </span>
          </>
        )}
      </Show>
    </button>
  );
}

/** A hub page's label ("Load more · 1,234") as a more row's words and its end token: never a mid-dot in the column. */
function pageWords(label: string): { name: string; meta: string | null } {
  const at = label.indexOf(" · ");
  return at < 0 ? { name: label, meta: null } : { name: label.slice(0, at), meta: t("shell.side.left", { n: label.slice(at + 3) }) };
}

/**
 * A Less that folds its list goes from the page with it: the focus moves to the list's own Show N more in `within`
 * (else the half's head), so a keyboard or a screen reader is never left on the page's body.
 */
function lessThenFocus(within: Element | null, less: () => void): void {
  less();
  const move = (): boolean => {
    const to = within?.querySelector<HTMLElement>("[data-more-toggle=expand]") ?? within?.querySelector<HTMLElement>(".hf");
    to?.focus({ preventScroll: true });
    return !!to && document.activeElement === to;
  };
  queueMicrotask(() => {
    if (!move()) requestAnimationFrame(() => void move());
  });
}

/** Threads that came from a contact on a channel. */
export function useChannelThreads(): () => Row[] {
  return useRows("thread", () => ({ kind: "thread", where: { "origin.kind": "channel" } }));
}

/** A contact's conversation on a channel, as the Assistant opens it. */
export interface ChatRow {
  key: string;
  channel: string;
  contact: string;
  name: string;
  label: string;
  threads: Row[];
}

/**
 * Contacts' conversations: one for each channel a contact has an address on,
 * the conversations that moved last first, then the rest by name. A contact
 * since removed keeps their conversation, under the words for them.
 */
export function useChats(): () => ChatRow[] {
  const contacts = useRows("contact", () => ({ kind: "contact", order: [{ field: "name" }] }));
  const channels = useRows("channel", () => ({ kind: "channel", order: [{ field: "name" }] }));
  const threads = useChannelThreads();
  return createMemo(() => {
    const chats = chatsOf(threads());
    const known = new Set(channels().map((c) => str(c.name)));
    const out: Array<Omit<ChatRow, "key" | "label">> = [];
    const seen = new Set<string>();
    const name = (id: string) => str(contacts().find((c) => c.id === id)?.name) || REMOVED();
    for (const c of chats) {
      seen.add(`${c.channel}\u0001${c.contact}`);
      out.push({ channel: c.channel, contact: c.contact, name: name(c.contact), threads: c.threads });
    }
    for (const c of contacts()) {
      for (const a of (c.addresses as Row[] | undefined) ?? []) {
        const k = `${str(a.channel)}\u0001${str(c.id)}`;
        if (seen.has(k) || !known.has(str(a.channel))) continue;
        seen.add(k);
        out.push({ channel: str(a.channel), contact: str(c.id), name: str(c.name), threads: [] });
      }
    }
    // A name on two channels says which.
    const twice = new Set(out.map((r) => r.name).filter((n, i, all) => all.indexOf(n) !== i));
    return out.map((r) => ({ ...r, key: `${r.channel}\u0001${r.contact}`, label: twice.has(r.name) ? `${r.name}, ${r.channel}` : r.name }));
  });
}

/**
 * The Assistant's threads, which it shows per contact, are left out of Threads by their fields (`listedThread`): a
 * channel's conversation or a thread tagged for a contact. The one that carries neither is the owner's assistant
 * thread from before it was tagged as made: the workspace names it, and this leaves it out.
 */
export function useChatThreadIds(): () => Set<string> {
  const m = useModel();
  return createMemo(() => {
    const own = str(m.workspace()?.assistant_thread);
    return new Set(own ? [own] : []);
  });
}

/**
 * Renaming a row in place: one row at a time (`editingId`), from a double-click, a double-tap or F2. A refusal is said
 * under the list (`renameWhy`), in plain words, until the next rename or a while after, and said at once by the app's
 * announcer (never a live region in the column: it would keep the column live behind a modal).
 */
const [editingId, setEditingId] = createSignal<string | null>(null, { ownedWrite: true });
const [renameWhy, setRenameWhy] = createSignal<string | null>(null, { ownedWrite: true });
let whyTimer: ReturnType<typeof setTimeout> | undefined;
const sayRenameWhy = (why: string | null) => {
  clearTimeout(whyTimer);
  setRenameWhy(why);
  if (why) announce(why, { urgent: true });
  if (why) whyTimer = setTimeout(() => setRenameWhy(null), 10_000);
};
const taps = doubleTaps();
/** What the row being renamed holds so far, for a field drawn anew under it. */
let typedName: { id: string; value: string } | null = null;
/** Shift, Cmd, Ctrl or Alt held: a selection or a move, never a rename. */
const hasModKey = (e: MouseEvent | KeyboardEvent) => e.shiftKey || e.metaKey || e.ctrlKey || e.altKey;
/** A sweep of the ticks under way (`Threads`): no press on a row is a rename then. */
let sweepingNow = false;

/**
 * On a phone a tap on a row opens its thread at once, as anywhere else: never held back for a second tap. The list is
 * gone with that first tap, so a phone has no double-tap to rename (a swiped row's More, a held row's menu and the
 * thread's own title have Rename). A second tap made on top of the first all the same, out of habit, would press whatever
 * the thread drew there: its click is swallowed (`tapAgain`).
 */
let openedBy: { x: number; y: number; at: number } | null = null;
/** Whether a press let go is the second half of a double-tap whose first opened a thread on a phone. */
const tapAgain = (e: PointerEvent): boolean => {
  const o = openedBy;
  openedBy = null;
  return !!o && phone() && e.timeStamp >= o.at && e.timeStamp - o.at <= DOUBLE_TAP_MS && Math.hypot(e.clientX - o.x, e.clientY - o.y) <= DOUBLE_TAP_PX;
};

/** A thread's row in the column, by its id (a folded row too: it carries no thread id). */
const rowOf = (id: string) => document.querySelector<HTMLElement>(`.col li.trw[data-row-id="${CSS.escape(id)}"]`);
/** The height the row being renamed had at rest (`beginRename`): its row drawn anew mid-rename is held to it too. */
let heldRow: { id: string; height: string } | null = null;
/** The rename field drawn for a thread, wherever its row is drawn now. */
const fieldOf = (id: string) => document.querySelector<HTMLInputElement>(`.col li.trw[data-row-id="${CSS.escape(id)}"][data-editing] > input.row-rn`);

/**
 * Opens the rename of a row: drawn now, and the caret put in it within the press or tap itself (a phone shows its
 * keyboard only for a focus a tap made). Found in the column, not in the row pressed: a click that opened a thread
 * may have drawn the rows anew under the double-click. A rename open on another row is saved first (as leaving its
 * field would), never dropped.
 */
function beginRename(id: string): void {
  const other = untrack(editingId);
  if (other && other !== id) fieldOf(other)?.blur();
  if (other && other !== id && untrack(editingId) === other) setEditingId(null);
  typedName = null;
  firstPress = null;
  closeSwiped();
  sayRenameWhy(null);
  // A name wrapped to two lines keeps its row's height while its one-line field is open: the rows under it stay put.
  const height = holdRestHeight(rowOf(id), true);
  heldRow = height ? { id, height } : null;
  setEditingId(id);
  flush();
  const input = fieldOf(id);
  if (input) focusRename(input);
  // No field drawn (its thread gone between the presses): the rename is over once the list has settled.
  else endWhenGone(id);
}

/**
 * Which row a press is a rename of, if any: a thread's row in the column, pressed on its words (not its actions), not
 * swiped, not mid-sweep, not being renamed already.
 */
function rowPressed(e: Event): string | null {
  const t = e.target as Element | null;
  const li = t?.closest?.<HTMLElement>(".col li.trw[data-row-id]");
  if (!li || !t?.closest?.(".row") || t.closest(".ra") || li.dataset.sw || li.dataset.editing || sweepingNow) return null;
  return li.dataset.rowId ?? null;
}

/**
 * The click the second press or tap of a rename makes, wherever it lands (a row moved under it, the draft row), is
 * swallowed: the one that comes with that press's release, never the next press's, a key's or a script's
 * (`trailingClick`).
 */
const trailing = trailingClick();
const swallowNextClick = () => trailing.expect(performance.now());
if (typeof window !== "undefined") {
  window.addEventListener("pointerdown", () => trailing.pointerDown(), true);
  window.addEventListener("mousedown", () => trailing.mouseDown(), true);
  window.addEventListener("mouseup", () => trailing.mouseUp(performance.now()), true);
  window.addEventListener(
    "click",
    (e) => {
      if (!trailing.click(e.detail)) return;
      e.stopPropagation();
      e.preventDefault();
    },
    true,
  );
}

/**
 * A double-click or a double-tap renames the row its first press or tap was on. The first opens the thread, and that
 * can move the list under the pointer (a draft row shown, a selection cleared, the rows drawn anew), so the second is
 * told by where and when it lands, never by the row under it then: a second press within `DOUBLE_CLICK_MS` and
 * `DOUBLE_CLICK_PX` of the first renames the first's row, and the click it makes is swallowed. A mouse renames on its
 * second press (a click pressed on one row and let go on another is no click and no dblclick at all); a finger or a
 * pen on its second tap's release. Times are the events' own `timeStamp`, never when a busy page got to them.
 */
const DOUBLE_CLICK_MS = 600;
const DOUBLE_CLICK_PX = 4;
let firstPress: { id: string; x: number; y: number; at: number } | null = null;
/** When a double-click's second press last decided (a rename or none): its dblclick is not one more. */
let decidedAt = -Infinity;
/**
 * A touch's double-tap is the pointer path's alone, so a dblclick a browser makes of two taps is never a rename. iOS
 * makes one of two quick taps (one row then another, or one row twice a row apart) on a phone with its drawer up and on
 * an iPad alike: at the second tap's point it sends a press with `detail` 2 that no pointer made (no `pointerdown`, so
 * no mouse is down), then its click and its dblclick, all in one task and each stamped when the page gets to it, however
 * long after the taps. `tapPressed` marks that press until the task is over, and its dblclick is dropped. `fingerUpAt`,
 * when a finger or a pen was last let go, is the backstop for a browser that sends the dblclick without the press: one
 * within `DOUBLE_CLICK_MS` after it is dropped too.
 */
let tapPressed = false;
let fingerUpAt = -Infinity;
let down: { pointer: number; type: string; x: number; y: number; moved: boolean } | null = null;
if (typeof document !== "undefined") {
  const opts = { capture: true } as const;
  window.addEventListener(
    "mousedown",
    (e) => {
      if (e.detail >= 2 && down?.type !== "mouse") {
        tapPressed = true;
        setTimeout(() => (tapPressed = false), 0);
      }
      if (e.button !== 0 || down?.type !== "mouse") return;
      if (hasModKey(e)) return void (firstPress = null);
      const id = rowPressed(e);
      if (e.detail <= 1) {
        firstPress = id ? { id, x: e.clientX, y: e.clientY, at: e.timeStamp } : null;
        return;
      }
      if (e.detail !== 2) return;
      const first = firstPress;
      firstPress = null;
      decidedAt = e.timeStamp;
      // A press that began a drag on the pointer (a row put in order, a reference carried) and the next: no double press.
      if (first && pointerDragEndedAt() >= first.at) return;
      const same = !!first && e.timeStamp - first.at <= DOUBLE_CLICK_MS && e.timeStamp >= first.at && Math.hypot(e.clientX - first.x, e.clientY - first.y) <= DOUBLE_CLICK_PX;
      // Where the first press was, in time: its row, whatever is under the pointer now. Otherwise only a row that was
      // the first press's too (or there was none), never a neighbour the list moved in.
      const target = same && (e.target as Element | null)?.closest?.(".col") ? first!.id : id && (!first || first.id === id) ? id : null;
      if (!target || untrack(editingId) === target || !taps.dblclick(target, e.timeStamp)) return;
      // Not the press's own focus, nor a word selected: the field takes the focus, and the click after it is no click.
      e.preventDefault();
      swallowNextClick();
      beginRename(target);
    },
    opts,
  );
  // The browser's dblclick: after a rename the second press began it is nothing more; after a press no pointer made, or
  // within `DOUBLE_CLICK_MS` after a finger or a pen let go, it is the taps' own, made up by the browser; alone (a
  // dblclick sent with no presses, as assistive tools do), it renames the row it is on.
  window.addEventListener(
    "dblclick",
    (e) => {
      if (untrack(editingId) !== null || hasModKey(e)) return;
      if (e.timeStamp >= decidedAt && e.timeStamp - decidedAt <= DOUBLE_CLICK_MS) return;
      if (tapPressed || (e.timeStamp >= fingerUpAt && e.timeStamp - fingerUpAt <= DOUBLE_CLICK_MS)) return;
      const id = rowPressed(e);
      if (!id || !taps.dblclick(id, e.timeStamp)) return;
      e.preventDefault();
      beginRename(id);
    },
    opts,
  );
  window.addEventListener(
    "pointerdown",
    (e) => {
      down = { pointer: e.pointerId, type: e.pointerType, x: e.clientX, y: e.clientY, moved: false };
    },
    opts,
  );
  window.addEventListener(
    "pointermove",
    (e) => {
      if (!down || down.pointer !== e.pointerId || down.moved || down.type === "mouse") return;
      if (Math.hypot(e.clientX - down.x, e.clientY - down.y) <= 10) return;
      // A swipe or a scroll: no tap.
      down.moved = true;
      taps.reset();
    },
    opts,
  );
  window.addEventListener(
    "pointerup",
    (e) => {
      if (e.pointerType !== "mouse") fingerUpAt = e.timeStamp;
      const d = down;
      if (!d || d.pointer !== e.pointerId) return;
      down = null;
      if (!d.moved && tapAgain(e)) return swallowNextClick();
      if (d.type === "mouse") return;
      // The release of a row dragged on the pointer (heard here before the drag's own): no tap. Nor is any a rename's on
      // a phone, where the first tap opened the thread over the list.
      if (pointerDragging() || phone()) return taps.reset();
      const inCol = !!(e.target as Element | null)?.closest?.(".col");
      if (d.moved || !inCol || hasModKey(e) || Math.hypot(e.clientX - d.x, e.clientY - d.y) > DOUBLE_TAP_PX) {
        return taps.reset();
      }
      const first = taps.second({ key: rowPressed(e), pointer: e.pointerType, x: e.clientX, y: e.clientY, at: e.timeStamp });
      if (first && untrack(editingId) !== first.key) {
        swallowNextClick();
        beginRename(first.key);
      }
    },
    opts,
  );
  window.addEventListener(
    "pointercancel",
    (e) => {
      if (down?.pointer !== e.pointerId) return;
      down = null;
      // Taken back by the browser (a scroll, a long-press callout): no tap at all.
      taps.reset();
    },
    opts,
  );
}

/** How long a rename waits for its row to be drawn again before it is over (a busy page redraws in ~0.5s). */
const REDRAW_WAIT_MS = 1500;
function endWhenGone(id: string): void {
  const until = performance.now() + REDRAW_WAIT_MS;
  const look = () => {
    if (untrack(editingId) !== id || fieldOf(id)) return;
    if (performance.now() < until) return void setTimeout(look, 100);
    setEditingId(null);
    typedName = null;
  };
  setTimeout(look, 0);
}

/** A row's rename field, in the row's place: its name selected, Enter or leaving it saves, Escape keeps the name. */
function RowRename(props: { id: string; title: string; label: string; placeholder: string; onEnd: (how: RenameEnd) => void }): JSX.Element {
  const first = untrack(() => props.title);
  // Drawn anew mid-rename: what was typed so far, with the caret at its end.
  const kept = typedName?.id === props.id ? typedName.value : null;
  let unbind: (() => void) | undefined;
  onCleanup(() => {
    unbind?.();
    // Gone from the list while open (settled elsewhere, another project): no row is left editing. Only once the list
    // has settled, though: a row drawn anew (a thread opened under it) draws its field again, a busy page a while
    // later, and that rename goes on with what was typed (`typedName`).
    endWhenGone(props.id);
  });
  return (
    <input
      class="row-rn"
      type="text"
      value={kept ?? first}
      placeholder={props.placeholder}
      aria-label={props.label}
      autocomplete="off"
      enterkeyhint="done"
      onInput={(e) => (typedName = { id: props.id, value: e.currentTarget.value })}
      ref={(el: HTMLInputElement) => {
        unbind = bindRename(el, () => first, (how) => props.onEnd(how));
        // Drawn by a row that was not the one pressed (drawn anew meanwhile): the caret comes here all the same.
        queueMicrotask(() => {
          if (!el.isConnected || document.activeElement === el) return;
          focusRename(el);
          if (kept !== null) el.setSelectionRange(el.value.length, el.value.length);
        });
      }}
    />
  );
}

/** A thread's row in the column, with its actions on hover: snooze, settle (or, settled, restore). Dragging the tick sweeps to settle many; Shift+click selects or settles/snoozes a range. */
function ThreadRow(props: {
  id: string;
  project: string | null;
  row: Row;
  mark?: Mark;
  wake?: number | null;
  settled?: boolean;
  /** In the Working fold: a turn of it runs now, and it is not pinned. */
  working?: boolean;
  /** In the Waiting fold: it waits in the background on a thread, a tool or a task, and it is not pinned. */
  waiting?: boolean;
  /** The sweep of its list (sweep.ts): its tick drawn by a mouse, or the row held by a finger, settles many. */
  sweep?: Sweep;
  selected?: boolean;
  /** A finger picked threads (a hold): a tap on the row picks or unpicks it at once, never opens it. */
  toggles?: boolean;
  snoozeTargets?: string[];
  onRowClick?: (e: MouseEvent) => void;
  onSettleClick?: (e: MouseEvent) => void;
  /** Select in the row's sheet: picks it into its list's selection (a finger's way into the bulk bar). */
  onSelect?: () => void;
  onSnoozePointerDown?: (e: PointerEvent) => void;
  onSnoozeDone?: () => void;
  /** Where it sits in a windowed list. */
  at?: RowAt;
  /** A thread the member may put in order among its list's: the drag carries that too. */
  orderable?: boolean;
  /** Pinned: at the top of its list, put in order among the pinned only. */
  pinned?: boolean;
  /** The last pinned row with unpinned ones under it: a rule under it parts the two. */
  pinEnd?: boolean;
  /** Where a discussion being put in order would land: before or after this row. */
  slot?: "before" | "after" | null;
  /** Its list's order on the pointer, for a drag with no drag of the browser's own under it (iPadOS). */
  pointerOrder?: () => PointerReorder | null;
  /** How much of it the member has read: the name's weight says it (never a dot). */
  reading?: Reading;
}): JSX.Element {
  const name = () => threadTitle(props.row.title);
  const editing = () => editingId() === props.id;
  /** Its leading actions (a row swiped right): what they act on, and how it reads now. */
  const lead = () => ({
    thread: props.id,
    name: name(),
    pinned: props.pinned,
    unread: props.reading ? props.reading === "new" || props.reading === "running-new" : undefined,
    row: props.row,
  });
  /** A sweep is under way in its list, read at once: the row is not dragged (a finger's long press on iPad and Android
   *  would start a drag), nor swiped, nor opened by a tap. */
  const sweeping = () => !!props.sweep?.active();
  // Where the press began: dragstart's target is the li itself, so the row's actions are told apart here.
  let fromActions = false;
  let li: HTMLLIElement | undefined;
  // However its rename ends (saved, left, let go of for another row's): the height `beginRename` held is let go.
  createEffect(editing, (on) => {
    if (!on) holdRestHeight(li, false);
  });
  const startRename = () => beginRename(props.id);
  const endRename = (how: RenameEnd) => {
    if (untrack(editingId) === props.id) setEditingId(null);
    if (how.title) void sendRename(props.id, how.title).then((why) => why && sayRenameWhy(why));
    if (how.focus) {
      flush();
      giveFocusBack(li?.querySelector<HTMLElement>(":scope>.row"));
    }
  };
  return (
    <li
      class={{ trw: true, drg: dragging() === props.id || orderingThread() === props.id, swept: !!props.sweep?.swept().has(props.id), dpb: props.slot === "before", dpa: props.slot === "after", "pin-end": !!props.pinEnd }}
      data-selected={props.selected ? "true" : undefined}
      data-sweep={props.sweep && !props.settled ? props.sweep.key : undefined}
      data-editing={editing() ? "true" : undefined}
      data-row-id={props.id}
      data-reading={props.reading}
      aria-posinset={props.at?.pos()}
      aria-setsize={props.at?.size()}
      // Only the main list's rows: its sweep and its order never reach a folded row (Working, Waiting, Snoozed, Settled).
      data-thread-id={props.settled || props.wake || props.working || props.waiting ? undefined : props.id}
      // Selecting words in the rename field is never a drag of the row.
      // Never draggable while its list sweeps: WebKit's drag lift would take the finger (#20442 Review 2 Minor 6).
      draggable={editing() || !!props.sweep?.state() ? "false" : "true"}
      ref={(el: HTMLLIElement) => {
        li = el;
        if (heldRow?.id === props.id && untrack(editing)) el.style.minHeight = heldRow.height;
        // Captured natively: the tick and Snooze stop their own pointerdown from bubbling to the row.
        el.addEventListener("pointerdown", (e) => (fromActions = !!(e.target as Element | null)?.closest?.(".ra, .sw-lead")), true);
        swipeable(el, {
          off: () => !!props.sweep?.active() || editing(),
          full: () => (props.settled ? restore(props.id) : settleSaid(props.id)),
          // Swiped right: Pin (where its list keeps pins) and Unread or Read; a long swipe takes the first.
          fullLead: () => (props.settled ? undefined : swipeLeadFull(lead())),
        });
        // iPadOS: a press dragged with no drag of the browser's own (a trackpad's, a held finger's) puts the thread in
        // order among its list's, and carries it as a reference off the list. Never from its actions (a swiped row's
        // Settle pill sweeps, #20442), while it is renamed or mid-sweep; a folded row (Working, Waiting, Snoozed, Settled) only
        // as a reference.
        pointerRefDrag(el, {
          ref: () => ({ kind: "thread", id: props.id, title: name() }),
          off: (e) => editing() || !!props.sweep?.active() || !!(e.target as Element | null)?.closest?.(".ra, .sw-lead, input"),
          reorder: () => (props.orderable && !props.settled && !props.wake && !props.working && !props.waiting ? (props.pointerOrder?.() ?? null) : null),
        });
        // A double-click or a double-tap is told at the window (`firstPress`, `taps`): the row only takes F2.
        el.addEventListener("keydown", (e) => {
          if (e.key !== "F2" || editing() || hasModKey(e) || !(e.target as Element | null)?.matches?.(".row")) return;
          e.preventDefault();
          startRename();
        });
        // A press anywhere else in the row while it is renamed keeps the caret in the field.
        el.addEventListener("mousedown", (e) => {
          if (editing() && !(e.target as Element | null)?.closest?.("input.row-rn")) e.preventDefault();
        });
      }}
      onDragStart={(e) => {
        // From the row's own actions (the tick sweeps, Snooze opens), mid-sweep in any list, or from a swiped row (its
        // pill may be held: WebKit's drag lift would take the finger, #20442 Review 2 Minor 6), a drag is not the row's to
        // start, and nothing of one is set (no reference, no `data-dragging`, no `dragging`).
        if (sweeping() || fromActions || sweepActive() || li?.dataset.sw) {
          e.preventDefault();
          return;
        }
        // The same drag is a reference too: dropped on a project, Home or a composer it is attached (a chip where it
        // falls), never moved.
        putRef(e, { kind: "thread", id: props.id, title: name() });
        if (e.dataTransfer) e.dataTransfer.effectAllowed = "all";
        document.documentElement.dataset.dragging = "ref";
        // A settled thread is only a reference: it is settled already.
        if (props.settled) return;
        e.dataTransfer?.setData(DRAG_TYPE, props.id);
        if (props.orderable && !props.wake && !props.working && !props.waiting) {
          e.dataTransfer?.setData(THREAD_ORDER_DRAG, props.id);
          setOrderingThread(props.id);
        }
        setDragging(props.id);
      }}
      onDragEnd={() => {
        delete document.documentElement.dataset.dragging;
        clearOwnDrag();
        setDragging(null);
        setOrderingThread(null);
      }}
    >
      <Show
        when={!editing()}
        fallback={<RowRename id={props.id} title={str(props.row.title)} label={props.project ? t("shell.rename.discussion") : t("shell.rename.thread")} placeholder={props.project ? t("common.untitledDiscussion") : t("common.untitledThread")} onEnd={endRename} />}
      >
      <SideRow
        name={name()}
        // A turn running shows its mark where the time would be; the name's weight (`data-reading`) says what is unread.
        mark={props.mark ?? null}
        // The running mark says ", running" itself (an updating one what it does): the reading adds only what is new.
        said={props.reading ? readingSaid(props.reading, props.mark === "running" || props.mark === "updating") : undefined}
        // Words or attachments left unsent in a thread not on screen.
        draft={current() !== props.id && hasDraft(props.id)}
        pinned={props.pinned && !props.settled}
        // When it last took a turn, in full: the row's tooltip, and said after its name. A snoozed row says when it wakes.
        when={props.wake ? undefined : lastTurnTitle(lastTurnAt(props.row)) || undefined}
        current={current() === props.id}
        shortcuts={props.orderable && !props.settled && !props.wake && !props.working && !props.waiting ? "Alt+ArrowUp Alt+ArrowDown F2" : "F2"}
        onClick={(e) => {
          // ⌘⇧Click (Ctrl+Shift+Click): the thread in its own window (Wave N3), before ⌘-click picks it or Shift a range;
          // every row of every list comes through here first.
          if (takePopoutClick(e, () => threadPopoutTarget(props.id, props.project, name()))) return;
          // On a phone the list goes as the thread opens: where this tap was, for one made on top of it (`tapAgain`).
          // Never a tap that picks: the list stays, and the next one picks too.
          openedBy = phone() && e.detail > 0 && !props.toggles && !hasModKey(e) && !sweeping() ? { x: e.clientX, y: e.clientY, at: e.timeStamp } : null;
          return props.onRowClick ? props.onRowClick(e) : openThread(props.id, props.project);
        }}
        onHover={() => warm(props.id)}
        onIntent={() => warmIntent(props.id)}
        onIntentEnd={() => cancelWarmIntent(props.id)}
      />
      </Show>
      <Show when={props.wake}>
        {(w) => <span class="wk num" aria-hidden="true">{wakeLabel(w(), now())}</span>}
      </Show>
      {/* When it last took a turn, short (in full on the row's tooltip). A snoozed row says when it wakes instead, and a
          running one shows its running mark there (or that its sandbox is being updated). */}
      <Show when={!props.wake && props.mark !== "running" && props.mark !== "updating" && lastTurnAt(props.row)}>
        {(at) => (
          <span class="tr-at num" aria-hidden="true">
            {shortAgo(at(), now())}
          </span>
        )}
      </Show>
      <Show when={props.pinEnd}>
        <span class="pin-rule" aria-hidden="true" />
      </Show>
      {/* Swiped right: Pin and Unread or Read (never on a settled row, nor while renamed). */}
      <Show when={!props.settled && !editing()}>
        <SwipeLead thread={props.id} name={name()} pinned={props.pinned} unread={lead().unread} row={props.row} />
      </Show>
      <ThreadActions
        id={props.id}
        project={props.project}
        name={name()}
        wake={props.wake}
        settled={props.settled}
        pinned={props.pinned}
        noAutoSettle={props.row.no_auto_settle === true}
        snoozeTargets={props.snoozeTargets}
        onSnoozePointerDown={(e) => props.onSnoozePointerDown?.(e)}
        onSnoozeDone={() => props.onSnoozeDone?.()}
        onSettlePointerDown={(e) => props.sweep?.startTick(props.id, e)}
        onSettleClick={props.onSettleClick ? (e) => props.onSettleClick!(e) : undefined}
        onRename={startRename}
        onSelect={props.onSelect}
      />
      {/* Under a sweep: the check that says this row goes with it (sidebar-ux.css). */}
      <Show when={props.sweep?.swept().has(props.id)}>
        <span class="swp-ck" aria-hidden="true">
          <Ic i="i-check" />
        </span>
      </Show>
    </li>
  );
}

/** The thread on screen, kept drawn in a windowed list wherever it is. */
const current = (): string | null => {
  const s = place().screen;
  return s.kind === "thread" ? s.id : null;
};

/** What a thread's reading says to a screen reader, after its name: the weight says it on screen. */
const READING_SAID = { read: null, running: "shell.side.said.running", "running-new": "shell.side.said.runningNew", new: "shell.side.said.new" } as const;
/** The same, beside the running mark, which says ", running" already. */
const READING_SAID_RUNNING = { read: null, running: null, "running-new": "shell.side.said.new", new: "shell.side.said.new" } as const;
const readingSaid = (reading: Reading, marked: boolean): string => {
  const key = (marked ? READING_SAID_RUNNING : READING_SAID)[reading];
  return key ? t(key) : "";
};

/** The thread is in front of the member: the screen's, and on a phone not under the drawer. */
const onScreen = (id: string): boolean => current() === id && !(phone() && drawer());

/**
 * The thread whose row a list keeps drawn for being on screen, in a closed fold or past "Show more" too. None while the
 * list shows under a swipe back: it is drawn as it lands, when that thread is no longer on screen (`swipePeek.ts`).
 */
const keptRow = (): string | null => (swipePeeking() ? null : current());

/**
 * The thread on screen is read as it goes: each line and each turn's end it shows is marked read on this device, and
 * the hub is told when it opens, when it is left and when the app goes to the background, for the member's other
 * devices.
 */
function useReadOnScreen(): void {
  const shown = () => {
    const id = current();
    return id && onScreen(id) ? id : null;
  };
  const row = useRow("thread", shown);
  createEffect(
    () => {
      const id = shown();
      const t = row();
      return id && t && str(t.id) === id ? { id, t } : null;
    },
    (v) => {
      visited(v?.id ?? null);
      if (v) readThread(v.id, v.t);
    },
  );
  const marksIn = useHubMarks();
  const inFront = createMemo(shown);
  const teller = readTeller();
  createEffect(
    () => [marksIn(), inFront()] as const,
    ([known, id]) => teller.front(known, id),
  );
  const away = () => teller.away(document.visibilityState === "hidden");
  document.addEventListener("visibilitychange", away);
  onCleanup(() => document.removeEventListener("visibilitychange", away));
}

/** A working, waiting, snoozed or settled thread's row: its row is watched only while it is drawn. */
function HeldRow(props: {
  id: string;
  project: string | null;
  wake?: number | null;
  settled?: boolean;
  working?: boolean;
  waiting?: boolean;
  mark?: (row: Row) => Mark;
  at?: RowAt;
  reading: (id: string, row: Row) => Reading;
  /** Its fold's sweep (Working, Waiting, Snoozed), its pick and the tap that picks. */
  sweep?: Sweep;
  selected?: boolean;
  toggles?: boolean;
  onRowClick?: (e: MouseEvent) => void;
  onSelect?: () => void;
}): JSX.Element {
  const t = useRow("thread", () => props.id);
  return (
    <Show when={t()} fallback={props.at ? <PendingRow at={props.at} /> : null}>
      {(row) => (
        <ThreadRow
          id={props.id}
          project={props.project}
          row={row()}
          mark={props.mark?.(row())}
          wake={props.wake ?? null}
          settled={props.settled}
          working={props.working}
          waiting={props.waiting}
          pinned={row().pinned === true}
          at={props.at}
          reading={props.reading(props.id, row())}
          sweep={props.sweep}
          selected={props.selected}
          toggles={props.toggles}
          onRowClick={props.onRowClick}
          onSelect={props.onSelect}
          onSettleClick={
            props.sweep
              ? (e) => {
                  if (props.sweep!.takeClick()) return;
                  e.stopPropagation();
                  settleSaid(props.id, str(row().title) || undefined);
                }
              : undefined
          }
        />
      )}
    </Show>
  );
}

/** Each fold's outline mark, on the column's start edge before its name: by its id, as its name is in the app's language. */
const FOLD_ICONS = { working: "i-ring", waiting: "i-pause", snoozed: "i-clock", settled: "i-check" } as const;
type FoldId = keyof typeof FOLD_ICONS;

/**
 * A fold's head, the whole width of the column: its mark on the start edge, its name, then its count and the chevron
 * on the end edge. Open, its rows hang under it on a hairline rail (`.tfl-body`), their words on its name's.
 */
function FoldHead(props: { id: FoldId; name: string; count: number; open: boolean; controls?: string; onClick: () => void }): JSX.Element {
  return (
    <button type="button" class="fh" aria-expanded={props.open ? "true" : "false"} aria-controls={props.controls} onClick={() => props.onClick()}>
      <Ic i={FOLD_ICONS[props.id]} class="ic s fh-ic" />
      <span class="fh-lbl">{props.name}</span>
      <Show when={props.count > 0}>
        <span class="rc num">{props.count}</span>
      </Show>
      <Ic i="i-chev" class="ic s chv" />
    </button>
  );
}

/**
 * How tall a row of the column's stands, its name on one line: a mouse's, or a finger's (sidebar-ux.css; the phone's). What
 * a list keeps for a row not read yet: said short, all under it would hop down by the difference, for every row, as they
 * are read (a fold opening in step with what is under it shows it most, kit/motion.ts).
 */
const rowTall = (): number => (phone() || (typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches) ? 44 : 32);

/**
 * A folded group under the list (Working, Waiting, Snoozed, Settled): its count, open on a tap; drawn a window at a time,
 * and only while it counts some. `page`: on a working set the fold's rows are read a page at a time from the hub
 * (Settled): its first page as its list is shown, which says how many there are, then "Load more".
 * `peek`: the thread on screen (`keptRow`). While the fold is closed and holds it, its row alone stays drawn under the
 * head, so the list always shows where the member is; the rest stay folded.
 */
function Fold(props: { id: FoldId; name: string; count: number; keys: string[]; peek?: string | null; page?: PageHandle; held?: (id: string) => boolean; scope?: string | null; children: (key: string, at: RowAt) => JSX.Element }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const id = `fold-${props.id}`;
  const paged = () => !!props.page?.active();
  const pageState = () => props.page?.state();
  const more = useMoreKept(() => props.page, { scope: () => props.scope, has: (id) => props.keys.includes(id) });
  // How many the hub holds, once a page said, kept current as rows leave and come on the device (a row restored from
  // Settled goes from the count at once and stays gone, the fold drawn anew or not: `foldCount`); never fewer than the
  // device holds. `held`: the rows the device's copy holds for this list (`groups().picked`), read with its rows.
  const count = createMemo(() => (paged() ? foldCount(pageState(), props.keys, props.held ?? (() => false)) : props.count));
  // Drawn only while it counts some: never an empty head while its first page is read, gone under the press that opens
  // it. Emptied, it goes, but never from under the keyboard: while its head has the focus it stays, and goes once the
  // focus leaves. `none`: the hub said none (its first page read), or every row it said has left since and it has no
  // more to read; a row settled since the hub said none counts, so the fold empties anew as that one leaves.
  const [focused, setFocused] = createSignal(false);
  let section: HTMLElement | undefined;
  const none = () => {
    const s = pageState();
    if (!paged() || !s?.started || s.loading || s.error !== null || s.total === null) return false;
    return count() === 0 && (s.total === 0 || !s.hasMore);
  };
  const shown = () => count() > 0 || focused();
  // Opened: its first page, if nothing asked for it yet; opened again after a read failed, read again.
  const openFold = () => {
    setOpen(true);
    if (paged() && (!pageState()?.started || pageState()?.error !== null)) props.page!.more();
  };
  // A fold the member opened that a none closed before it drew a row opens again as rows come to it (`foldOpen.ts`).
  const opening = foldOpening();
  createEffect(
    () => props.scope,
    () => {
      opening.scoped();
      if (!untrack(open)) return;
      if (untrack(() => props.keys.length) > 0) opening.drew();
    },
  );
  // Left open as the column moves to another project's list: that list's first page is read too, as if opened there. And
  // left open before the hub's first welcome, when nothing is paged yet (`paged`): read once it is. `first`, not `more`:
  // a list read already is asked nothing, now or after a reconnect.
  createEffect(
    () => (open() && paged() ? `1:${props.scope ?? ""}` : null),
    (on) => {
      if (on !== null) props.page?.first();
    },
  );
  createEffect(
    () => open() && props.keys.length > 0,
    (drew) => {
      if (drew) opening.drew();
    },
  );
  // Emptied, paged or not: the focus went with the row that held it (its own Restore), and not every engine says so
  // (`focusout`).
  createEffect(
    () => count() === 0,
    (empty) => {
      if (empty && focused() && !(section?.isConnected && section.contains(document.activeElement))) setFocused(false);
    },
  );
  // By the list too: one with none after another with none is closed as well.
  createEffect(
    () => (none() ? `1:${props.scope ?? ""}` : null),
    (n) => {
      if (n !== null && opening.none(untrack(open), props.count)) setOpen(false);
    },
  );
  createEffect(
    () => props.count > 0,
    (rows) => {
      if (rows && opening.rows()) openFold();
    },
  );
  const peeked = createMemo(() => (!open() && props.peek && props.keys.includes(props.peek) ? [props.peek] : []), { equals: (a, b) => a[0] === b[0] });
  const toggle = () => {
    const next = !open();
    opening.toggled(next);
    if (next) openFold();
    else setOpen(false);
  };
  return (
    <Show when={shown()}>
      <section
        class="tfl"
        aria-label={props.name}
        data-fold={props.id}
        ref={(el: HTMLElement) => {
          section = el;
        }}
        aria-busy={open() && pageState()?.loading ? "true" : undefined}
        onFocusIn={() => setFocused(true)}
        onFocusOut={(e: FocusEvent) => {
          const to = e.relatedTarget as Node | null;
          if (!to || !(e.currentTarget as HTMLElement).contains(to)) setFocused(false);
        }}
      >
        <h3 class="cl">
          <FoldHead id={props.id} name={props.name} count={count()} open={open()} controls={id} onClick={toggle} />
        </h3>
        <For each={peeked()}>
          {(key) => (
            <div class="tfl-body tfl-peek">
              <ul>{props.children(key, { pos: () => props.keys.indexOf(key) + 1, size: () => props.keys.length, height: rowTall })}</ul>
            </div>
          )}
        </For>
        <Show when={open()}>
          <div class="tfl-body">
            <Windowed id={id} keys={props.keys} rowHeight={rowTall()} pin={current()}>
              {(key, at) => props.children(key, at)}
            </Windowed>
            <Show when={paged() && pageState()?.loading && props.keys.length === 0}>
              <p class="pgw">{t("common.loading")}</p>
            </Show>
            <Show when={more.shown()}>
              <ul>
                <li>
                  <MoreRow name={pageWords(more.label()).name} meta={pageWords(more.label()).meta} icon="i-arrow-d" onClick={() => more.more()} />
                </li>
              </ul>
            </Show>
          </div>
        </Show>
      </section>
    </Show>
  );
}

// ------------------------------------------------------------ the two halves (S8) and what General hides (S9)
//
// A project's list has two halves, "Outcomes" (with its own Settled fold) and "Discussions" (with Working, Waiting,
// Snoozed and Settled, which travel and fold with it). Each folds from its head and moves by its grip; the order and the folds are
// the member's, one layout in every project, saved for good by `member.set_ui_prefs` (`sidebar_order`,
// `sidebar_collapsed`). Home has one section, "Threads", and a project with no outcome to show has one: it folds (as
// the Discussions half) and has no grip. The three switches of Settings, General hide one "Settled" fold each; its
// Sidebar sections show or hide the Working, Waiting and Snoozed folds.

/** A patch drawn ahead of the hub's answer, taken back if it is refused; gone once the member's row says it. */
const [drawnAhead, setDrawnAhead] = createSignal<MemberUiPrefsPatch | null>(null, { ownedWrite: true });
let prefsInFlight = 0;

/** The member's own layout of the sidebar, what their three switches hide, and which folds their Sidebar sections show. */
function useSidebarPrefs() {
  // The member's own row, never the first of the workspace's: every member's row syncs (P2-5).
  const mine = useRow("member", () => status()?.member ?? null);
  const me = () => mine() ?? null;
  const prefs = createMemo(() => {
    const base = resolveMemberUiPrefs(me());
    const ahead = drawnAhead();
    return ahead ? mergeMemberUiPrefs(base, ahead) : base;
  });
  // What the switches hide, from the same preferences: a change drawn ahead hides or shows its fold at once.
  const hidden = createMemo<HiddenSettled>(() => hiddenSettled(me(), prefs()));
  const sections = createMemo<SidebarSections>(() => sidebarSections(me(), prefs()));
  // The row came back with what was sent: nothing is drawn ahead any more.
  createEffect(me, () => {
    if (prefsInFlight === 0 && untrack(drawnAhead)) setDrawnAhead(null);
  });
  return { prefs, hidden, sections };
}

/** Saves a change of the layout for every device of the member's: drawn at once, taken back if the hub refuses it. */
function saveSidebarPrefs(patch: MemberUiPrefsPatch): void {
  const was = untrack(drawnAhead);
  setDrawnAhead({
    ...(was ?? {}),
    ...patch,
    ...(patch.sidebar_collapsed || was?.sidebar_collapsed ? { sidebar_collapsed: { ...(was?.sidebar_collapsed ?? {}), ...(patch.sidebar_collapsed ?? {}) } } : {}),
  });
  let sent: ReturnType<ReturnType<typeof the>["setMemberUiPrefs"]>;
  try {
    sent = the().setMemberUiPrefs(patch);
  } catch {
    return void setDrawnAhead(was);
  }
  prefsInFlight++;
  void sent.answer.then(
    (a) => {
      prefsInFlight--;
      if (a.ok) return;
      // Refused: the layout goes back to what the hub keeps, and the member is told.
      setDrawnAhead(null);
      toast({ text: t("common.notSaved"), tone: "fault" });
    },
    () => {
      prefsInFlight--;
      setDrawnAhead(null);
    },
  );
}

/** How far a pointer goes on a half's grip before the press becomes a drag: a click or a shaky tap never lifts it. */
const DRAG_START_PX = 4;

/** What a half's head is given by the column: its fold, whether it shows alone, and its grip. */
interface HalfCtl {
  folded: () => boolean;
  /** Only the head: folded, or a head is lifted to move. */
  alone: () => boolean;
  /** The grip shows: there are two halves. */
  grip: () => boolean;
  lifted: () => boolean;
  /** While lifted by a drag: how far the head is drawn from its place, following the pointer (px). */
  dy: () => number;
  /** On the other head while one is dragged past halfway: how far it is drawn into the place the dragged one left. */
  shift: () => number;
  /** On the other head while one is dragged: where the dragged one lands if let go, above it or below it. */
  drop: () => "before" | "after" | null;
  /** The moment a drag's new order is drawn: both heads take their new places at once, with no slide back. */
  put: () => boolean;
  fold: () => void;
  onGripKey: (e: KeyboardEvent) => void;
  onGripDown: (e: PointerEvent) => void;
}

/**
 * A half's head: its name, its count and a chevron after them, one press that folds it; then the grip "Move {name}"
 * and its own tools. The tools end the row, so they stay flush right: on the desktop the grip takes no room until
 * hover or keyboard focus opens it (24px) to their left; on the phone it is always there, a 44px target.
 */
function HalfHead(props: { half: Half; name?: string; home?: boolean; /** What Less does, said after it. */ fewer: string; count: number; ctl: HalfCtl; controls: string; lead?: JSX.Element; tools?: JSX.Element; less?: (() => void) | null }): JSX.Element {
  const name = () => props.name ?? halfName(props.half);
  return (
    <div
      class={{ "cl-h": true, hh: true, lift: props.ctl.lifted(), "hh-sh": props.ctl.shift() !== 0, "hh-put": props.ctl.put(), dpb: props.ctl.drop() === "before", dpa: props.ctl.drop() === "after" }}
      data-half={props.half}
      style={props.ctl.lifted() ? { "--hh-dy": `${props.ctl.dy()}px` } : props.ctl.shift() !== 0 ? { "--hh-sib-dy": `${props.ctl.shift()}px` } : undefined}
    >
      <div class="cl-hl">
        <h3 class="cl">
          <button type="button" class="hf" aria-expanded={props.ctl.folded() ? "false" : "true"} aria-controls={props.ctl.alone() ? undefined : props.controls} onClick={() => props.ctl.fold()}>
            <Ic i={props.half === "outcomes" ? "h-outcome" : props.home ? "i-bubble" : "h-hive"} class="ic nvi" />
            <span class="one">{name()}</span>
            <Show when={props.count > 0}>
              <span class="cl-count num">{props.count}</span>
            </Show>
            <Ic i="i-chev" class="ic s chv" />
          </button>
        </h3>
        {props.lead}
      </div>
      <span class="hh-e">
        {/* The list drawn in full: a way back to its first rows from its head, so a long list needs no scroll to its
            end to fold. Not drawn otherwise, so the head at rest is as it always was. */}
        <Show when={props.less && !props.ctl.alone()}>
          <button type="button" class="hh-less" data-more-toggle="collapse" onClick={(e) => lessThenFocus((e.currentTarget as HTMLElement).closest("section"), () => props.less?.())}>
            <Ic i="i-up" class="ic s" />
            <span>{t("common.less")}</span>
            <span class="sr">{props.fewer}</span>
          </button>
        </Show>
        <Show when={props.ctl.grip()}>
          <button
            type="button"
            class="hgr"
            data-half-grip={props.half}
            aria-label={t("shell.side.move", { name: name() })}
            title={t("shell.side.move", { name: name() })}
            aria-keyshortcuts="ArrowUp ArrowDown"
            aria-pressed={props.ctl.lifted() ? "true" : undefined}
            onKeyDown={(e: KeyboardEvent) => props.ctl.onGripKey(e)}
            onPointerDown={(e: PointerEvent) => props.ctl.onGripDown(e)}
          >
            <Ic i="i-grip" class="ic s" />
          </button>
        </Show>
        {props.tools}
      </span>
    </div>
  );
}

/** The folds shown when no switch was turned: Working and Snoozed, not Waiting. */
const DEFAULT_SECTIONS: SidebarSections = { working: true, waiting: false, hideSnoozed: false };

/** A half that is always open and never moves: for a list drawn on its own. */
const OPEN_HALF: HalfCtl = { folded: () => false, alone: () => false, grip: () => false, lifted: () => false, dy: () => 0, shift: () => 0, drop: () => null, put: () => false, fold: () => {}, onGripKey: () => {}, onGripDown: () => {} };

/**
 * A project's discussions as a list: the threads in its Hive's role, the member's with Hive. The threads its outcomes'
 * work runs in are in the project's other roles, and open from their outcome's In progress instead. A project with no
 * Hive role lists the member's own threads in it.
 */
function useDiscussionSpec(project: () => string | null): () => ListSpec | null {
  const hiveOf = (p: string): ListSpec => ({ kind: "role", where: { "scope.project": p, project_role: "hive" } });
  const hive = useRows("role", () => {
    const p = project();
    return p ? hiveOf(p) : null;
  });
  return () => {
    const p = project();
    if (!p) return LISTS.threads();
    // Nothing until the Hive's role has been read: one list from the start, never every thread and then fewer.
    if (!hive().length && the().list(hiveOf(p)) === undefined) return null;
    const id = str(hive()[0]?.id);
    const all = LISTS.discussions(p);
    // With no Hive role read: the member's own threads, never every task.
    return { ...all, where: { ...all.where, ...(id ? { role: id } : { "origin.kind": "member" }) } };
  };
}

/** A project's helpers: threads another started to help with its work (in Hive's role too, when Hive started them). */
function useHelperIds(project: () => string | null): () => Set<string> {
  const ids = useList(() => {
    const p = project();
    return p ? { kind: "thread", where: { project: p, "parent.as": "helper" } } : null;
  });
  return createMemo(() => new Set(ids()));
}

/**
 * A row's mark in the list. A discussion's failed turn is said in the discussion itself, not with a heavy mark beside
 * every discussion it happened to: there, only what needs the member, what is stuck and what runs are marked.
 */
function discussionMark(row: Row, project: string | null, needs: Set<string>): Mark {
  const mark = threadMark(row, needs);
  return project && mark === "failed" ? null : mark;
}

const NO_SUMMARY: DraftSummary = { text: "", attachments: [], worded: false };

/**
 * A new thread (Home) or discussion (a project) begun and left unsent: at the top of the list while its composer is
 * not on screen, its first line, opening it again, and Discard. Gone once it is sent or emptied.
 */
function NewDraftRow(props: { project: string | null }): JSX.Element {
  const key = () => newDraftKey(props.project);
  // Its composer on screen, where `App.tsx` draws one with no thread: the place's new thread, and on a wide window Home
  // or a project's page (the setup guide over either too), each with its composer at the foot. A phone's project page
  // has none: its dock's New starts the discussion.
  const onScreen = () => {
    const p = place();
    if (p.project !== props.project) return false;
    const k = p.screen.kind;
    return k === "new" || (!phone() && (k === "none" || k === "onboarding" || k === "overview"));
  };
  const shown = () => !onScreen() && hasDraft(key());
  // Read only while the row is drawn: its composer on screen, a keystroke reads nothing here.
  const summary = createMemo(() => (shown() ? draftSummary(key(), props.project ? t("common.untitledDiscussion") : t("common.untitledThread")) : NO_SUMMARY));
  // The files it carries: a picture's or a file's outline mark before its words (and how many, beside words of its
  // own), their names on hover, and how many to a screen reader. Never an id.
  const files = createMemo(() => {
    const all = summary().attachments;
    if (!all.length) return { tip: "", said: "" };
    const images = all.every((a) => a.image);
    const n = all.length;
    const mixed = !images && all.some((a) => a.image);
    const said = n === 1 ? t(images ? "shell.side.said.oneImage" : "shell.side.said.oneFile") : mixed ? t("shell.side.said.attachments", { n: String(n) }) : t("shell.side.said.attached", { files: carriedLabel(all) });
    return { tip: all.map((a) => a.name || (a.image ? t("common.image") : t("common.attachment"))).join("\n"), said };
  });
  const lead = (): RowLead | null => {
    const all = summary().attachments;
    if (!all.length) return null;
    // Without words of its own, its words already say how many.
    return { icon: all.every((a) => a.image) ? "i-image" : "i-clip", count: summary().worded ? all.length : 1 };
  };
  return (
    <Show when={shown()}>
      <ul class="ndl">
        <li class="ndr">
          <SideRow name={summary().text} lead={lead()} tip={files().tip || undefined} said={files().said || undefined} draft onClick={() => go({ project: props.project, screen: { kind: "new" } })} />
          <span class="ndx">
            <button type="button" class="ib" aria-label={t("shell.side.discard")} title={t("shell.side.discard")} onClick={() => clearDraft(key())}>
              <Ic i="i-x" class="ic s" />
            </button>
          </span>
        </li>
      </ul>
    </Show>
  );
}

/**
 * A project's threads (its discussions), or the threads outside any project: in play, then Working (a turn runs now,
 * not pinned), Waiting (in the background on a thread, a tool or a task), Snoozed and Settled. Working shows unless
 * the member hid it, Waiting only once they turned it on, Snoozed unless they hid it (Settings, General).
 */
function Threads(props: { project: string | null; half?: HalfCtl; hidden?: () => HiddenSettled; sections?: () => SidebarSections }): JSX.Element {
  const m = useModel();
  const half = () => props.half ?? OPEN_HALF;
  const sections = (): SidebarSections => props.sections?.() ?? DEFAULT_SECTIONS;
  // The "Settled" fold the member hid in General (R17): a project's by Discussions, Home's by Threads. Display only.
  const settledHidden = () => !!props.hidden && settledFoldHidden(props.hidden(), props.project);
  const listId = props.project ? "half-discussions" : "half-threads";
  const spec = useDiscussionSpec(() => props.project);
  const away = useChatThreadIds();
  // At Home a contact's conversations are the Assistant's. In a project, Discussions are the member's with Hive:
  // the threads an outcome's work runs in (another role's, or a helper Hive started) open from their outcome's
  // In progress instead, and never show here.
  const helpers = useHelperIds(() => props.project);
  const groups = useThreadGroups(spec, () => (props.project ? helpers() : away()));
  // On a working set (Wave S3b) a project shown here reads its whole list of discussions from its first page: a project
  // away from the screen at the start came with its first few alone. Settled's first page is read with it, so its fold
  // is drawn only once it is known to hold some (`Fold`); hidden in General, nothing of it is read.
  const scope = () => (props.project ? { project: props.project } : { homeOnly: true });
  // Counted against the threads held here that the hub's `listed` bucket surely holds (a listed discussion, not settled):
  // those in play and those snoozed. In a project the hub lists only the member's own and the hub's open discussions
  // (`hubListsDiscussion`): one the list shows that another thread started, an import, a page or a channel's
  // conversation routed in is kept by the hub in `agent`, never `listed`, and is not counted. A lower bound: the count
  // never says less is left than is, and Load more never goes while a page may still add rows.
  const placeHeld = createMemo(() => {
    const g = groups();
    const listedByHub = (id: string) => !props.project || hubListsDiscussion(g.picked[id] ?? {});
    return g.active.filter(listedByHub).length + g.snoozed.filter((s) => listedByHub(s.key)).length;
  });
  const listedPage = usePage("threads", () => ({ ...scope(), bucket: "listed" as const }), { held: placeHeld });
  const settledPage = usePage("threads", () => (settledHidden() ? null : { ...scope(), bucket: "settled" as const }), { held: () => groups().settled.length });
  // Working threads fold away under the list, unless pinned: the list keeps what waits on the member. A working thread
  // that needs the member or is judged stuck stays (`splitWorking`), and so does one holding a draft while another is
  // on screen (its Draft mark shows), and the row being renamed where its rename began: one renamed in the list never
  // unmounts mid-rename, one renamed inside an open Working stays there. The thread on screen folds away like any
  // other: a send in it is what most often starts a turn.
  // Threads in play holding a draft, the one on screen aside: a string, so a keystroke that leaves it as it was
  // splits nothing again.
  const offscreenDrafted = createMemo(() => groups().active.filter((k) => k !== current() && hasDraft(k)).join("\u0001"));
  // Waiting (on in General): threads at rest that wait in the background fold away too, leaving what is ready for the
  // member. Beside what each row says (`GROUPED_BY`), a queued or running job whose end wakes it and a wake set for it
  // count: read only while Waiting is on, so a member who never turns it on holds no more subscriptions than before. Only
  // jobs still under way are read (one list each for queued and running), never every thread's ended ones.
  const queuedJobPicks = usePicks(() => (sections().waiting ? { kind: "job", where: { notify_on_end: true, state: "queued" } } : null), ["notify_thread", "thread"]);
  const runningJobPicks = usePicks(() => (sections().waiting ? { kind: "job", where: { notify_on_end: true, state: "running" } } : null), ["notify_thread", "thread"]);
  const waitingWakePicks = usePicks(() => (sections().waiting ? { kind: "wake", where: { state: "pending", "target.kind": "thread" } } : null), ["target.thread"]);
  const waitingJobs = createMemo(() => jobWaiters([...Object.values(queuedJobPicks().picked), ...Object.values(runningJobPicks().picked)]));
  const waitingWakes = createMemo(() => {
    const out = new Set<string>();
    for (const wake of Object.values(waitingWakePicks().picked)) {
      const thread = wake["target.thread"];
      if (typeof thread === "string") out.add(thread);
    }
    return out;
  });
  // The row being renamed never leaves for a fold mid-rename (`splitSidebarThreads`).
  const split = createMemo<SidebarSplit>((prev) => {
    const g = groups();
    const stay = new Set<string>(m.needsThread());
    const d = offscreenDrafted();
    if (d) for (const k of d.split("\u0001")) stay.add(k);
    return splitSidebarThreads(g.active, g.picked, sections(), stay, editingId(), prev, waitingJobs(), waitingWakes());
  });
  const keys = () => split().rest;
  const working = () => split().working;
  const waiting = () => split().waiting;
  const pinned = () => groups().pinned;
  const wakes = createMemo(() => new Map(groups().snoozed.map((s) => [s.key, s.until])));
  const readingOf = useThreadReading();
  // Under a swipe back a row reads as it lands too: a running one keeps its running weight.
  const reading = (id: string, row: Row): Reading => readingOf(id, row, onScreen(id) && !swipePeeking());
  const [all, setAll] = createSignal(false);
  // Threads holding a draft: a string, so a keystroke that leaves the set as it was redraws nothing.
  const drafted = createMemo(() => keys().filter((k) => hasDraft(k)).join("\u0001"));
  // Every pinned thread and the first few others; the thread on screen, and any thread with a draft, stay in the list
  // even when further down.
  // The row being renamed stays in the list too, however many come in above it (the list keeps it drawn while its field
  // holds the focus, `Windowed`).
  const shown = createMemo(() => visibleThreadKeys(keys(), pinned(), SHOWN, keptRow(), new Set([...drafted().split("\u0001"), editingId() ?? ""].filter(Boolean)), all()));
  // The first few rows are the likeliest to be opened next: warmed before a finger or a quick click could (`warmTop.ts`).
  useWarmTop(shown, current);
  const unpinnedCount = () => keys().length - splitPinned(keys(), pinned()).pinned.length;
  // Rows the last page read may land in Working, Waiting or Snoozed rather than this list: there, they are come too.
  const listedMore = useMoreKept(() => listedPage, { scope: () => props.project, has: (id) => id in groups().picked });
  // Threads folded behind "All N" that are unread weigh it as their own rows would. Watched only while some are
  // folded away, and kept apart from the groups' snapshot: a new line in a running thread regroups nothing.
  const hiddenPicks = usePicks(() => (!half().alone() && !all() && unpinnedCount() > SHOWN ? spec() : null), READING_PICK_FIELDS);
  const hiddenReading = createMemo(() => (all() || unpinnedCount() <= SHOWN ? null : hiddenThreadsReading(keys(), shown(), hiddenPicks().picked, reading)));
  // How many of them are unread, said on Show N more's end edge ("2 unread"), never as its words' weight.
  const hiddenUnread = createMemo(() => (all() || unpinnedCount() <= SHOWN ? 0 : hiddenThreadsUnreadCount(keys(), shown(), hiddenPicks().picked, reading)));
  // Show N more while rows are folded away; Show less once all are drawn and there were some to fold.
  const canFold = () => (all() ? unpinnedCount() > SHOWN : keys().length > shown().length);
  // The last pinned row drawn, when unpinned ones follow it: a rule under it parts the two.
  const pinEnd = createMemo(() => {
    const ks = shown();
    const p = pinned();
    let at = -1;
    ks.forEach((k, i) => p.has(k) && (at = i));
    return at >= 0 && at < ks.length - 1 ? ks[at]! : null;
  });

  // Sweeping to settle many (sweep.ts): a mouse from a tick, a finger from a swiped row's Settle pill. Plus Shift+click
  // range settle / snooze / select, and ⌘-click (or, by touch, Select in a row's sheet and then taps) to pick.
  let anchorVal: string | null = null;
  let selectedVal = new Set<string>();
  const [selected, setSelectedSig] = createSignal<Set<string>>(selectedVal);

  const setAnchor = (v: string | null) => {
    anchorVal = v;
  };
  const setSelected = (v: Set<string>) => {
    selectedVal = v;
    setSelectedSig(v);
  };
  const toggleSelected = (id: string) => {
    const next = new Set(selectedVal);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setSelected(next);
    setAnchor(id);
  };

  const rangeBetween = (a: string | null, b: string): string[] => {
    if (!a) return [b];
    const order = shown();
    const ia = order.indexOf(a);
    const ib = order.indexOf(b);
    if (ia === -1 || ib === -1) return [b];
    return order.slice(Math.min(ia, ib), Math.max(ia, ib) + 1);
  };
  const snoozedKeys = createMemo(() => groups().snoozed.map((x) => x.key));

  // Every row a sweep, a range or a pick reaches: the list's drawn rows, then Working's and Snoozed's.
  // Hidden Snoozed rows (Sidebar sections) are never picked unseen.
  const pickable = createMemo(() => new Set([...shown(), ...working(), ...waiting(), ...(sections().hideSnoozed ? [] : snoozedKeys())]));
  const activeSelected = createMemo(() => {
    const ok = pickable();
    return [...selected()].filter((id) => ok.has(id));
  });

  const clearSelected = () => setSelected(new Set<string>());
  /** Picking by touch: once a finger has picked a row, a tap on a row picks or unpicks it. */
  const toggling = () => activeSelected().length > 0 && lastPointerType() !== "mouse";

  /** A finger held: it is no double-tap's first tap. */
  const holdBegan = () => taps.reset();
  /**
   * Select from a row's sheet (a finger's way into the bulk bar: a finger held on a row lifts it, #26877): the row joins
   * the selection, and the bar is brought into sight where it is not (a fold under the list, a list scrolled past), so
   * the taps that now pick are never silent (#20442 P2-2).
   */
  const selectRow = (id: string) => {
    if (!selectedVal.has(id)) toggleSelected(id);
    requestAnimationFrame(() => {
      const bar = document.querySelector<HTMLElement>(".app > .col .bulk-bar");
      const col = bar?.closest<HTMLElement>(".col");
      if (!bar || !col) return;
      const b = bar.getBoundingClientRect();
      const c = col.getBoundingClientRect();
      if (b.top < c.top || b.bottom > c.bottom) bar.scrollIntoView({ block: "nearest" });
    });
  };
  /** A list's header band: where its sweep's count stands, its own controls giving way under it (#20442 F4). */
  const headOf = (key: string) => (): Element | null =>
    key === "main"
      ? document.querySelector(`.app > .col > section[data-list="threads"] > :is(.cl-h, h3.cl)`)
      : document.querySelector(`.app > .col > section.tfl[data-fold="${key}"] > h3.cl`);
  const sweepOf = (key: string, order: () => readonly string[], one: (id: string, from: Element | null) => void) =>
    createSweep({
      key,
      order,
      head: headOf(key),
      headFade: true,
      // A mouse pressed on a tick and let go on its row: that one row, as the tick's click settles it (P1-1).
      one,
      // Never the row being renamed: its field is open.
      skip: () => untrack(editingId),
      settle: (ids) => {
        settleManySaid(ids);
        setAnchor(ids.at(-1) ?? null);
        clearSelected();
      },
      onHold: holdBegan,
      // No press on a row is a rename while one is under way.
      onChange: (v) => (sweepingNow = !!v),
    });
  // Read once, at the press, for its toast: a row swept is one this list draws, so the copy holds it (watched here).
  const titleOf = (id: string) => str(the().row("thread", id)?.title) || undefined;
  const sweep = sweepOf("main", shown, (id, from) => settleRow(id, from?.closest?.("li.trw") ?? null));
  const foldOne = (id: string) => settleSaid(id, titleOf(id));
  const workingSweep = sweepOf("working", working, foldOne);
  const waitingSweep = sweepOf("waiting", waiting, foldOne);
  const snoozedSweep = sweepOf("snoozed", snoozedKeys, foldOne);
  const sweeps = [sweep, workingSweep, waitingSweep, snoozedSweep];

  // Another project's threads are never in this one's selection, sweep or range. Only a change of project clears
  // them: opening a thread in the same project re-reads the place, and must keep the anchor a Shift+click uses.
  let lastProject = props.project;
  createEffect(
    () => props.project,
    (p) => {
      if (p === lastProject) return;
      lastProject = p;
      setEditingId(null);
      sayRenameWhy(null);
      for (const x of sweeps) x.cancel();
      setAnchor(null);
      clearSelected();
    },
  );

  const onWindowKeyDown = (e: KeyboardEvent) => {
    // A sweep's Escape lets the sweep go (sweep.ts, heard first): the selection stays.
    if (e.key === "Escape" && !e.defaultPrevented && selectedVal.size > 0) {
      e.preventDefault();
      clearSelected();
    }
  };

  // Threads put in order by dragging one among the others (`thread.reorder`), a project's discussions and Home's
  // threads alike: a line shows where it lands. Pinned ones move among the pinned, the rest among the rest; the whole
  // group's order is sent, not only the rows drawn.
  const [slot, setSlot] = createSignal<{ id: string; after: boolean } | null>(null);
  // One of this list's threads being put in order: by the drag the page began (`orderingThread`, and the drag under the
  // event is that thread's), never by its types.
  const ordering = (e: DragEvent) => {
    const moving = orderingThread();
    return !!moving && keys().includes(moving) && isDragOf(e, "thread", moving);
  };
  /** Where the thread `moving` would land over the row `li` at `y`: never across the pinned's rule. */
  const slotAt = (moving: string, li: HTMLElement | null | undefined, y: number) => {
    const id = li?.dataset.threadId;
    if (!li || !id || id === moving || !keys().includes(id) || pinned().has(id) !== pinned().has(moving)) return setSlot(null);
    const box = li.getBoundingClientRect();
    setSlot({ id, after: y > box.top + box.height / 2 });
  };
  const put = (moving: string) => {
    const s = slot();
    setSlot(null);
    if (!s) return;
    const order = reorderWithinGroup(keys(), pinned(), moving, s.id, s.after);
    if (order) void sendSaid("thread.reorder", { project: props.project, order }, t("shell.side.notReordered"));
  };
  const overRow = (e: DragEvent) => {
    if (!ordering(e)) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    slotAt(orderingThread()!, (e.target as Element | null)?.closest?.<HTMLElement>("li.trw[data-thread-id]"), e.clientY);
  };
  const dropRow = (e: DragEvent) => {
    if (!ordering(e)) return;
    e.preventDefault();
    const moving = orderingThread()!;
    setDragging(null);
    setOrderingThread(null);
    put(moving);
  };
  createEffect(
    () => !!dragging() || !!orderingThread(),
    (d) => {
      if (!d) setSlot(null);
    },
  );
  // The same on the pointer (iPadOS, a finger held): over the list the thread is put in order (on itself, a folded row
  // or between rows the line is shown or not, never a reference's mark); off it, the drag is a reference again.
  let listEl: HTMLElement | undefined;
  const pointerOrder = (moving: string): PointerReorder => {
    const over = (x: number, y: number): boolean => {
      const hit = document.elementFromPoint(x, y);
      if (!hit || !listEl?.contains(hit)) {
        setSlot(null);
        return false;
      }
      const li = hit.closest<HTMLElement>("li.trw");
      // Between rows (a heading, a gap): the line stays where it was.
      if (li) slotAt(moving, li.dataset.threadId ? li : null, y);
      return true;
    };
    return {
      start: () => setOrderingThread(moving),
      move: over,
      drop: (x, y) => {
        if (!over(x, y)) return false;
        put(moving);
        return true;
      },
      cancel: () => {
        setOrderingThread(null);
        setSlot(null);
      },
      scroller: () => listEl?.closest<HTMLElement>(".col") ?? null,
    };
  };
  // Alt+Up and Alt+Down move the focused thread one place in its group; the move is said (the app's announcer), and the
  // focus stays on it.
  const keep = keptFocus("li.trw", (id) => `li.trw[data-thread-id="${CSS.escape(id)}"] .row`);
  createEffect(
    () => keys().join(),
    () => keep.again(),
  );
  const keyMove = (e: KeyboardEvent) => {
    if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    const li = (e.target as Element | null)?.closest?.<HTMLElement>("li.trw[data-thread-id]");
    const id = li?.dataset.threadId;
    if (!id || !keys().includes(id)) return;
    e.preventDefault();
    const step = stepWithinGroup(keys(), pinned(), id, e.key === "ArrowUp" ? -1 : 1);
    if (!step) return;
    keep.hold(id);
    void sendSaid("thread.reorder", { project: props.project, order: step.order }, t("shell.side.notReordered"));
    const what = li!.querySelector(".row .one")?.textContent?.trim() || (props.project ? t("common.discussion") : t("common.thread"));
    announce(t(pinned().has(id) ? "shell.side.movedPinned" : "shell.side.moved", { name: what, n: String(step.at + 1), of: String(step.of) }));
  };

  window.addEventListener("keydown", onWindowKeyDown);
  onCleanup(() => {
    // Gone mid-sweep, its release is never heard: each sweep says so as it is cleaned up (`onChange`), so no row is
    // kept from renaming.
    window.removeEventListener("keydown", onWindowKeyDown);
  });

  const handleSettleClick = (id: string, e: MouseEvent) => {
    // The click a sweep's release made on a tick: the sweep settled already, or was let go.
    if (sweep.takeClick()) return;
    settleRow(id, (e.target as Element | null)?.closest?.("li.trw") ?? null);
  };
  /** One row settled (its tick's click, its menu's Settle, or a finger's sweep let go on it): the anchor moves to it, the selection goes. */
  function settleRow(id: string, li: Element | null) {
    // The settled row leaves the list: the focus it held goes to the row after it (or before, at the end).
    const held = !!li && li.contains(document.activeElement);
    const near = (li?.nextElementSibling ?? li?.previousElementSibling) as HTMLElement | null;
    settleSaid(id);
    setAnchor(id);
    clearSelected();
    if (held && near) requestAnimationFrame(() => near.querySelector<HTMLElement>("button,a")?.focus());
  }

  const handleSnoozePointerDown = (id: string, e: PointerEvent) => {
    if (e.shiftKey) {
      const next = new Set(activeSelected());
      for (const tid of rangeBetween(anchorVal, id)) next.add(tid);
      setSelected(next);
      setAnchor(id);
    } else if (!selectedVal.has(id)) {
      setAnchor(id);
    }
  };

  const handleRowClick = (id: string, e: MouseEvent) => {
    if (e.metaKey || e.ctrlKey || toggling()) {
      e.preventDefault();
      toggleSelected(id);
      return;
    }
    if (e.shiftKey) {
      e.preventDefault();
      const next = new Set(activeSelected());
      for (const tid of rangeBetween(anchorVal, id)) next.add(tid);
      setSelected(next);
      setAnchor(id);
      return;
    }
    setAnchor(id);
    if (selectedVal.size > 0) clearSelected();
    openThread(id, props.project);
  };

  // A Working or Snoozed row: ⌘-click (or a tap while picking by touch) picks it; any other click opens it.
  const foldRowClick = (id: string, e: MouseEvent) => {
    if (e.metaKey || e.ctrlKey || toggling()) {
      e.preventDefault();
      toggleSelected(id);
      return;
    }
    if (selectedVal.size > 0) clearSelected();
    openThread(id, props.project);
  };

  // One Discussion's row in the list.
  const row = (key: string, at: RowAt): JSX.Element => {
    const t = useRow("thread", () => key);
    return (
      <Show when={t()} fallback={<PendingRow at={at} />}>
        {(row) => (
          <ThreadRow
            id={key}
            project={props.project}
            row={row()}
            at={at}
            mark={discussionMark(row(), props.project, m.needsThread())}
            sweep={sweep}
            selected={selected().has(key)}
            toggles={toggling()}
            snoozeTargets={selected().has(key) && activeSelected().length > 1 ? activeSelected() : undefined}
            onRowClick={(e) => handleRowClick(key, e)}
            onSettleClick={(e) => handleSettleClick(key, e)}
            onSelect={() => selectRow(key)}
            onSnoozePointerDown={(e) => handleSnoozePointerDown(key, e)}
            onSnoozeDone={clearSelected}
            reading={reading(key, row())}
            orderable
            pinned={pinned().has(key)}
            pinEnd={pinEnd() === key}
            slot={slot()?.id === key ? (slot()!.after ? "after" : "before") : null}
            pointerOrder={() => pointerOrder(key)}
          />
        )}
      </Show>
    );
  };

  return (
    <>
      <section ref={(el: HTMLElement) => (listEl = el)} data-list="threads" aria-label={props.project ? t("common.discussions") : t("common.threads")} onKeyDown={keyMove} onDragOver={overRow} onDrop={dropRow} onDragLeave={(e: DragEvent) => !(e.currentTarget as HTMLElement).contains(e.relatedTarget as Node | null) && setSlot(null)}>
        <HalfHead
          half="discussions"
          home={!props.project} name={props.project ? t("common.discussions") : t("common.threads")} fewer={props.project ? t("shell.side.fewer.discussions") : t("shell.side.fewer.threads")}
          count={keys().length}
          ctl={half()}
          controls={listId}
          less={all() && canFold() ? () => setAll(false) : null}
          tools={
            <button type="button" class="add" aria-label={props.project ? t("common.newDiscussion") : t("common.newThread")} data-tip={props.project ? t("common.newDiscussion") : t("common.newThread")} data-tip-keys={newKeys()} aria-keyshortcuts="Meta+N Control+N" onClick={() => go({ project: props.project, screen: { kind: "new" } })}>
              <Ic i="i-plus" class="ic s" />
            </button>
          }
        />
        <Show when={!half().alone()}>
        <NewDraftRow project={props.project} />
        {/* Where it has always stood, under the head (a double-click's second press lands where it always did). Under a
            finger it sticks to the column's top while the list is in view (#20442 F3); Select in a fold brings it in. */}
        <BulkBar ids={activeSelected()} onClear={clearSelected} />
        <Windowed id={listId} keys={shown()} rowHeight={rowTall()} pin={current()}>
          {row}
        </Windowed>
        <Show when={renameWhy()}>
          {(why) => (
            // Drawn here; said by the app's announcer (`sayRenameWhy`), so the column holds no live region.
            <p class="rn-why">{why()}</p>
          )}
        </Show>
        <Show when={canFold()}>
          <ul>
            <li data-reading={hiddenReading() ?? undefined}>
              {/* One button that changes its words, so the focus stays on it as the list opens and folds. While the hub
                  holds more than the device has read, it says how many are drawn, never "all" above Load more. */}
              <MoreRow
                name={all() ? t("common.showLess") : t("common.showMore", { n: String(Math.max(1, keys().length - shown().length)) })}
                icon={all() ? "i-up" : "i-arrow-d"}
                toggle={all() ? "collapse" : "expand"}
                unread={all() ? 0 : hiddenUnread()}
                meta={all() ? (listedPage.hasMore() || listedMore.shown() ? t("shell.side.showing", { n: String(keys().length) }) : t("shell.side.showingAll", { n: String(keys().length) })) : null}
                onClick={() => setAll(!all())}
              />
            </li>
          </ul>
        </Show>
        {/* The hub holds more of the list than the device has read: once every row read is drawn, the next page. */}
        <Show when={listedMore.shown() && (all() || !canFold())}>
          <ul>
            <li>
              <MoreRow name={pageWords(listedMore.label()).name} meta={pageWords(listedMore.label()).meta} icon="i-arrow-d" onClick={() => listedMore.more()} />
            </li>
          </ul>
        </Show>
        </Show>
      </section>
      {/* The folds travel and fold away with their half, each shown as the member chose in General: "Working" unless hidden,
          "Waiting" once turned on, "Snoozed" unless hidden (Search still finds them), "Settled" unless hidden. */}
      <Show when={!half().alone()}>
        <Show when={sections().working}>
          <Fold id="working" name={t("common.working")} count={working().length} keys={working()} peek={keptRow()}>
            {(key, at) => (
              <HeldRow
                id={key}
                project={props.project}
                working
                mark={(row) => discussionMark(row, props.project, m.needsThread())}
                at={at}
                reading={reading}
                sweep={workingSweep}
                selected={selected().has(key)}
                toggles={toggling()}
                onRowClick={(e) => foldRowClick(key, e)}
                onSelect={() => selectRow(key)}
              />
            )}
          </Fold>
        </Show>
        <Show when={sections().waiting}>
          <Fold id="waiting" name={t("common.waiting")} count={waiting().length} keys={waiting()} peek={keptRow()}>
            {(key, at) => (
              <HeldRow
                id={key}
                project={props.project}
                waiting
                mark={(row) => discussionMark(row, props.project, m.needsThread())}
                at={at}
                reading={reading}
                sweep={waitingSweep}
                selected={selected().has(key)}
                toggles={toggling()}
                onRowClick={(e) => foldRowClick(key, e)}
                onSelect={() => selectRow(key)}
              />
            )}
          </Fold>
        </Show>
        <Show when={!sections().hideSnoozed}>
          <Fold id="snoozed" name={t("common.snoozed")} count={groups().snoozed.length} keys={snoozedKeys()}>
            {(key, at) => (
              <HeldRow
                id={key}
                project={props.project}
                wake={wakes().get(key) ?? null}
                at={at}
                reading={reading}
                sweep={snoozedSweep}
                selected={selected().has(key)}
                toggles={toggling()}
                onRowClick={(e) => foldRowClick(key, e)}
                onSelect={() => selectRow(key)}
              />
            )}
          </Fold>
        </Show>
        <Show when={!settledHidden()}>
          <Fold id="settled" name={t("common.settled")} count={groups().settled.length} keys={groups().settled} page={settledPage} held={(id) => Object.hasOwn(groups().picked, id)} scope={props.project}>
            {(key, at) => <HeldRow id={key} project={props.project} settled at={at} reading={reading} />}
          </Fold>
        </Show>
      </Show>
      {/* What letting a sweep go does, over the column's top (after the folds, which stay the section's next siblings) while one is under way. */}
      <SweepPill sweep={sweep} />
      <SweepPill sweep={workingSweep} />
      <SweepPill sweep={waitingSweep} />
      <SweepPill sweep={snoozedSweep} />
    </>
  );
}

/** Where a dragged thread is dropped to settle it: on screen only while one is dragged. */
function SettleZone(): JSX.Element {
  const [over, setOver] = createSignal(false);
  // Only a thread row's drag counts here: its `DRAG_TYPE`, or (WebKit may strip that from `types`) the row's own
  // `dragging()` when the drag under the event is that thread's. Any other drag (a file, some text) is left alone.
  const ours = (e: DragEvent) => !!e.dataTransfer?.types.includes(DRAG_TYPE) || isDragOf(e, "thread", dragging());
  // A drag that ends anywhere, or drops somewhere else, clears the mark, so a stale one can
  // never settle a thread on a later, unrelated drop.
  const clear = () => {
    setOver(false);
    setDragging(null);
  };
  window.addEventListener("dragend", clear);
  window.addEventListener("drop", clear);
  onCleanup(() => {
    window.removeEventListener("dragend", clear);
    window.removeEventListener("drop", clear);
  });
  const take = (e: DragEvent) => {
    const id = e.dataTransfer?.getData(DRAG_TYPE) || dragging();
    setOver(false);
    setDragging(null);
    if (id) settleSaid(id);
  };
  return (
    <Show when={dragging()}>
      <div
        class={{ stz: true, on: over() }}
        aria-hidden="true"
        onDragEnter={(e) => {
          if (!ours(e)) return;
          e.preventDefault();
          setOver(true);
        }}
        onDragOver={(e) => {
          if (!ours(e)) return;
          e.preventDefault();
          if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
          setOver(true);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={(e) => {
          if (!ours(e)) {
            setOver(false);
            return;
          }
          e.preventDefault();
          take(e);
        }}
      >
        <Ic i="i-check" class="ic s" />
        {t("common.settle")}
      </div>
    </Show>
  );
}

/** What an outcome dragged within the sidebar carries: its id. */
const OUTCOME_DRAG = "application/x-pill-outcome";
/** What a project dragged along the rail carries: its id. */
const PROJECT_DRAG = "application/x-pill-project";
/** What a thread dragged among its list's (a project's discussions, Home's threads) carries: its id. */
const THREAD_ORDER_DRAG = "application/x-pill-thread-order";
/**
 * The thread being put in order among its list's now, by a drag of the browser's or on the pointer. Read from here,
 * never from `THREAD_ORDER_DRAG` in the drag's `types`: WebKit (iPadOS, a home-screen app) may leave a type of the
 * page's own out of them.
 */
const [orderingThread, setOrderingThread] = createSignal<string | null>(null);

/**
 * Whether the drag under this event is the one a signal names (`kind`, `id`): the reference the page put on it, or the
 * drag the page began when WebKit strips its types (`readRef`), never one that brings files. A signal alone is not
 * enough: one left set by a lift called off with no `dragend` would take any later drag (a photo from another app, a
 * reference of another kind) as its own.
 */
const isDragOf = (e: DragEvent, kind: PendingRef["kind"], id: string | null): boolean => {
  if (!id) return false;
  const r = readRef(e);
  return r?.kind === kind && r.id === id;
};

/**
 * The order of a project's open outcomes is their priority: when a role has no room, its
 * waiting threads start in this order. Dragging a row by its handle, or the arrow keys on the
 * handle, puts them in a new order; the list redraws at once and the hub's answer settles it.
 */
export function reordered(ids: string[], moving: string, target: string, after: boolean): string[] {
  if (moving === target) return ids;
  const rest = ids.filter((id) => id !== moving);
  const at = rest.indexOf(target);
  if (at < 0) return ids;
  rest.splice(after ? at + 1 : at, 0, moving);
  return rest;
}

function Outcomes(props: { project: string; half?: HalfCtl; hidden?: () => HiddenSettled; onShown?: (shown: boolean) => void }): JSX.Element {
  const half = () => props.half ?? OPEN_HALF;
  const hideSettled = () => props.hidden?.().outcomes === true;
  const open = useRows("outcome", () => ({ kind: "outcome", where: { project: props.project, parent: null, state: "open" }, order: [{ field: "rank" }, { field: "created_rev" }] }));
  // Put off for later: in the same list, after the ranked ones, in their own order; never ranked or reordered here.
  const later = useRows("outcome", () => ({ kind: "outcome", where: { project: props.project, parent: null, state: "later" }, order: [{ field: "rank" }, { field: "created_rev" }] }));
  // "Other": the project's owed tasks in no outcome, as the hub counts them, held here or not (never a page read here:
  // the sidebar is always drawn, and the "Other" page reads the tasks). A hub that does not say (an older one) leaves
  // it to what the device's copy holds; the lists are watched for that alone.
  const hubOtherCount = useOtherItemCount(() => props.project);
  const otherHeld = (state: "open" | "later") => (hubOtherCount() === null ? { kind: "item", where: { project: props.project, outcome: null, state } } : null);
  const otherOpen = useList(() => otherHeld("open"));
  const otherLater = useList(() => otherHeld("later"));
  const otherCount = () => hubOtherCount() ?? otherOpen().length + otherLater().length;
  const done = useRows("outcome", () => ({ kind: "outcome", where: { project: props.project, parent: null, state: "done" }, order: [{ field: "created_rev", desc: true }] }));
  const { limit, setLimit, doneLimit, setDoneLimit, showDone, setShowDone } = heldFolds(() => props.project);
  // Reset pagination when switching projects: only then, never when the same project's place is read again (nor when
  // the list is drawn anew for it: the folds are held outside it).
  let lastProject = props.project;
  createEffect(
    () => props.project,
    (p) => {
      if (p === lastProject) return;
      lastProject = p;
      setLimit(OUTCOME_PAGE);
      setDoneLimit(OUTCOME_PAGE);
      setShowDone(false);
    },
  );
  // While a row is dragged: which one, and the order it would make if dropped now.
  const [lifted, setLifted] = createSignal<string | null>(null);
  const [preview, setPreview] = createSignal<string[] | null>(null);
  const ids = () => open().map((o) => str(o.id));
  const shown = createMemo(() => {
    const order = preview();
    const rows = open();
    if (!order) return rows;
    const by = new Map(rows.map((o) => [str(o.id), o]));
    const out = order.flatMap((id) => (by.has(id) ? [by.get(id)!] : []));
    for (const o of rows) if (!order.includes(str(o.id))) out.push(o);
    return out;
  });
  // One page for both: the ranked outcomes first, then the later ones, under the same Show K more / Show less.
  const visible = createMemo(() => shown().slice(0, limit()));
  const visibleLater = createMemo(() => later().slice(0, Math.max(0, limit() - shown().length)));
  const remaining = () => Math.max(0, shown().length + later().length - visible().length - visibleLater().length);
  const digits = () => (visible().length >= 100 ? "3" : visible().length >= 10 ? "2" : "1");
  const visibleDone = createMemo(() => done().slice(0, doneLimit()));
  const remainingDone = () => Math.max(0, done().length - visibleDone().length);
  const commit = (order: string[]) => {
    setPreview(null);
    setLifted(null);
    if (order.join() === ids().join()) return;
    void sendSaid("outcome.reorder", { project: props.project, order }, t("shell.side.notReordered"));
  };
  // One of this list's outcomes being dragged: `lifted()`, which only its own drag sets, and the drag under the event is
  // that outcome's. WebKit may leave `OUTCOME_DRAG` out of the drag's `types`: read from them, its order would never be put.
  const ours = (e: DragEvent) => isDragOf(e, "outcome", lifted());
  // The same order on the pointer (iPadOS, a finger held): over the list the rows make room for it as it moves, let go
  // there it is put; off the list they go back, and the drag is a reference again.
  let listEl: HTMLOListElement | undefined;
  const pointerOrder = (moving: string): PointerReorder | null => {
    if (open().length < 2) return null;
    const over = (x: number, y: number): boolean => {
      const hit = document.elementFromPoint(x, y);
      if (!hit || !listEl?.contains(hit)) {
        setPreview(null);
        return false;
      }
      const li = hit.closest<HTMLElement>("li.og");
      const to = li?.querySelector<HTMLElement>(":scope > .ogh")?.dataset.id;
      // On itself or between rows: the preview stays as it is.
      if (!li || !to || to === moving) return true;
      const box = li.getBoundingClientRect();
      setPreview(reordered(shown().map((x) => str(x.id)), moving, to, y > box.top + box.height / 2));
      return true;
    };
    return {
      start: () => setLifted(moving),
      move: over,
      drop: (x, y) => {
        if (!over(x, y)) return false;
        commit(preview() ?? ids());
        return true;
      },
      cancel: () => {
        setPreview(null);
        setLifted(null);
      },
      scroller: () => listEl?.closest<HTMLElement>(".col") ?? null,
    };
  };
  // A handle moved with the keyboard keeps the focus: its row is moved in the page when the record comes back,
  // which drops focus, so the handle is found again by its outcome after each move. Once it has the focus in the
  // order the move asked for, the watch ends: a later change to the list (another outcome added or closed) never
  // pulls the focus back to it.
  let refocus: { id: string; until: number; order: string } | null = null;
  const focusHandle = () => {
    const r = refocus;
    if (!r || performance.now() > r.until) return void (refocus = null);
    // Only focus that was dropped (to the body) or is still in the list is taken back; focus moved elsewhere stays.
    const at = document.activeElement;
    if (at && at !== document.body && !at.closest(".ord")) return void (refocus = null);
    const el = document.querySelector<HTMLElement>(`.ord .ogh[data-id="${CSS.escape(r.id)}"]`);
    if (!el) return;
    if (at !== el) el.focus({ preventScroll: false });
    if (document.activeElement === el && ids().join() === r.order) refocus = null;
  };
  createEffect(
    () => visible().map((o) => str(o.id)).join(),
    () => {
      if (refocus) requestAnimationFrame(focusHandle);
    },
  );
  const step = (id: string, by: -1 | 1) => {
    const order = ids();
    const at = order.indexOf(id);
    const to = at + by;
    if (at < 0 || to < 0 || to >= order.length) return;
    const next = reordered(order, id, order[to]!, by > 0);
    refocus = { id, until: performance.now() + 3000, order: next.join() };
    commit(next);
    requestAnimationFrame(focusHandle);
  };
  // The half is drawn while an outcome is open or kept for later, or a settled one the member did not hide (R17): the
  // heading goes with the Settled fold only when nothing else is left. The column hears it, for the grips.
  const here = createMemo(() => outcomesShown({ open: open().length, later: later().length, settled: done().length, other: otherCount() }, hideSettled()));
  // `void`: an effect's return is its cleanup (Solid 2.0), and a setter given as `onShown` returns what it set; a value
  // kept as the cleanup is called as one on the next run and halts every computation ("a is not a function").
  createEffect(here, (v) => void props.onShown?.(v));
  onCleanup(() => props.onShown?.(false));
  return (
    <Show when={here()}>
      <section aria-label={t("common.outcomes")}>
        <HalfHead half="outcomes" count={open().length + later().length} ctl={half()} controls="half-outcomes" fewer={t("shell.side.fewer.outcomes")} lead={<PriorityInfo />} less={limit() > OUTCOME_PAGE && shown().length + later().length > OUTCOME_PAGE ? () => setLimit(OUTCOME_PAGE) : null} />
        <Show when={!half().alone()}>
        <ol
          ref={(el: HTMLOListElement) => (listEl = el)}
          id="half-outcomes"
          class={{ ord: true, dragging: !!lifted() }}
          data-digits={digits()}
          onDragOver={(e) => {
            if (!ours(e)) return;
            e.preventDefault();
            if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
          }}
          onDrop={(e) => {
            if (!ours(e)) return;
            e.preventDefault();
            commit(preview() ?? ids());
          }}
        >
          <For each={visible()} keyed={(o) => str(o.id)}>
            {(o, idx) => {
              const id = () => str(o().id);
              const rank = () => idx() + 1;
              // Where the press began: on the grip or the row, the whole card drags; never from another action.
              let fromActions = false;
              const startDrag = (e: DragEvent) => {
                if (fromActions) {
                  e.preventDefault();
                  return;
                }
                // The same drag is a reference too: dropped on a composer, a project or Home it is attached.
                putRef(e, { kind: "outcome", id: id(), title: str(o().title) });
                e.dataTransfer?.setData(OUTCOME_DRAG, id());
                if (e.dataTransfer) {
                  e.dataTransfer.effectAllowed = "all";
                  const row = (e.currentTarget as HTMLElement).closest("li.og") as HTMLElement | null;
                  if (row) e.dataTransfer.setDragImage(row, 16, row.offsetHeight / 2);
                }
                document.documentElement.dataset.dragging = "ref";
                setLifted(id());
              };
              const endDrag = () => {
                delete document.documentElement.dataset.dragging;
                clearOwnDrag();
                setPreview(null);
                setLifted(null);
              };
              return (
                <li
                  class={{ og: true, cpw: true, lift: lifted() === id() }}
                  data-row-id={id()}
                  draggable="true"
                  ref={(li: HTMLLIElement) => {
                    li.addEventListener("pointerdown", (e) => (fromActions = onAction(e.target) && !(e.target as Element).closest(".ogh, .row")), true);
                    // iPadOS: a press dragged with no drag of the browser's own puts the outcome in order among the list's,
                    // and carries it as a reference off the list.
                    pointerRefDrag(li, {
                      ref: () => ({ kind: "outcome", id: id(), title: str(o().title) }),
                      off: (e) => onAction(e.target) && !(e.target as Element).closest(".ogh, .row"),
                      reorder: () => pointerOrder(id()),
                    });
                  }}
                  onDragStart={startDrag}
                  onDragEnd={endDrag}
                  onDragOver={(e) => {
                    const moving = lifted();
                    // One outcome alone has nowhere to move: no preview, only the reference.
                    if (!ours(e) || !moving || open().length < 2) return;
                    e.preventDefault();
                    e.stopPropagation();
                    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
                    if (moving === id()) return;
                    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
                    const after = e.clientY > box.top + box.height / 2;
                    setPreview(reordered(shown().map((x) => str(x.id)), moving, id(), after));
                  }}
                  onDrop={(e) => {
                    if (!ours(e)) return;
                    e.preventDefault();
                    e.stopPropagation();
                    commit(preview() ?? ids());
                  }}
                >
                  <button
                    type="button"
                    class="ogh"
                    data-id={id()}
                    aria-label={t("shell.side.priorityOf", { rank: String(rank()), title: str(o().title) })}
                    aria-keyshortcuts="ArrowUp ArrowDown"
                    title={t("shell.side.priority")}
                    onKeyDown={(e) => {
                      if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
                      e.preventDefault();
                      step(id(), e.key === "ArrowUp" ? -1 : 1);
                    }}
                  >
                    <Ic i="i-grip" class="ic s" />
                    <span class="og-n num" aria-hidden="true">
                      #{rank()}
                    </span>
                  </button>
                  <SideRow
                    name={str(o().title)}
                    current={place().screen.kind === "outcome" && (place().screen as { id: string }).id === o().id}
                    onClick={() => go({ project: props.project, screen: { kind: "outcome", id: str(o().id) } })}
                  />
                  <CopyIdButton id={id()} kind="outcome" class="ib cpr" small label={t("shell.side.copyIdFor", { title: str(o().title) })} />
                </li>
              );
            }}
          </For>
          {/* Put off for later: opened, copied and dragged to a composer as any outcome is, never put in the ranks' order. A
              quiet "Later" stands where a rank would. */}
          <For each={visibleLater()} keyed={(o) => str(o.id)}>
            {(o) => {
              const id = () => str(o().id);
              const ref = () => ({ kind: "outcome" as const, id: id(), title: str(o().title) });
              let fromActions = false;
              return (
                <li
                  class="og og-later cpw"
                  data-row-id={id()}
                  draggable="true"
                  ref={(li: HTMLLIElement) => {
                    li.addEventListener("pointerdown", (e) => (fromActions = onAction(e.target) && !(e.target as Element).closest(".row")), true);
                    pointerRefDrag(li, { ref, off: (e) => onAction(e.target) && !(e.target as Element).closest(".row") });
                  }}
                  onDragStart={(e) => {
                    if (fromActions) {
                      e.preventDefault();
                      return;
                    }
                    putRef(e, ref());
                    if (e.dataTransfer) {
                      e.dataTransfer.effectAllowed = "all";
                      const row = e.currentTarget as HTMLElement;
                      e.dataTransfer.setDragImage(row, 16, row.offsetHeight / 2);
                    }
                    document.documentElement.dataset.dragging = "ref";
                  }}
                  onDragEnd={() => {
                    delete document.documentElement.dataset.dragging;
                    clearOwnDrag();
                  }}
                >
                  <SideRow
                    name={str(o().title)}
                    said={t("shell.side.said.later")}
                    current={place().screen.kind === "outcome" && (place().screen as { id: string }).id === o().id}
                    onClick={() => go({ project: props.project, screen: { kind: "outcome", id: id() } })}
                  />
                  <span class="og-tag" aria-hidden="true">
                    {t("common.later")}
                  </span>
                  <CopyIdButton id={id()} kind="outcome" class="ib cpr" small label={t("shell.side.copyIdFor", { title: str(o().title) })} />
                </li>
              );
            }}
          </For>
          <OutcomePager left={remaining()} limit={limit()} total={shown().length + later().length} fewer={t("shell.side.fewer.outcomes")} more={() => setLimit((n) => n + OUTCOME_STEP)} less={() => setLimit(OUTCOME_PAGE)} />
          {/* The tasks in no outcome, on a page of their own: never ranked, dragged or copied as an outcome is. */}
          <Show when={otherCount() > 0}>
            <li class="og-oth" data-row-id={OTHER_OUTCOME}>
              <SideRow
                name={t("shell.side.other", { n: String(otherCount()) })}
                more
                current={place().screen.kind === "outcome" && isOtherOutcome((place().screen as { id: string }).id)}
                onClick={() => go({ project: props.project, screen: { kind: "outcome", id: OTHER_OUTCOME } })}
              />
            </li>
          </Show>
        </ol>
        <Show when={done().length > 0 && !hideSettled()}>
          <div class="tfl">
            <h4 class="cl">
              <FoldHead id="settled" name={t("common.settled")} count={done().length} open={showDone()} onClick={() => setShowDone((v) => !v)} />
            </h4>
            <Show when={showDone()}>
              <div class="tfl-body">
              <ul>
                <For each={visibleDone()} keyed={(o) => str(o.id)}>
                  {(o) => (
                    <li class="cpw" data-row-id={str(o().id)}>
                      <SideRow
                        name={str(o().title)}
                        current={place().screen.kind === "outcome" && (place().screen as { id: string }).id === o().id}
                        onClick={() => go({ project: props.project, screen: { kind: "outcome", id: str(o().id) } })}
                      />
                      <CopyIdButton id={str(o().id)} kind="outcome" class="ib cpr" small label={t("shell.side.copyIdFor", { title: str(o().title) })} />
                    </li>
                  )}
                </For>
                <OutcomePager left={remainingDone()} limit={doneLimit()} total={done().length} fewer={t("shell.side.fewer.settledOutcomes")} more={() => setDoneLimit((n) => n + OUTCOME_STEP)} less={() => setDoneLimit(OUTCOME_PAGE)} />
              </ul>
              </div>
            </Show>
          </div>
        </Show>
        </Show>
      </section>
    </Show>
  );
}

/**
 * Under a page of outcomes, open or settled: Show K more while some are left (and, folded to the first page with more
 * than a step left, how many on the end edge); once more were shown, a compact Less beside it; all shown, Show less.
 */
function OutcomePager(props: { left: number; limit: number; total: number; fewer: string; more: () => void; less: () => void }): JSX.Element {
  // Expanded past the first page while there are more than a page to fold: Less beside or in place of Show K more.
  const opened = () => props.limit > OUTCOME_PAGE && props.total > OUTCOME_PAGE;
  return (
    <Show when={props.left > 0 || opened()}>
      <li class="og-pg">
        {/* One button that changes its words (Show K more, then Show less), so the focus stays on it. */}
        <MoreRow
          name={props.left > 0 ? t("common.showMore", { n: String(Math.min(OUTCOME_STEP, props.left)) }) : t("common.showLess")}
          icon={props.left > 0 ? "i-arrow-d" : "i-up"}
          toggle={props.left > 0 ? "expand" : "collapse"}
          meta={props.left > 0 ? (props.limit <= OUTCOME_PAGE && props.left > OUTCOME_STEP ? t("shell.side.left", { n: String(props.left) }) : null) : t("shell.side.showingAll", { n: String(props.total) })}
          onClick={() => (props.left > 0 ? props.more() : props.less())}
        />
        <Show when={props.left > 0 && opened()}>
          <button type="button" class="og-less" data-more-toggle="collapse" onClick={(e) => lessThenFocus((e.currentTarget as HTMLElement).closest("li.og-pg"), props.less)}>
            <Ic i="i-up" class="ic s" />
            <span>{t("common.less")}</span>
            <span class="sr">{props.fewer}</span>
          </button>
        </Show>
      </li>
    </Show>
  );
}

function ProjectHead(props: { project: Row }): JSX.Element {
  const id = () => str(props.project.id);
  const health = useHealth();
  /** On the machine and in the folder the project's work runs in, in the terminal already open there if there is one. */
  const terminal = () => {
    const places = health()?.places as Row[] | undefined;
    const to = resolveProjectTerminalTarget(props.project, (node) => nodeOnline({ id: node }, places), place().screen.kind === "terminal" ? sessionsSure() : []);
    askReuse(to);
    go(projectTerminalPlace(to));
  };
  const act = (value: string) => {
    if (value === "overview") go({ project: id(), screen: { kind: "none" } });
    if (value === "deliverables") go({ project: id(), screen: { kind: "deliverables" } });
    if (value === "queue") go({ project: id(), screen: { kind: "queue" } });
    if (value === "board") go({ project: id(), screen: { kind: "board" } });
    if (value === "agent-discussions") go({ project: id(), screen: { kind: "agent-discussions" } });
    if (value === "settings") go(settingsAt("projects", id()));
    if (value === "terminal") terminal();
    if (value === "pause" || value === "stop") setStopping(value);
  };
  const [stopping, setStopping] = createSignal<"pause" | "stop" | null>(null);
  const ref = () => ({ kind: "project" as const, id: id(), title: str(props.project.name) });
  const home = (): Place => ({ project: id(), screen: { kind: "none" } });
  const atHome = () => place().project === id() && (place().screen.kind === "none" || place().screen.kind === "overview");
  return (
    <div class="pj">
      {/* Where the Overview holds the outcomes, the name is the way to it. A phone has a row for it, and the name is words. */}
      <Show
        when={overviewOffered() && !phone()}
        fallback={
          <h2 class="pjn" {...armedDragProps(ref)}>
            {str(props.project.name)}
          </h2>
        }
      >
        <h2 class="pjn pjl" {...dragProps(ref)}>
          <a
            href={hashOf(home())}
            draggable="false"
            data-tip={atHome() ? undefined : t("common.overview")}
            aria-current={atHome() ? "page" : undefined}
            onClick={(e: MouseEvent) => {
              if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
              e.preventDefault();
              go(home());
            }}
          >
            {str(props.project.name)}
          </a>
        </h2>
      </Show>
      <Menu onAction={act}>
        <MenuTrigger class="ib" data-tip={t("common.more")} aria-label={t("shell.side.menuOf", { name: str(props.project.name) })}>
          <Ic i="i-more" />
        </MenuTrigger>
        <MenuContent class="pop upop" side="bottom" align="end" sideOffset={4} collisionPadding={8}>
          {/* The project's own page, as its rail button opens it. A phone has it as the first row of the list. */}
          <Show when={!phone()}>
            <MenuItem class="mi" value="overview">
              {t("common.overview")}
            </MenuItem>
          </Show>
          {/* What agents and Pill opened in the project (UNIFIED_SPEC 7.5), in place of the sidebar's old fold. */}
          <MenuItem class="mi" value="agent-discussions">
            {t("common.agentActivity")}
          </MenuItem>
          {/* What they delivered: here and in Home's menu on every frame, never a row of the list. */}
          <MenuItem class="mi" value="deliverables">
            {t("common.deliverables")}
          </MenuItem>
          <MenuItem class="mi" value="queue">
            {t("common.queue")}
          </MenuItem>
          <MenuItem class="mi" value="settings">
            {t("common.settings")}
          </MenuItem>
          <MenuItem class="mi" value="board">
            {t("common.messageBoard")}
          </MenuItem>
          {/* A shell where the project's work runs: on every frame, a phone's too. */}
          <Show when={terminalOffered()}>
            <MenuItem class="mi" value="terminal">
              {t("common.terminal")}
            </MenuItem>
          </Show>
          <MenuItem class="mi sep" value="pause">
            {t("common.pause")}
          </MenuItem>
          <MenuItem class="mi" value="stop">
            {t("common.stop")}
          </MenuItem>
        </MenuContent>
      </Menu>
      <Show when={stopping()}>
        {(action) => (
          <StopsDialog
            action={action()}
            target={{ kind: "project", project: id() }}
            title={t(action() === "pause" ? "shell.side.pauseAsk" : "shell.side.stopAsk", { name: str(props.project.name) })}
            choices={[{ label: action() === "pause" ? t("common.pause") : t("common.stop"), run: () => void sendSaid(`project.${action()}`, { project: id(), reason: "" }, action() === "pause" ? t("shell.side.notPaused") : t("shell.side.notStopped")) }]}
            onClose={() => setStopping(null)}
          />
        )}
      </Show>
    </div>
  );
}

/**
 * Home's entry for the member's In-app chat with their assistant (`#/in-app`), right under Home's title on every frame:
 * a card holding the assistant's picture (the bubble in its well while none is set, or it cannot be had), the
 * assistant's name, a count of the assistant's messages not yet read on this device (only when there are some), and a
 * chevron. Nothing else: no caption, no status, no dot.
 */
function InAppEntry(): JSX.Element {
  const m = useModel();
  const unread = useInAppUnread();
  const name = () => str(m.workspace()?.assistant_name) || ASSISTANT_NAME;
  return (
    <div class="ia-wrap">
      <button type="button" class="ia-card" data-in-app="" aria-current={place().screen.kind === "in-app" ? "true" : undefined} onClick={() => go({ project: null, screen: { kind: "in-app" } })}>
        <AssistantAvatar
          size={24}
          class="ia-aav"
          fallback={
            <span class="ia-mark" aria-hidden="true">
              <Ic i="i-bubble" class="ic s" />
            </span>
          }
        />
        <span class="ia-name">{name()}</span>
        <Show when={unread() > 0}>
          <span class="np num">
            {badgeText(unread())}
            <span class="sr">{unread() === 1 ? t("shell.side.said.unread.one") : t("shell.side.said.unread.many")}</span>
          </span>
        </Show>
        <Ic i="i-chev" class="ic s ia-chev" />
      </button>
    </div>
  );
}

export function Column(props: { visible?: () => boolean }): JSX.Element {
  const m = useModel();
  const inbox = useInbox();
  useReadOnScreen();
  // The project shown, apart from the screen: picking a thread or a discussion changes the screen alone, and leaves
  // what the column lists (and where it is scrolled) as it was.
  const projectId = createMemo(() => place().project);
  const kept = keepScroll(() => props.visible?.() ?? true, () => projectId() ?? "");
  const project = createMemo(() => m.projects().find((p) => p.id === projectId()) ?? null);
  // The project shown, once its row is in: an id, so an update to the row (a heartbeat, a rename) is not a new
  // project to Outcomes and Roles, which keep their folds and pages open.
  const shownId = createMemo(() => (project() ? projectId() : null));
  const needs = () => {
    const pid = place().project;
    return inboxCountAt(inbox(), pid);
  };
  // Counts for the place shown: a project's own, or the whole workspace at Home.
  // The count is what the Routines screen lists (its title's count): the same rows, by the same test.
  const allRoutines = useRows("routine", () => ({ kind: "routine", where: projectId() ? { "scope.project": projectId() } : ({} as Record<string, Json>) }));
  const listed = createMemo(() => allRoutines().filter((r) => listedRoutine(r, projectId() || null)));
  const routines = createMemo(() => listed().map((r) => str(r.id)));
  // A routine that is on and whose last runs failed marks the row (16a: the stuck mark beside the count).
  const runs = useRows("run", () => ({ kind: "run" }));
  const failed = () => failingRoutines(listed(), runs());
  const some = (n: number) => (n > 0 ? n : null);
  // The wiki counts the pages that want a look: stale, or touched since they were last verified.
  const wiki = useWikiPages(projectId);
  const wikiLook = () => wiki().filter((p) => !p.archived && wantsLook(freshness(p, now()))).length;
  // Senders the Assistant holds for the member's OK.
  const waiting = useWaiting();
  // The two halves (S8): the member's order and folds, the same in every project; while a head is lifted, a preview.
  const layout = useSidebarPrefs();
  const [outcomesHere, setOutcomesHere] = createSignal(false, { ownedWrite: true });
  const [lifted, setLifted] = createSignal<Half | null>(null, { ownedWrite: true });
  const [preview, setPreview] = createSignal<Half[] | null>(null, { ownedWrite: true });
  // A drag of a head: how far it is drawn from its place, where it lands if let go, and the moment its new order is put.
  const [dragDy, setDragDy] = createSignal(0, { ownedWrite: true });
  const [sibDy, setSibDy] = createSignal(0, { ownedWrite: true });
  const [landing, setLanding] = createSignal<{ other: Half; side: "before" | "after" } | null>(null, { ownedWrite: true });
  const [putting, setPutting] = createSignal(false, { ownedWrite: true });
  // The drag under way, if any: ended (put back) when the column goes mid-drag, so no listener or capture outlives it.
  let activeEnd: ((put: boolean) => void) | null = null;
  onCleanup(() => activeEnd?.(false));
  // Where a project's Overview lists its outcomes, Discussions stand alone: no other half to be put before, so no grip.
  const listsOutcomes = () => !!shownId() && !overviewOffered();
  const halves = createMemo<Half[]>(() => preview() ?? halvesShown(layout.prefs().sidebarOrder, listsOutcomes()));
  const both = () => listsOutcomes() && outcomesHere();
  const moved = (h: Half, order: Half[]) => {
    const was = halvesShown(layout.prefs().sidebarOrder, true);
    if (order.join() === was.join()) return;
    saveSidebarPrefs({ sidebar_order: order });
    announce(movedWords(h, order.indexOf(h), order.length));
  };
  // The grip, found again by its half: the half is drawn in its new place, which can drop the focus.
  const gripBack = (h: Half) => requestAnimationFrame(() => document.querySelector<HTMLElement>(`.col .hgr[data-half-grip="${h}"]`)?.focus({ preventScroll: true }));
  const halfOf = (h: Half): HalfCtl => ({
    folded: () => layout.prefs().sidebarCollapsed[h] === true,
    alone: () => headAlone(layout.prefs().sidebarCollapsed[h] === true, lifted() !== null),
    grip: both,
    lifted: () => lifted() === h,
    fold: () => saveSidebarPrefs({ sidebar_collapsed: { [h]: !(layout.prefs().sidebarCollapsed[h] === true) } as Partial<Record<Half, boolean>> }),
    onGripKey: (e) => {
      if (e.key === "Escape" && lifted()) return void (e.preventDefault(), activeEnd?.(false));
      if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
      e.preventDefault();
      const step = moveHalf(halves(), h, e.key === "ArrowUp" ? -1 : 1);
      if (!step) return;
      moved(h, step.order);
      gripBack(h);
    },
    dy: () => (lifted() === h ? dragDy() : 0),
    shift: () => (landing()?.other === h ? sibDy() : 0),
    drop: () => (landing()?.other === h ? landing()!.side : null),
    put: putting,
    onGripDown: (e) => {
      // A mouse's main button or a finger. Nothing moves until the pointer has gone 4px (a press alone only focuses the
      // grip); then the head is lifted and both halves fold to their heads. From there the head follows the pointer's
      // travel (from where it was when the head lifted, so the fold never leaves it behind the pointer) between its
      // place and the other head's. Past halfway the other head slides into the place it left, and a line on the
      // other head says where it lands. Let go: the new order; Escape or a cancelled pointer: both slide home.
      if (e.button !== 0) return;
      e.preventDefault();
      activeEnd?.(false);
      const grip = e.currentTarget as HTMLElement;
      grip.focus({ preventScroll: true });
      const id = e.pointerId;
      try {
        grip.setPointerCapture(id);
      } catch {
        // a synthetic or ended pointer: the window's listeners still hear it
      }
      const startY = e.clientY;
      let order: Half[] | null = null;
      let other: Half | null = null;
      // Where the pointer was as the head lifted, and how far the other head's place is from this one's once folded
      // (down: positive, up: negative).
      let liftY = 0;
      let travel = 0;
      const heads = () => {
        const head = document.querySelector<HTMLElement>(`.col .hh[data-half="${h}"]`);
        const sib = other && document.querySelector<HTMLElement>(`.col .hh[data-half="${other}"]`);
        return head && sib ? { head, sib } : null;
      };
      // Measured with nothing shifted: the places themselves.
      const measure = () => {
        const at = heads();
        if (at) travel = at.sib.getBoundingClientRect().top - at.head.getBoundingClientRect().top;
      };
      const over = (ev: PointerEvent) => {
        if (ev.pointerId !== id) return;
        if (!order) {
          if (Math.abs(ev.clientY - startY) < DRAG_START_PX) return;
          order = halvesShown(layout.prefs().sidebarOrder, true);
          other = order[order.indexOf(h) === 0 ? 1 : 0] ?? null;
          if (!other) return void end(false);
          liftY = ev.clientY;
          setDragDy(0);
          setSibDy(0);
          setPreview(order);
          setLifted(h);
          // Drawn folded now, so the places are measured as they are while it moves.
          flush();
          measure();
        }
        if (travel === 0 && dragDy() === 0 && sibDy() === 0) measure();
        if (travel === 0 || !other) return;
        const raw = ev.clientY - liftY;
        const dy = travel > 0 ? Math.max(0, Math.min(raw, travel)) : Math.min(0, Math.max(raw, travel));
        const crossed = Math.abs(dy) > Math.abs(travel) / 2;
        setDragDy(dy);
        setSibDy(crossed ? -travel : 0);
        setLanding({ other, side: travel > 0 ? (crossed ? "after" : "before") : crossed ? "before" : "after" });
      };
      const end = (put: boolean) => {
        if (activeEnd === end) activeEnd = null;
        window.removeEventListener("pointermove", over);
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", cancel);
        window.removeEventListener("keydown", esc, true);
        try {
          if (grip.hasPointerCapture(id)) grip.releasePointerCapture(id);
        } catch {
          // gone with its pointer
        }
        if (!order) return; // a press that never became a drag
        const land = landing();
        const next = land ? (land.side === "before" ? [h, land.other] : [land.other, h]) : order;
        const changes = put && next.join() !== order.join();
        // A new order is drawn at once, both heads in their new places with no slide; put back, both slide home.
        if (changes) {
          setPutting(true);
          requestAnimationFrame(() => requestAnimationFrame(() => setPutting(false)));
        }
        setLanding(null);
        setDragDy(0);
        setSibDy(0);
        setPreview(null);
        setLifted(null);
        if (changes) moved(h, next);
        gripBack(h);
      };
      const up = (ev: PointerEvent) => ev.pointerId === id && end(true);
      const cancel = (ev: PointerEvent) => ev.pointerId === id && end(false);
      // Escape puts a lifted head back where it was; before the head lifts, Escape is left to whatever else hears it.
      const esc = (ev: KeyboardEvent) => {
        if (ev.key !== "Escape" || !order) return;
        ev.preventDefault();
        ev.stopPropagation();
        end(false);
      };
      activeEnd = end;
      // Heard on the window (the grip holds the pointer's capture, so its moves bubble there).
      window.addEventListener("pointermove", over);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", cancel);
      window.addEventListener("keydown", esc, true);
    },
  });
  const halfCtl = { outcomes: halfOf("outcomes"), discussions: halfOf("discussions") };
  const homeAct = (value: string) => {
    if (value === "overview") go({ project: null, screen: { kind: "none" } });
    if (value === "deliverables" || value === "terminal") go({ project: null, screen: { kind: value } });
  };
  // On the desktop, while the member is in Settings, the list of areas is the sidebar's body (UNIFIED_SPEC 7.12): the
  // rail, the top row and the foot stay the app's. The phone's column is unchanged (Settings is a root screen there).
  const inSettings = () => place().screen.kind === "settings-page" && !phone();
  // The nav rows the column keeps: on a phone the dock and More hold the rest (UNIFIED_SPEC 4.2).
  // Views and pinned Deliverables sit in the same list, after the scope's own rows (Sidebar Pages S4).
  const views = useViews();
  const nav = createMemo(() => columnNavShown(phone(), !!project(), hasPinned(views(), projectId())));
  // The assistant's In-app chat, at Home on every frame once In-app is on (one entry, right under Home's title).
  const inAppOn = useInAppOn();
  const inAppRow = () => inAppRowShown(!!projectId(), inAppOn());
  return (
    <Show
      when={!inSettings()}
      fallback={
        <div class="col us-sidecol">
          <SettingsSide />
        </div>
      }
    >
    <nav ref={kept} class="col" aria-label={project() ? str(project()!.name) : t("common.home")}>
      <Show
        when={project()}
        fallback={
          <div class="pj">
            <h2 class="pjn">{t("common.home")}</h2>
            <Menu onAction={homeAct}>
              <MenuTrigger class="ib" data-tip={t("common.more")} aria-label={t("shell.side.homeMenu")}>
                <Ic i="i-more" />
              </MenuTrigger>
              <MenuContent class="pop upop" side="bottom" align="end" sideOffset={4} collisionPadding={8}>
                {/* Home's own page, as the rail's Home opens it. A phone has it in More. */}
                <Show when={!phone()}>
                  <MenuItem class="mi" value="overview">
                    {t("common.overview")}
                  </MenuItem>
                </Show>
                <MenuItem class="mi" value="deliverables">
                  {t("common.deliverables")}
                </MenuItem>
                {/* Here and not in the list or the rail (owner, 23 Dec 2026); a phone has it in More. */}
                <Show when={terminalOffered() && !phone()}>
                  <MenuItem class="mi" value="terminal">
                    {t("common.terminal")}
                  </MenuItem>
                </Show>
              </MenuContent>
            </Menu>
          </div>
        }
      >
        {(p) => <ProjectHead project={p()} />}
      </Show>
      {/* Home's In-app chat, one entry on every frame: right under Home's title, above the list (and on a phone, where
          the dock and More hold the nav rows, above pinned Views and Threads). */}
      <Show when={inAppRow()}>
        <InAppEntry />
      </Show>
      <Show when={nav().list}>
        <ul>
          <Show when={nav().overview}>
            <li>
              <SideRow name={t("common.overview")} icon="i-overview" current={place().screen.kind === "overview"} onClick={() => go({ project: place().project, screen: { kind: "overview" } })} />
            </li>
          </Show>
          <Show when={nav().inbox}>
            <li>
              <SideRow name={t("common.inbox")} icon="h-inbox" count={some(needs())} yours current={place().screen.kind === "needs"} onClick={() => go({ project: place().project, screen: { kind: "needs" } })} />
            </li>
          </Show>
          <Show when={nav().assistant}>
            <li>
              <SideRow name={t("common.assistant")} icon="i-bubble" count={some(waiting())} countSr={t("shell.side.said.approval")} yours current={place().screen.kind === "assistant" || place().screen.kind === "chat" || (place().screen.kind === "wiki" && !!(place().screen as { contact?: string }).contact)} onClick={() => go({ project: null, screen: { kind: "assistant" } })} />
            </li>
          </Show>
          <Show when={nav().routines}>
            <li>
              <SideRow name={t("common.routines")} icon="i-rout" count={some(routines().length)} mark={failed().length ? "failed" : null} current={place().screen.kind === "runs"} onClick={() => go({ project: place().project, screen: { kind: "runs" } })} />
            </li>
          </Show>
          <Show when={nav().wiki}>
            <li>
              <SideRow name={t("common.wiki")} icon="h-wiki" count={some(wikiLook())} current={place().screen.kind === "wiki" && !(place().screen as { contact?: string }).contact && !openWikiPin(views(), wiki(), place().project ?? null, (place().screen as { slug?: string }).slug)} onClick={() => go({ project: place().project, screen: { kind: "wiki" } })} />
            </li>
          </Show>
          <Show when={nav().roles ? shownId() : null}>{(id) => <RolesRow project={id()} />}</Show>
          <Show when={nav().files}>
            <li>
              <SideRow name={t("common.files")} icon="i-folder" current={place().screen.kind === "files"} onClick={() => go({ project: null, screen: { kind: "files" } })} />
            </li>
          </Show>
          <Show when={nav().usage}>
            <li>
              <SideRow name={t("common.usage")} icon="i-chart" current={place().screen.kind === "usage"} onClick={() => go({ project: null, screen: { kind: "usage" } })} />
            </li>
          </Show>
          <SidebarSlot project={projectId()} views={views} />
        </ul>
      </Show>
      {/* The halves in the member's order: Outcomes on top at first. */}
      <For each={halves()}>
        {(h) =>
          h === "outcomes" ? (
            <Show when={shownId()}>{(id) => <Outcomes project={id()} half={halfCtl.outcomes} hidden={layout.hidden} onShown={setOutcomesHere} />}</Show>
          ) : (
            <Threads project={projectId()} half={halfCtl.discussions} hidden={layout.hidden} sections={layout.sections} />
          )
        }
      </For>
      <SettleZone />
    </nav>
    </Show>
  );
}

/**
 * The project's Roles: marked, with the turns waiting, only while some role is starved (turns wait for its room).
 * A role that is full with nothing waiting says nothing here.
 */
function RolesRow(props: { project: string }): JSX.Element {
  const roles = useProjectRoles(() => props.project);
  const { starved } = useRoleLoads(() => props.project, roles);
  return (
    <li>
      <SideRow
        name={t("common.roles")}
        icon="i-users"
        count={starved().waiting > 0 ? starved().waiting : null}
        countSr={t("shell.side.said.starved", { said: starved().said })}
        starved={starved().waiting > 0 ? starved().title : null}
        current={place().screen.kind === "roles"}
        onClick={() => go({ project: props.project, screen: { kind: "roles" } })}
      />
    </li>
  );
}

const hhmm = (at: number) => new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });

const PLACE_WORDS = { up: "shell.health.up", updating: "shell.health.updating", reconnecting: "shell.health.reconnecting" } as const;

/** A machine's state in a word or two, as Health and Settings' Places both say it. */
export function placeWords(x: Row): string {
  const state = placeState(x);
  if (state !== "offline") return t(PLACE_WORDS[state]);
  return x.away_since ? t("shell.health.offlineSince", { time: hhmm(Number(x.away_since)) }) : t("common.offline");
}

/** What is wrong, in a few words beside the mark: the first harness not working, else the first place away. The panel says why. */
export function fault(h: Row | null | undefined, line: LinkWord = "Connected"): string {
  // The device's last health row is kept while the line is down: what it says is not now.
  const down = lineFault(line);
  if (down !== null) return down;
  if (!h || h.well !== false) return "";
  const harness = ((h.harnesses as Row[] | undefined) ?? []).find((x) => !x.working);
  if (harness) return t("shell.health.notWorkingNamed", { name: harnessName(str(harness.name)) });
  const away = ((h.places as Row[] | undefined) ?? []).find((x) => placeState(x) === "offline");
  if (away) return t("shell.health.offlineNamed", { name: str(away.name) });
  const recall = (h.recall ?? {}) as Row;
  if (str(recall.state) === "error") return recall.answering === false ? t("shell.health.memory.silent") : t("shell.health.memory.behind", { time: lagWords(Number(recall.behind_s ?? 0)) });
  return "";
}

/** How a fault's words end where they start with a name (" offline", " not working"), else "": where room is short, the name is cut and this is not. */
export function faultEnd(said: string): string {
  return NAMED_FAULTS.map((key) => t(key, { name: "" })).find((end) => end !== "" && said.endsWith(end)) ?? "";
}
/** The faults that start with a name, in every language: what follows it is the end. */
const NAMED_FAULTS = ["shell.health.offlineNamed", "shell.health.notWorkingNamed"] as const;

/** Opens a new Home thread whose brief is the fix: its title on the chip, the full prompt folded under it. */
export function openFix(d: Diagnosis): void {
  discussBrief(fixBrief(d));
}

function FixButton(props: { subject: string; diagnosis: () => Diagnosis; onFix: (d: Diagnosis) => void }): JSX.Element {
  return (
    <button type="button" class="ib hfx" aria-label={t("shell.fix.named", { name: props.subject })} title={t("shell.fix.named", { name: props.subject })} onClick={() => props.onFix(forAgent(props.diagnosis))}>
      <Ic i="i-wrench" />
    </button>
  );
}

/**
 * One check that is not well: named from its row (a channel's name, a git account's forge and login), never by its
 * key. Its Fix says the same in its title and facts; the hub's own prompt goes to the agent folded, as it is.
 */
function CheckItem(props: { c: Row; onFix: (d: Diagnosis) => void }): JSX.Element {
  const ref = () => checkRef(props.c.of);
  const row = useRow(ref().kind, () => (ref().kind && ref().key ? ref().key : null));
  const name = () => checkName(props.c.of, row());
  const word = () => checkWord(props.c.state);
  return (
    <li class="hl bad hfl">
      <span class="n">{name()}</span>
      <span class="v">{word()}</span>
      <FixButton
        subject={name()}
        onFix={props.onFix}
        diagnosis={() => {
          const d = diagnosisOf(props.c.diagnostic, {
            title: t("shell.fix.title.state", { name: name(), state: localeNow() === "en" ? word().toLowerCase() : word() }),
            facts: [[t("shell.fix.since"), props.c.since ? hhmm(Number(props.c.since)) : ""]],
            look: t("shell.fix.look.check", { name: name() }),
          });
          const facts = checkFacts(d.facts);
          return { ...d, title: t("shell.fix.title.state", { name: name(), state: localeNow() === "en" ? word().toLowerCase() : word() }), facts: facts.length ? facts : [[t("shell.fix.state"), word()]] };
        }}
      />
    </li>
  );
}

/** The health mark's panel: the hub, each machine, each harness, each check and memory, each said in a word or two. Each one that is wrong has a Fix. */
export function HealthPanel(props: { h: Row | null | undefined; line: LinkWord; sync?: SyncProgress; onFix: (d: Diagnosis) => void; onReview?: () => void }): JSX.Element {
  const model = useModel();
  // The way the line is on now, in words (plain text: no dot, no mark): while it is open, catching up or not.
  const via = () => (status()?.line === "open" ? viaWords(status(), hubConfig()) : null);
  const recall = () => (props.h?.recall ?? {}) as Row;
  const harnesses = () => (props.h?.harnesses as Row[] | undefined) ?? [];
  const places = () => ((props.h?.places as Row[] | undefined) ?? []).filter((x) => str(x.kind) !== "hub");
  const checks = () => ((props.h?.checks as Row[] | undefined) ?? []).filter((x) => str(x.state) && str(x.state) !== "good");
  const mem = () => memoryWords(recall());
  // The desktop app's own update, once it has it in hand; and the threads its restart would stop.
  const standing = createMemo(() => inHandNow(model.workspace()));
  const me = useRow("member", () => status()?.member ?? null);
  const running = useRowsLoaded("thread", () => (standing()?.canRestart ? { kind: "thread", where: { state: "running" } } : null));
  // Letting go of the other device can take a few seconds: said on the button, which takes no second press.
  const [leaving, setLeaving] = createSignal(false);
  const again = () => {
    if (desktopMode() !== "connected") return void signInAgain(undefined, undefined, getPlatform());
    if (leaving()) return;
    setLeaving(true);
    void leaveOther();
  };
  return (
    <>
      <section class="hs" aria-label={t("common.hub")}>
        <ul>
          <li class={props.line === "Offline" || props.line === "Signed out" ? "hl bad" : "hl"} data-line={props.line}>
            <span class="n">{t("common.hub")}</span>
            <span class="v">{linkWordSaid(props.line)}</span>
            <For each={hubLines(props.line, props.sync)}>{(said) => <span class="hsy num">{said}</span>}</For>
            <Show when={showSignInAgain(props.line, signsItselfIn())}>
              <button type="button" class="btn hsi" aria-disabled={leaving() ? "true" : undefined} aria-busy={leaving() ? "true" : undefined} onClick={again}>
                {leaving() ? t("shell.health.disconnecting") : t("shell.health.signInAgain")}
              </button>
            </Show>
          </li>
          <Show when={via()}>
            <li class="hl">
              <span class="n">{t("shell.health.connection")}</span>
              <span class="v">{via()}</span>
            </li>
          </Show>
          <Show when={lowBandwidthNote(lowBandwidthRead())}>
            {(said) => (
              <li class="hl hfl" data-low-bandwidth="">
                <span class="n">{said()}</span>
                <span class="v num">{lowBandwidthFacts(lowBandwidthRead().mode, lineMs())}</span>
                <button type="button" class="btn hup" aria-label={t("shell.health.changeLowBandwidth")} onClick={() => (props.onReview?.(), go(settingsAt("devices", "connections")))}>
                  {t("common.change")}
                </button>
              </li>
            )}
          </Show>
          <Show when={status()?.hubKeyChanged}>
            <li class="hl bad">
              <span class="n">{t("shell.health.hubKey")}</span>
              <span class="v">{t("shell.health.changed")}</span>
              <button type="button" class="btn hsi" onClick={() => (props.onReview?.(), go(settingsAt("devices", "connections")))}>
                {t("common.review")}
              </button>
            </li>
          </Show>
          <Show when={rollingOut(model.workspace())}>
            {(r) => (
              <li class="hl hfl" data-updating="">
                <span class="n">Pill</span>
                <span class="v num">{plainVersion(r().target_version) ? t("shell.health.updatingTo", { version: plainVersion(r().target_version) }) : t("shell.health.updating")}</span>
                <button type="button" class="btn hup" aria-label={t("shell.health.viewUpdate")} onClick={() => (props.onReview?.(), go(settingsAt("updates")))}>
                  {t("common.view.verb")}
                </button>
              </li>
            )}
          </Show>
          {/* The desktop app's own, downloading or waiting for its restart: put in from here, by who may. */}
          <Show when={rollingOut(model.workspace()) ? null : standing()}>
            {(s) => (
              <li class="hl hfl" data-desktop-update={s().state.phase}>
                <span class="n">Pill</span>
                <span class="v num">{standingLine(s())}</span>
                <Show
                  when={mayRestart(s(), me())}
                  fallback={
                    <button type="button" class="btn hup" aria-label={t("shell.health.viewUpdate")} onClick={() => (props.onReview?.(), go(settingsAt("updates")))}>
                      {t("common.view.verb")}
                    </button>
                  }
                >
                  <button type="button" class="btn hup" data-restart onClick={() => (void pressRestart(s().at, running), props.onReview?.())}>
                    {t("shell.update.restart")}
                  </button>
                </Show>
              </li>
            )}
          </Show>
        </ul>
      </section>
      <Show when={places().length}>
        <section class="hs" aria-label={t("common.machines")}>
          <h3>{t("common.machines")}</h3>
          <ul>
            <For each={places()}>
              {(x) => (
                <li class={placeState(x) === "offline" ? "hl bad hfl" : "hl"} data-updating={placeState(x) === "updating" ? "" : undefined} data-reconnecting={placeState(x) === "reconnecting" ? "" : undefined}>
                  <span class="n">{str(x.name)}</span>
                  <span class="v">{placeWords(x)}</span>
                  <Show when={placeState(x) === "offline"}>
                    <FixButton
                      subject={str(x.name) || t("shell.fix.thisMachine")}
                      onFix={props.onFix}
                      diagnosis={() =>
                        diagnosisOf(x.diagnostic, {
                          title: t("shell.fix.title.offline", { name: str(x.name) || t("shell.fix.aMachine") }),
                          facts: [[t("shell.fix.offlineSince"), x.away_since ? hhmm(Number(x.away_since)) : ""]],
                          look: t("shell.fix.look.machine", { name: str(x.name) || t("shell.fix.thatMachine") }),
                        })
                      }
                    />
                  </Show>
                </li>
              )}
            </For>
          </ul>
        </section>
      </Show>
      <Show when={harnesses().length}>
        <section class="hs" aria-label={t("common.harnesses")}>
          <h3>{t("common.harnesses")}</h3>
          <ul>
            <For each={harnesses()}>
              {(x) => (
                <li class={x.working ? "hl" : "hl bad hfl"}>
                  <span class="n">
                    <Pg harness={str(x.name)} />
                    {harnessName(str(x.name))}
                  </span>
                  <span class="v">{x.working ? t("shell.health.working") : t("shell.health.notWorking")}</span>
                  <Show when={!x.working}>
                    <FixButton
                      subject={harnessName(str(x.name))}
                      onFix={props.onFix}
                      diagnosis={() =>
                        diagnosisOf(x.diagnostic, {
                          title: t("shell.fix.title.notWorking", { name: harnessName(str(x.name)) }),
                          facts: [[t("shell.fix.why"), plainWords(x.why, "")]],
                          look: t("shell.fix.look.harness", { name: harnessName(str(x.name)) }),
                        })
                      }
                    />
                  </Show>
                  <Show when={!x.working && plainWords(x.why, "")}>{(why) => <span class="hwy">{why()}</span>}</Show>
                </li>
              )}
            </For>
          </ul>
        </section>
      </Show>
      <Show when={checks().length}>
        <section class="hs" aria-label={t("shell.health.checks")}>
          <h3>{t("shell.health.checks")}</h3>
          <ul>
            <For each={checks()}>{(c) => <CheckItem c={c} onFix={props.onFix} />}</For>
          </ul>
        </section>
      </Show>
      <Show when={recall().known}>
        <section class="hs" aria-label={t("common.memory")}>
          <ul>
            <li class={mem().bad ? "hl bad hfl" : "hl"} data-recall={str(recall().state) || undefined}>
              <span class="n">{t("common.memory")}</span>
              <span class="v num">{mem().word}</span>
              <Show when={mem().bad}>
                <FixButton
                  subject={t("common.memory")}
                  onFix={props.onFix}
                  diagnosis={() =>
                    diagnosisOf(recall().diagnostic, {
                      title: recall().answering === false ? t("shell.fix.title.memorySilent") : t("shell.fix.title.memoryBehind", { time: lagWords(Number(recall().behind_s ?? 0)) }),
                      facts: [
                        [t("shell.fix.behind"), lagWords(Number(recall().behind_s ?? 0))],
                        [t("common.waiting"), String(Number(recall().pending ?? 0))],
                        [t("shell.fix.notRead"), String(Number(recall().failed ?? 0))],
                        [t("shell.fix.error"), plainWords(recall().error, "")],
                      ],
                      look: t("shell.fix.look.memory"),
                    })
                  }
                />
              </Show>
            </li>
          </ul>
        </section>
      </Show>
    </>
  );
}

/** The rollout of Pill to its machines under way now: null once paused, stopped or over (Updates says those). */
const rollingOut = (ws: Row | undefined): FleetRollout | null => {
  const { rollout } = updateFields(ws);
  return rollout?.state === "rolling" ? rollout : null;
};

/** The desktop app's own update while it has it in hand (`desktopStanding.ts`): null for one only available, or that failed. */
const inHandNow = (ws: Row | undefined): DesktopStanding | null => {
  const s = desktopStanding(ws);
  return inHand(s) ? s : null;
};

/** That rollout in a few calm words; null with none. */
const updatingNote = (r: FleetRollout | null): string | null => {
  if (!r) return null;
  const to = plainVersion(r.target_version);
  return to ? t("shell.health.updatingPillTo", { version: to }) : t("shell.health.updatingPill");
};

/**
 * The health and the member, as the sidebar's foot, the phone's dock (More's dot) and the More sheet all say them: one
 * source, so the three never disagree. `well` is false while the line is down or the hub says a part is not working;
 * `faultText` is what is wrong in a few words; `note` the calm words while the line is settling, else while Pill updates
 * or waits for the restart that does,
 * else while a slow line is spared (`low`, those words alone).
 */
export function useHealthSummary() {
  const health = useHealth();
  const sync = useSync();
  const line = () => sync().word;
  // The member's own row, never the first of the workspace's: every member's row syncs (P2-5).
  const me = useRow("member", () => status()?.member ?? null);
  const memberName = () => str(me()?.name) || t("common.you");
  // The hub now says another key: nothing goes until the person decides, whatever else the line says.
  const keyChanged = () => !!status()?.hubKeyChanged;
  const well = () => {
    if (keyChanged()) return false;
    const down = lineFault(line());
    if (down !== null) return down === "";
    const h = health();
    return !h || h.well !== false;
  };
  const faultText = () => (keyChanged() ? t("shell.health.hubKeyChanged") : fault(health(), line()));
  // Calm words while the line is not settled (connecting, syncing, reconnecting): never a fault's. A returning
  // device's quick reconnect and catch-up say nothing (`lingering` waits a moment before they are said).
  const model = useModel();
  // Pill rolls out to its machines, or its desktop app has an update in hand, with no fault and no line to say first: the
  // foot's icon says so too. Never a fault: an update that waits for a restart is as well as can be.
  const updating = () => (well() && !sync().lingering ? (updatingNote(rollingOut(model.workspace())) ?? (standingLine(inHandNow(model.workspace())) || null)) : null);
  // What loads by itself is held on a slow line: never a fault (`well`), and said only where nothing else is.
  const spared = () => (sync().lingering ? null : lowBandwidthNote(lowBandwidthRead()));
  const note = () => healthNote({ well: well(), syncing: sync().lingering ? lineNote(sync().word, sync().progress) : null, updating: updating(), low: spared() });
  const low = () => (note() !== null && note() === spared() ? note() : null);
  return { health, sync, line, well, faultText, note, updating, low, memberName };
}

/** The listed routines that are on and whose last runs failed: what marks the Routines row (16a). */
export function failingRoutines(listed: Row[], runs: Row[]): Row[] {
  return listed.filter((r) => r.state === "on" && failing(runsOf(runs, str(r.id))));
}

/**
 * How many of Home's own routines (outside projects, as Home's Routines screen lists them) are failing: the Routines
 * row's mark at Home, said where the phone's Home draws no such row (the dock's More and its sheet).
 */
export function useHomeRoutinesFailed(): Accessor<number> {
  const all = useRows("routine", () => ({ kind: "routine", where: {} as Record<string, Json> }));
  const runs = useRows("run", () => ({ kind: "run" }));
  return createMemo(() => failingRoutines(all().filter((r) => listedRoutine(r, null)), runs()).length);
}

/** What `useHealthSummary` gives: handed down (the dock to its More sheet) so one subtree reads it once. */
export type HealthSummary = ReturnType<typeof useHealthSummary>;

export function Foot(): JSX.Element {
  const { health, sync, line, well, faultText, note, updating, low, memberName: name } = useHealthSummary();
  const [open, setOpen] = createSignal(false);
  return (
    <div class="sft">
      {/* The metered sessions, a row of their own right above the member and the health mark (NI-P4). */}
      <SessionChromeSlot at="side" />
      <button type="button" class="wsb" aria-label={t("shell.side.whoSettings", { name: name() })} aria-current={place().screen.kind === "settings-page" ? "page" : undefined} onClick={() => go(settingsAt())}>
        <span class="pic ltr" aria-hidden="true">
          {name()[0]?.toUpperCase()}
        </span>
        <span class="one">{name()}</span>
      </button>
      <Popover open={open()} onOpenChange={(o: boolean) => setOpen(o)}>
        {/* An icon, inline beside the member: never a row of words above it. A fault turns the pulse red; its words,
            and the sync's calm ones, are in the title and the label (the active header says the sync, once). Low
            bandwidth alone is said beside it: no header says it, and it can hold for hours. */}
        <PopoverTrigger class={!well() ? "hm bad" : note() ? "hm sync" : "hm"} aria-label={!well() ? t("shell.health.said", { what: faultText() }) : note() ? t("shell.health.said", { what: note()! }) : t("shell.health.saidWell")} title={!well() ? faultText() : note() ? note()! : t("shell.health.allWell")}>
          <Show when={low()}>{(said) => <span class="fw2">{said()}</span>}</Show>
          <Ic i={updating() ? "i-dl" : "i-pulse"} class={!well() ? "ic fi" : undefined} />
        </PopoverTrigger>
        <PopoverContent class={phone() ? "hp upop pksh" : "hp upop"} aria-label={t("shell.health.health")} anchor=".sft" side="top" align="start" sideOffset={4} alignOffset={8} collisionPadding={8}>
          <HealthPanel h={health()} line={line()} sync={sync().progress} onFix={(d) => (setOpen(false), openFix(d))} onReview={() => setOpen(false)} />
        </PopoverContent>
      </Popover>
    </div>
  );
}
