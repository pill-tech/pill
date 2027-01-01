// Needs you in Focus (Asks v2, slice 4; owner, 8 Dec 2026): one thing fills the main column at a time, this list or one
// open ask (`AskView`, at the ask's own address). Two groups, Blocking and Non-blocking, five rows each before "Show
// all"; no Recommended group and no batch. A row is the ask and who raised it, with the answer its tick would send
// (`rowAnswer.ts`), or grey words saying why nothing is ready. A row opens the ask; its tick answers it as it prints;
// a drag across ticks answers every one it crosses, the access requests above them included (`inboxSweep.ts`), passing
// over an ask that sends something out or cannot be undone ("One at a time"). A press on a tick counts only once its row
// had been in its place for a while: a moment after the member's own answer moved it, longer when it moved by itself. In a
// window wide enough for the reading pane, the first thing that waits opens beside the list as the Inbox is come to
// (`inboxVisit.ts`).

import { inboxBeside, inboxWide } from "../shell/inboxSplit";
import { shownScreen } from "../shell/shownPlace";
import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import { madeAt } from "../seen";
import { Portal } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { useListLoaded, usePage, useRow, useRowsLoaded } from "../sync";
import type { PageHandle } from "../sync";
import { go, phone, place } from "../route";
import { ago, folded as foldOf } from "../kit/say";
import { Ic, ProjectIcon, cap, str } from "../ui";
import { SnoozeMenu, ThreadActions, presets, restore, snoozeSaid, snoozedUntil, wakeLabel } from "../shell/settle";
import { SwipeLead, swipeLeadFull } from "../kit/SwipeLead";
import { AskMoreMenu } from "./DismissAsk";
import { RowCarries, RowChooser, choicesNow, pickFromRow } from "./RowChooser";
import { pickSays, rowWho, unnamedWho } from "./rowChoices";
import { askPopoutTarget, canOpenNewWindow, isPopoutWindow, openInNewWindow, takePopoutClick } from "../shell/popout";
import { ScreenTrail } from "../shell/ScreenTrail";
import { swipeable } from "../shell/swipe";
import { wakeNow } from "../shell/wake";
import { ShownOnce } from "./ShownOnce";
import { rowRewrites } from "./held";
import { answerOf, answerRows, answering, nameAsksWith } from "./answerRows";
import { outsideOrDeleting } from "./quick";
import { canRecallAnswer } from "./recall";
import { CONNECT_ROW, CUA_ROW, PLUGIN_ROW, SECRET_ROW, SHARE_ROW, cuaRowWords, sweepWords } from "./rowAnswer";
import { CARD_SAVE_ROW, UNLOCK_ROW } from "./vaultLocked";
import { askMachineNode } from "../cua/access";
import { revalidatePages } from "./pageCache";
import { askPageIds } from "./askReviewNotes";
import { askKey, neverSwept, reqKey } from "./sweepApprove";
import { createInboxSweep, sweepableTick } from "./inboxSweep";
import type { InboxSweep } from "./inboxSweep";
import { createReflow } from "../shell/spatialTransition";
import { keepListScroll } from "../shell/listScroll";
import { SHOWN, advanced, forgetRow, groupsOf, isFolded, moved, nearestIn, queueIds, rememberNotices, rememberQueue, rowToFocus, rowsUnmeasured, setFold, showWhole, shownWhole } from "./focusQueue";
import type { Group } from "./focusQueue";
import { ProjectTag } from "./Provenance";
import { fromChannel } from "./AskOrigin";
import { listedNotice, listedNoticesHeld, noticeLead } from "./rowAnswer";
import { openAsk, switchesBeside } from "./openAsk";
import { mayOpenFirst, opensFirst, visitDecided } from "./inboxVisit";
import { byHand } from "./byHand";
import { clearReviewQueue, exitReviewQueue, isQueueActedOn, isReviewQueueActive, isReviewQueueCompleted, registerReviewQueueSource, reviewQueue, startReviewQueue } from "./reviewQueue";
import { otherAnswer } from "./setupPush";
import { ReviewQueueComplete } from "./ReviewQueueBar";
import { AllClear } from "./AllClear";
import { useAllClear } from "./cleared";
import { announce } from "../shell/Announcer";
import { arriveFrom, handingOver } from "../kit/handoff";
import { noticePinModel, noticePinsKey, pinsComing } from "./askPin";
import { EMPTY_SETTLE_MS, noticePreviewParts, noticesCounted } from "./mobileInbox";
import type { InboxTab } from "./mobileInbox";
import { NoticeDetailSheet, useNoticeFrom, useNoticePins } from "./NoticeDetailSheet";
import { noticeAttachLine, noticeLinks, noticePrimaryLink } from "./noticeAttachments";
import { dropNotices, heldNotices, nameNoticesWith, noticeAbout } from "./noticeDismiss";
import { newDeviceLine, useNewDevice } from "./NewDeviceCard";
import { useNotDismissable } from "./SignOutNewDevice";
import { useNoticeProject } from "./noticeProject";
import { AccessRequestGroup, answerRequests, answeringRequests, inboxRequests } from "../settings/integrations/AccessRequestCard";
import { MobileInbox } from "./MobileInbox";
import { HistoryLink } from "./HistoryLink";
import { InboxScopePicker } from "./InboxScopePicker";
import { HOME_SCOPE, inboxPlace, inboxScopeOf, isHomeScope, matchesInboxScope } from "./inboxScope";
import type { InboxScopeId } from "./inboxScope";
import { integrationRows, useCatalog, useMachines } from "../settings/integrations/api";
import { grantUndoable } from "../settings/integrations/grantLane";
import "../design/asks-focus.css";
import "../design/ask-gist.css";
import "./inbox-rows.css";
import { gistOf, titleOf } from "./gist";
import { spendAmount } from "./Questions";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import { useViews } from "../views/data";
import { pageAttribution, viaWords } from "../views/model";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";
import { factGap, joinFacts, labelled } from "../i18n/join";

const behind = (a: Row) => Number(a.behind ?? 0);
/** Most the Inbox waits for its first page of notices (a working set's older ones) before it counts what it holds. */
const FIRST_PAGE_GRACE_MS = 4000;
/** How long, at most, the wide list's first frame waits for its notices to be read, so its asks are never seen to jump. */
const PARTS_WAIT_MS = 100;

/** A group shows five rows and "Show N more"; the button never hides a single row, so a group of six shows whole. */
const LEAST = 2;

/** One row: the pal and the question, the answer its tick sends (or why none), who asked, what waits on it. */
function AskRowItem(props: {
  ask: Row;
  /** The last look a row of this project was seen by (`""`: Home). */
  before: (project: string) => number;
  showProject: boolean;
  cursor: boolean;
  swept: boolean;
  passed: boolean;
  away?: "snoozed" | "settled";
  onTickDown: (e: PointerEvent) => void;
  onTick: (e: MouseEvent) => void;
}): JSX.Element {
  const m = useModel();
  const a = () => props.ask;
  const id = () => str(a().id);
  const each = () => m.askThreads().get(str(a().thread));
  const role = useRow("role", () => str(each()?.role) || null);
  // An ask a View raised is the View's (Sidebar Pages S4): no thread, no role, its title said instead.
  const views = useViews();
  const viaPage = () => pageAttribution(a().raised as Row | null | undefined, views());
  const who = () => (viaPage() ? viaWords(viaPage()!.title) : cap(str(role()?.name)) || (each()?.project ? "Hive" : ""));
  const pid = () => m.projectOf(a());
  const proj = () => m.projects().find((p) => str(p.id) === pid());
  /** The ask in a window of its own (Wave N3). */
  const popout = () => askPopoutTarget(id(), pid() || null, str(a().title));
  const wake = () => snoozedUntil(each(), wakeNow());
  const thread = () => str(a().thread);
  const threadName = () => str(each()?.title) || str(a().title);
  const settled = () => props.away === "settled";
  /** Its thread pinned now; unknown (no Pin offered) until the thread's row has come, so Undo never unpins a pin. */
  const pinnedNow = (): boolean | undefined => (each() ? each()?.pinned === true : undefined);
  /** A long swipe left on an open ask's row: its thread snoozed by Snooze's first preset, said with Undo. */
  const snoozeFirst = () => {
    const p = presets(Date.now())[0];
    if (p && thread()) snoozeSaid([thread()], p.until, threadName());
  };
  // The pages the ask shows, read again when the last read is older than the ask: the row draws none of them, and its
  // answer counts their notes as they are now.
  createEffect(
    () => (settled() ? null : ([askPageIds(a()), Number(a().rev ?? 0)] as const)),
    (got) => {
      if (got) revalidatePages(got[0], got[1]);
    },
  );
  // A part read before and rewritten while it was drawn nowhere is marked as its own draw would (`held.ts`).
  createEffect(
    () => (settled() ? null : ([a(), Number(a().rev ?? 0)] as const)),
    (got) => {
      if (got) rowRewrites(got[0]);
    },
  );
  const ans = createMemo(() => (settled() ? null : answerOf(a())));
  // Computer use to set up: the machine it is on, named where the answer would be.
  const cuaMachine = useRow("node", () => {
    const r = ans();
    return r && !r.ok && r.why === CUA_ROW() ? askMachineNode(a()) || null : null;
  });
  const ready = () => {
    const r = ans();
    return r && r.ok ? r : null;
  };
  // What the answer it offers does, under the title (`gist.ts`): the row can be decided from the list. A Settled row is
  // decided; it says its thread instead.
  // Its one question's answers, changed from the row: the pill is then a button of its own, beside the row's.
  const choices = createMemo(() => (settled() ? null : choicesNow(a())));
  const gist = createMemo(() => (settled() ? "" : pickSays(choices()) ?? gistOf(a(), spendAmount)));
  const updated = () => ((a().updates as unknown[] | undefined) ?? []).length > 0;
  const waiting = () => updated() || behind(a()) > 0;
  // A Snoozed row says when its thread wakes, after who asked.
  const l2 = () => joinFacts([rowWho(who() || (props.showProject || wake() ? "" : unnamedWho(a(), each(), settled())), props.showProject), wake() ? t("asks.until", { time: wakeLabel(wake()!, wakeNow()) }) : ""].filter(Boolean));
  // When it reached the member (`surfaced_at`), as the list orders it; a row an older hub wrote: when it was raised.
  const when = () => ago(Number(a().surfaced_at ?? (a().raised as Row | undefined)?.at ?? 0) || null);
  let fromTick = false;
  // A Settled row dismissed leaves the list: the keyboard goes to the next Settled row's More, else the one before,
  // else the screen's heading, never to the page itself. Noted as its question opens, before the row goes.
  let neighbours: string[] = [];
  const noteNeighbours = () => {
    const rows = [...document.querySelectorAll<HTMLElement>(".main.akn li.akd-st")].map((li) => li.dataset.askId ?? "");
    const at = rows.indexOf(id());
    neighbours = at < 0 ? [] : [...rows.slice(at + 1), ...rows.slice(0, at).reverse()];
  };
  const focusNeighbour = () =>
    requestAnimationFrame(() => {
      for (const n of neighbours) {
        const more = document.querySelector<HTMLElement>(`.main.akn li.akd-st[data-ask-id="${CSS.escape(n)}"] .akd-more`);
        if (more) return more.focus({ preventScroll: true });
      }
      document.querySelector<HTMLElement>(".main.akn h1")?.focus({ preventScroll: true });
    });
  // Restore thread: the row leaves Settled once the hub has the thread back, taking the More the menu gave the
  // keyboard back to. Then the keyboard goes to the next Settled row's More, else the restored ask's row where it now
  // stands, else the screen's heading; never left on the page, and never taken from a control the member went to.
  const focusAfterRestore = (answer: Promise<unknown>) => {
    const me = id();
    const end = performance.now() + 8000;
    const look = () => {
      if (document.querySelector(`.main.akn li.akd-st[data-ask-id="${CSS.escape(me)}"]`)) {
        if (performance.now() < end) requestAnimationFrame(look);
        return;
      }
      const at = document.activeElement;
      if (at && at !== document.body) return;
      for (const n of neighbours) {
        const more = document.querySelector<HTMLElement>(`.main.akn li.akd-st[data-ask-id="${CSS.escape(n)}"] .akd-more`);
        if (more) return more.focus({ preventScroll: true });
      }
      const row = document.querySelector<HTMLElement>(`.main.akn li[data-ask-id="${CSS.escape(me)}"] > button.ar`);
      (row ?? document.querySelector<HTMLElement>(".main.akn h1"))?.focus({ preventScroll: true });
    };
    void answer.then(
      () => requestAnimationFrame(look),
      () => undefined,
    );
  };
  // ⌘⇧Click (Ctrl+Shift+Click): its own window, never opened here as well.
  const open = (e: MouseEvent) => void (takePopoutClick(e, popout) || openAsk(id()));
  return (
    <li
      data-ask-id={id()}
      class={{ akr: true, swr: !!thread(), tk: !!ready(), "akd-st": settled(), swept: props.swept, pass: props.passed, cur: props.cursor, "akr-op": openBeside() === id(), "akr-cs": !!choices() }}
      ref={(li: HTMLLIElement) => {
        li.addEventListener("pointerdown", (e) => (fromTick = !!(e.target as Element | null)?.closest?.(".apr, .akd-more, .akr-ch")), true);
        // An ask's row never settles its thread: a long swipe left brings a settled thread back, or snoozes an open one
        // by Snooze's first preset; a long swipe right pins it (its leading actions, `SwipeLead`).
        swipeable(li, {
          off: () => !thread() || fromTick || props.swept,
          full: () => (settled() ? restore(thread()) : snoozeFirst()),
          fullLead: () => (settled() ? undefined : swipeLeadFull({ thread: thread(), name: threadName(), pinned: pinnedNow(), row: each(), canRead: false })),
        });
      }}
    >
      {/* One grid a row (N3): the project's mark, the title (cut first), what waits, the answer, who asked, the time. */}
      <button type="button" class={{ ar: true, akr: true, nw: madeAt(a()) > props.before(pid()), gs: !!gist() }} data-ask={id()} onClick={open}>
        {/* Always draw the project (or Home) icon so rows keep their leading mark in both Home and project Inboxes. */}
        <span class="akr-pi" aria-hidden="true">
          <Show when={pid()} fallback={<Ic i="i-home" class="ic s" />}>
            <ProjectIcon name={str(proj()?.name) || "Project"} icon={proj()?.icon} class="akp-i" />
          </Show>
        </span>
        <span class={{ l1: true, "akr-t": true, wt: waiting() }}>
          <span class="pal-t">
            <bdi>{titleOf(a())}</bdi>
          </span>
          <Show when={madeAt(a()) > props.before(pid())}>
            <span class="sr">{t("asks.newSr")}</span>
          </Show>
          {/* What waits on it stands with the name it is about, on its baseline: a cell of its own stood on neither line. */}
          <Show when={waiting()}>
            <span class="akr-wt num">
              {/* One isolate for all it says, so right to left it still reads "Updated, 3 behind". */}
              <bdi>
                <Show when={updated()}>{t("asks.updated")}</Show>
                <Show when={updated() && behind(a()) > 0}>{", "}</Show>
                <Show when={behind(a()) > 0}>{t("asks.behind", { n: behind(a()) })}</Show>
              </bdi>
            </span>
          </Show>
        </span>
        <Show when={gist()}>
          <span class="akr-g">
            <bdi>{gist()}</bdi>
          </span>
        </Show>
        {/* Where the row offers other answers, the pill is a button of its own, beside this one (`RowChooser`). */}
        <Show when={!choices()}>
          <Show
            when={ready()}
            fallback={
              <span class="akr-an akr-no">
                {(() => {
                  // A Settled row names its thread where the answer would be: both of its actions are about that thread.
                  if (settled()) return thread() && str(each()?.title) ? t("asks.inThread", { thread: str(each()?.title) }) : "";
                  const r = ans();
                  if (r && !r.ok && r.why === SECRET_ROW())
                    return (
                      <>
                        <Ic i="i-key" class="ic s akr-key" />
                        {SECRET_ROW()}
                      </>
                    );
                  // A sign-in to make: on the ask, or answered by itself once a check passes; never by a tick.
                  if (r && !r.ok && r.why === CONNECT_ROW())
                    return (
                      <>
                        <Ic i="i-lock" class="ic s akr-key" />
                        {CONNECT_ROW()}
                      </>
                    );
                  // What the Vault password answers: typed on the ask, never by a tick.
                  if (r && !r.ok && r.why === UNLOCK_ROW())
                    return (
                      <>
                        <Ic i="i-lock" class="ic s akr-key" />
                        {UNLOCK_ROW()}
                      </>
                    );
                  // A vault card to save on file: its risk is read on the ask, never allowed by a tick.
                  if (r && !r.ok && r.why === CARD_SAVE_ROW())
                    return (
                      <>
                        <Ic i="i-card" class="ic s akr-key" />
                        {CARD_SAVE_ROW()}
                      </>
                    );
                  // A card to share as a public link: its terms are read on the ask, never allowed by a tick.
                  if (r && !r.ok && r.why === SHARE_ROW())
                    return (
                      <>
                        <Ic i="i-link" class="ic s akr-key" />
                        {SHARE_ROW()}
                      </>
                    );
                  // A plugin of the member's own to approve: what it may do is read on the ask, never passed by a tick.
                  if (r && !r.ok && r.why === PLUGIN_ROW())
                    return (
                      <>
                        <Ic i="i-plugin" class="ic s akr-key" />
                        {PLUGIN_ROW()}
                      </>
                    );
                  // Computer use to set up on a machine: answered by itself once it is ready, never by a tick.
                  if (r && !r.ok && r.why === CUA_ROW())
                    return (
                      <>
                        <Ic i="i-laptop" class="ic s akr-key" />
                        {cuaRowWords(str(cuaMachine()?.name))}
                      </>
                    );
                  return r && !r.ok ? r.why : "";
                })()}
              </span>
            }
          >
            {(r) => (
              <span class={{ "akr-an": true, "is-mk": !!r().own }}>
                <span class="akr-a1">
                  <span class="rt">{r().says[0]}</span>
                  <Show when={r().says.length > 1}>
                    <span class="akr-x num">
                      <bdi>+{r().says.length - 1}</bdi>
                    </span>
                  </Show>
                </span>
                <RowCarries answer={r()} />
                <Show when={props.passed}>
                  <span class="akr-x akr-solo">{t("asks.oneAtATime")}</span>
                </Show>
              </span>
            )}
          </Show>
        </Show>
        {/* Who asked: the project, then the role ("Atlas, Workhorse"); a project's own list says the role alone. */}
        <span class="l2">
          {/* The project and the role in their own order on a right-to-left page ("Cobalt, Hive", never "Hive ,Cobalt"):
              one isolate whose direction their words decide, standing on the line's start edge. */}
          <span class="akr-by" dir="auto">
            <Show when={props.showProject}>
              <ProjectTag project={pid() || null} />
              <Show when={l2()}>
                <span class="akr-c">{factGap()}</span>
              </Show>
            </Show>
            <span class="akr-who">{l2()}</span>
          </span>
        </span>
        <span class="akr-at num">
          <bdi>{when()}</bdi>
        </span>
      </button>
      {/* The answer, beside the tick that sends it: pressed, the others. The room round it is the row's own, as it is round
          an answer that is no button: a pointer there opens the ask (the keyboard has the row's button). */}
      <Show when={choices()}>
        {(c) => (
          <span class="akr-chw" onClick={(e: MouseEvent) => (e.target === e.currentTarget || !!(e.target as Element).closest(".akr-mk")) && open(e)}>
            <Show when={ready()}>{(r) => <RowCarries answer={r()} />}</Show>
            <RowChooser ask={a()} choices={c()} title={str(a().title)} disabled={answering().has(id())} />
          </span>
        )}
      </Show>
      {/* Swiped right: Pin and Unread for the ask's thread (never on a Settled row). */}
      <Show when={thread() && !settled()}>
        <SwipeLead thread={thread()} name={threadName()} pinned={pinnedNow()} row={each()} canRead={false} />
      </Show>
      <Show when={thread()}>
        <Show when={!settled()} fallback={<ThreadActions id={thread()} project={pid() || null} name={threadName()} wake={wake()} settled />}>
          <span class="ra">
            {/* Its own window (Wave N3), first in the strip: a mouse's on the row's hover or focus, a finger's always. */}
            <Show when={canOpenNewWindow()}>
              <button type="button" class="u-ib ib akr-pop" aria-label={t("asks.openWindowWhat", { title: str(a().title) })} title={t("asks.openWindow")} onClick={() => void openInNewWindow(popout())}>
                <Ic i="i-open" class="ic s" />
              </button>
            </Show>
            <SnoozeMenu thread={thread()} until={wake() ?? null} label={t("asks.snoozeWhat", { name: threadName() })} tile />
          </span>
        </Show>
      </Show>
      {/* A Settled row's More, in the tick's slot: "Restore thread", a rule, "Dismiss ask", as its thread will not come
          back to it by itself. */}
      <Show when={settled()}>
        <AskMoreMenu ask={a()} thread={each()} role={role()} settled restore={thread() || undefined} label={t("asks.moreWhat", { title: str(a().title) })} onOpen={noteNeighbours} onDone={focusNeighbour} onRestore={focusAfterRestore} focuses={() => true} />
      </Show>
      <Show when={ready()}>
        {(r) => (
          <button
            type="button"
            class="u-ib ib apr"
            data-hold=""
            ref={(el: HTMLButtonElement) => sweepableTick(el)}
            aria-label={labelled(r().label, str(a().title))}
            title={r().label}
            disabled={answering().has(id())}
            onPointerDown={(e) => props.onTickDown(e)}
            onClick={(e) => props.onTick(e)}
          >
            <Ic i="i-check" class="ic s" />
          </button>
        )}
      </Show>
    </li>
  );
}

function GroupList(props: {
  where: string | null;
  group: Group | { k: string; title: string; asks: Row[] };
  open: boolean;
  /** The last look a row of this project was seen by (`""`: Home). */
  before: (project: string) => number;
  showProject: boolean;
  cursor: string | null;
  sweep: InboxSweep;
  away?: "snoozed" | "settled";
}): JSX.Element {
  const k = () => props.group.k;
  const folded = () => isFolded(props.where, k(), !props.open);
  const all = () => shownWhole(props.where, k());
  const fold = () => foldOf(props.group.asks.length, all(), SHOWN, LEAST);
  const shown = () => props.group.asks.slice(0, fold().shown);
  const id = () => `g-${k()}`;
  return (
    <section class="gp" aria-labelledby={`${id()}-h`} data-group={k()}>
      <h2 id={`${id()}-h`}>
        <button type="button" class="fw" aria-expanded={folded() ? "false" : "true"} aria-controls={id()} onClick={() => setFold(props.where, k(), !folded())}>
          <Ic i="i-chev" class="ic s" />
          <span class="one">
            {props.group.title}
            <span class="q num">{props.group.asks.length}</span>
          </span>
        </button>
      </h2>
      <Show when={!folded()}>
        <div id={id()}>
          <ul class="al akrl" data-reflow="">
            <For each={shown()} keyed={(a) => str(a.id)}>
              {(a) => (
                <AskRowItem
                  ask={a()}
                  before={props.before}
                  showProject={props.showProject}
                  cursor={props.cursor === str(a().id)}
                  swept={props.sweep.swept().has(askKey(str(a().id)))}
                  passed={props.sweep.passed().has(askKey(str(a().id)))}
                  away={props.away}
                  onTickDown={(e) => props.sweep.down(askKey(str(a().id)), e)}
                  onTick={(e) => props.sweep.tick(askKey(str(a().id)), e)}
                />
              )}
            </For>
          </ul>
          <Show when={fold().hidden > 0}>
            <button type="button" class="lk sa num" onClick={() => showWhole(props.where, k())}>
              {t("asks.showN", { n: fold().hidden })}
            </button>
          </Show>
        </div>
      </Show>
    </section>
  );
}

// ---- Notices (section 7.4): what an agent or a project tells the member and does not ask ----

// What a dismissed notice waits on (its toast, its Undo, the send) is `noticeDismiss.ts`'s, shared with a notice's own screen.
export { NOTICE_NOT_DISMISSED, dismissNotice } from "./noticeDismiss";


/**
 * One notice, as the phone's row reads it (owner, 16 Dec 2026): its title and one quiet line of the rest of its words,
 * plain, never its markdown drawn in the list; what it carries, when it delivers files or links, as one line under them
 * (the first file's name, else the first link's, then short tokens: `Rev 6, delivered`, `+2 more`, `3 links`), never a
 * file itself. The whole row is one button: it opens a notice that delivers files in Notice Focus, or any other (links
 * alone too) whole in its sheet (`NoticeDetailSheet`, with its links, Open thread and Dismiss). Who sent it and when stand on the asks' own columns; Dismiss
 * stands where a tick does.
 */
function NoticeRow(props: { where: InboxScopeId; notice: Row; project: string; showProject: boolean; before: (project: string) => number; cursor: boolean; /** Not given: not this device's to dismiss (`useNotDismissable`). */ onDismiss?: (id: string) => void; onRead: (id: string) => void }): JSX.Element {
  const m = useModel();
  const n = () => props.notice;
  const id = () => str(n().id);
  // Its project, as the list files it (`noticeProject`): the mark and a project's own Inbox agree.
  const pid = () => props.project;
  const proj = () => m.projects().find((p) => str(p.id) === pid());
  // Who sent it, in the phone's and the sheet's words (`useNoticeFrom`): Pill, A member, an outside name.
  const from = useNoticeFrom(n, pid, () => props.showProject, true);
  // Its first line, and the rest as plain words (`noticePreviewParts`, as the phone's row).
  const parts = createMemo(() => noticePreviewParts(str(n().text)));
  // New since the member last looked: its revision against the look's, as an ask's is.
  const fresh = () => madeAt(n()) > props.before(pid());
  // Its files, read with every other row's in one go (again when its row says they moved), and its links: one line for
  // them, never a file drawn in the list.
  const pins = useNoticePins(id, () => noticePinsKey(n()));
  const pin = () => pins()?.[0] ?? null;
  // Whether it delivers files, known from its row before they are read: opened at once, it never opens without them.
  const hasPins = () => !!pin() || pinsComing(n());
  // The one link a notice is for is not said here: the row opens the notice, which has it as its first action.
  // A new device's notice says its device there, in place of the sentence about it.
  const device = useNewDevice(n);
  const att = createMemo(() => {
    const d = device();
    return d ? newDeviceLine(d) : noticeAttachLine({ files: pins(), links: noticePrimaryLink(n()) ? [] : noticeLinks(n()), cardWord: pin() ? noticePinModel({ pin: pin()! }).cardWord : "" });
  });
  // With the reading pane, every notice opens beside the list, in the Inbox shown; else one with files on its own
  // screen and any other in its sheet.
  // Beside the list, over whatever was open there (`switchesBeside`): closing it and then Back leaves the Inbox.
  const open = () => (inboxWide() && !phone() ? go(inboxPlace(inboxScopeOf(place()), { notice: id() }), switchesBeside(inboxScopeOf(place())) ? { replace: true } : undefined) : hasPins() ? go(inboxPlace(isHomeScope(props.where) ? props.where : pid() || null, { notice: id() })) : props.onRead(id()));
  return (
    <li class={{ akr: true, akno: true, nw: fresh(), cur: props.cursor, "akr-op": openBeside() === id() }} data-notice-id={id()}>
      <button type="button" class="ar akno-face" data-notice={id()} onClick={open}>
        <span class="akr-pi" aria-hidden="true">
          <Show when={pid()} fallback={<Ic i="i-home" class="ic s" />}>
            <ProjectIcon name={str(proj()?.name) || "Project"} icon={proj()?.icon} class="akp-i" />
          </Show>
        </span>
        <span class="akno-w">
          <span class="akno-t">
            <bdi>{parts().title || noticeLead(n())}</bdi>
            <Show when={fresh()}>
              <span class="sr">{t("asks.newSr")}</span>
            </Show>
          </span>
          <Show when={!device() && parts().preview}>
            <span class="akno-pv">
              <bdi>{parts().preview}</bdi>
            </span>
          </Show>
          <Show when={att()}>
            {(a) => (
              <span class="akno-att" data-device={device() ? "" : undefined}>
                <Ic i={a().icon} class="ic s akno-att-i" />
                <span class="akno-att-n">{a().name}</span>
                <Show when={a().meta}>
                  <span class="akno-att-s">
                    <bdi>{a().meta}</bdi>
                  </span>
                </Show>
                {/* A file opens on its own; the device is only what the row itself opens, so no arrow of its own. */}
                <Show when={!device()}>
                  <Ic i="i-chev" class="ic s akno-att-c" />
                </Show>
              </span>
            )}
          </Show>
        </span>
        <span class="l2">
          <span class="akr-who">
            <bdi>{from.who()}</bdi>
          </span>
        </span>
        <span class="akr-at num">
          <bdi>{ago(Number(n().at ?? 0) || null)}</bdi>
        </span>
      </button>
      <Show when={props.onDismiss}>
        {(dismiss) => (
          <button type="button" class="u-ib ib akno-x" aria-label={t("asks.dismissNotice", { notice: noticeLead(n()) })} title={t("asks.w.dismiss")} data-k={`x-${id()}`} onClick={() => dismiss()(id())}>
            <Ic i="i-x" class="ic s" />
          </button>
        )}
      </Show>
    </li>
  );
}

/** The Notices group's head, else the screen's heading: where the keyboard goes when no notice is left beside one. */
const noticesHead = () => document.querySelector<HTMLElement>(".main.akn .gp[data-group=notices] h2 .fw") ?? document.querySelector<HTMLElement>(".main.akn h1");
/** The Inbox's rows that move when one is cleared or put back (Wave N9b): asks, notices and access requests, desk and phone. */
const REFLOW_ROWS = "[data-reflow] > li:is([data-ask-id], [data-notice-id], [data-request-id])";
/** A row's key across its kinds: an ask, a notice and a request never share one. */
const rowKey = (el: HTMLElement): string => (el.dataset.askId ? `a:${el.dataset.askId}` : el.dataset.noticeId ? `n:${el.dataset.noticeId}` : `r:${el.dataset.requestId ?? ""}`);
/** Undo: the keyboard goes back to the first notice it brought back. */
const noticeFocusBack = (first: string) => requestAnimationFrame(() => document.querySelector<HTMLElement>(`.main.akn [data-k="x-${CSS.escape(first)}"]`)?.focus({ preventScroll: true }));

/**
 * Dismisses one notice of the list, with Undo. By its own Dismiss, the keyboard goes on to the next notice's (else the
 * one before, else the group's head, else the screen's heading); from its row (E), to the next notice's row, else the
 * same; from its sheet, to the next notice's row too, as the sheet closes over the row that opened it (`NoticeDetailSheet`).
 */
function dismissNoticeRow(notices: Row[], id: string, fromSheet = false): void {
  const ids = notices.map((n) => str(n.id));
  const i = ids.indexOf(id);
  const near = ids[i + 1] ?? ids[i - 1];
  const at = document.activeElement as HTMLElement | null;
  const onRow = !!at?.matches(".akno-face") && at.dataset.notice === id;
  const had = fromSheet || onRow || at?.dataset?.k === `x-${id}`;
  dropNotices([id], "dismissed", noticeFocusBack);
  if (!had) return;
  const to = () => (near ? document.querySelector<HTMLElement>(fromSheet || onRow ? `.main.akn li[data-notice-id="${CSS.escape(near)}"] > .akno-face` : `.main.akn [data-k="x-${CSS.escape(near)}"]`) : null) ?? noticesHead();
  if (!fromSheet) return void requestAnimationFrame(() => to()?.focus({ preventScroll: true }));
  // The sheet's page stays inert until it has closed: tried each frame until the row takes it, for half a second.
  const tryTo = (left: number) =>
    requestAnimationFrame(() => {
      const el = to();
      if (el && !el.closest("[inert]")) el.focus({ preventScroll: true });
      if (document.activeElement !== el && left > 0) tryTo(left - 1);
    });
  tryTo(30);
}

/** The Notices group: its head folds it, and "Clear all" stands beside the head, never inside its button. */
function NoticeGroup(props: { where: string | null; notices: Row[]; before: (project: string) => number; cursor: string | null; showProject: boolean; projectOf: (n: Row) => string; onRead: (id: string) => void; page?: PageHandle }): JSX.Element {
  const k = "notices";
  const isOpen = () => !isFolded(props.where, k, false);
  const fold = () => foldOf(props.notices.length, shownWhole(props.where, k), SHOWN, LEAST);
  const shown = () => props.notices.slice(0, fold().shown);
  const dismiss = (id: string) => dismissNoticeRow(props.notices, id);
  const notDismissable = useNotDismissable();
  const clearable = () => props.notices.filter((n) => !notDismissable(n));
  const clear = () => {
    dropNotices(
      clearable().map((n) => str(n.id)),
      "cleared",
      noticeFocusBack,
    );
    requestAnimationFrame(() => noticesHead()?.focus({ preventScroll: true }));
  };
  return (
    <section class="gp akno-g" aria-labelledby="g-notices-h" data-group={k}>
      <div class="akno-gh">
        <h2 id="g-notices-h">
          <button type="button" class="fw" aria-expanded={isOpen() ? "true" : "false"} aria-controls="g-notices" onClick={() => setFold(props.where, k, isOpen())}>
            <Ic i="i-chev" class="ic s" />
            <span class="one">
              {t("asks.notices")}
              <span class="q num">{props.notices.length}</span>
            </span>
          </button>
        </h2>
        <Show when={clearable().length > 0}>
          <button type="button" class="btn akno-ca" onClick={clear}>
            {t("asks.clearAll")}
          </button>
        </Show>
      </div>
      <Show when={isOpen()}>
        <div id="g-notices">
          <ul class="al akrl akno-l" data-reflow="">
            <For each={shown()} keyed={(n) => str(n.id)}>
              {(n) => <NoticeRow where={props.where} notice={n()} project={props.projectOf(n())} showProject={props.showProject} before={props.before} cursor={props.cursor === str(n().id)} onDismiss={notDismissable(n()) ? undefined : dismiss} onRead={props.onRead} />}
            </For>
          </ul>
          <Show when={fold().hidden > 0}>
            <button type="button" class="lk sa num" onClick={() => showWhole(props.where, k)}>
              {t("asks.showN", { n: fold().hidden })}
            </button>
          </Show>
          {/* Every notice read is shown and the hub holds older ones (a working set): the next page. */}
          <Show when={fold().hidden === 0 && props.page?.hasMore() ? props.page : null}>
            {(page) => (
              <button type="button" class="lk sa num" aria-busy={page().state().loading ? "true" : undefined} onClick={() => page().more()}>
                {page().label()}
              </button>
            )}
          </Show>
        </div>
      </Show>
    </section>
  );
}

/**
 * What letting a sweep go does, once it holds two rows or more: `Approve 6`, or `Approve 2 · Decline 1` where a row holds
 * a no (`sweepWords`), over the list's head and clear of its rows, as the sidebar's settle count is (`SweepPill`). With a
 * mouse, Escape lets it go (its key beside). It takes no press and is no live region: the toast says what was done.
 */
function SweepCount(props: { sweep: InboxSweep }): JSX.Element {
  return (
    <Show when={props.sweep.pill()}>
      {(p) => (
        <Portal>
          <div class="swp-bar swp-inbox" aria-hidden="true" style={{ top: `${p().at.top}px`, left: `${p().at.left}px`, width: `${p().at.width}px` }}>
            <span class="swp-pill" data-touch={p().touch ? "" : undefined}>
              <Ic i={p().says.every((w) => w.verb === "Decline") ? "i-x" : "i-check"} class="u-ic s" />
              <span>
                <For each={p().says} keyed={(w) => w.verb}>
                  {(w, i) => (
                    <>
                      <Show when={i() > 0}>
                        <span class="swp-s"> · </span>
                      </Show>
                      <span class="swp-v">{t(({ Approve: "asks.w.approve", Decline: "asks.w.decline", Answer: "asks.answer" } as const)[w().verb])}</span> <span class="swp-n num">{w().n}</span>
                    </>
                  )}
                </For>
              </span>
              <Show when={!p().touch}>
                <kbd class="swp-k">Esc</kbd>
              </Show>
            </span>
          </div>
        </Portal>
      )}
    </Show>
  );
}

/** The ask or the notice open beside the list, by its id, as the main pane shows it (`shownPlace`): none on the list alone. */
const openBeside = (): string | null => {
  const s = shownScreen();
  return s.kind === "needs" ? (s.ask ?? s.notice ?? null) : null;
};

/**
 * `project`: whose Inbox it is (App's `inboxOf`: a project's, `HOME_SCOPE`, or null for every place's; left out, the
 * place's when it is made). `away`: kept out of sight while what is open from it has the page (a window made too narrow for both), to come back as it was left.
 */
export function NeedsYou(props: { project?: string | null; away?: boolean } = {}): JSX.Element {
  const m = useModel();
  nameAsksWith(m);
  const where = untrack(() => (props.project === undefined ? inboxScopeOf(place()) : props.project));
  // Never an ask from a thread that started on a channel (ruling 7): not in the list, a group, a count, the order or a sweep.
  const listed = (asks: Row[]) => asks.filter((a) => !fromChannel(m.askThreads().get(str(a.thread))));
  const here = (asks: Row[]) => (where ? asks.filter((a) => matchesInboxScope(m.projectOf(a), where)) : asks);
  const all = createMemo(() => here(listed(m.asks())));
  const snoozed = createMemo(() => here(listed(m.asksAway().snoozed)));
  const settled = createMemo(() => here(listed(m.asksAway().settled)));
  // The notices an agent or a project left: kept until dismissed, newest first.
  // Whether they have loaded: the phone's Inbox picks its first tab only once they have (`MobileInbox`).
  const { rows: noticeRows, loaded: noticesLoaded } = useRowsLoaded("notice", () => ({ kind: "notice", order: [{ field: "at", desc: true }] }));
  // A working set holds the notices since the last look (or the newest 100): the older ones still listed are read a
  // page at a time as the Inbox opens, then "Load more" (Wave S3b). Nothing is asked on a hub that holds them all.
  // Counted against the listed notices the device holds in this scope, as the hub's page counts them
  // (`listedNoticesHeld`: never the hub's own alerts nor one past; one dismissed here and held back until the hub says
  // so, included): the hub's alerts left in the copy never make a phantom "Load more", nor hide one that loads real notices.
  const noticesPage = usePage("notices", () => (isHomeScope(where) ? { homeOnly: true } : where ? { project: where } : {}), { held: () => listedNoticesHeld(noticeRows(), where, noticeProject) });
  // A notice's project: the one it names, else that of its thread (who posted it, else the one it is about). One rule
  // for its mark and a project's own Inbox.
  // The same rule as an overview's Notices (`noticeProject.ts`).
  const { projectOf: noticeProject, postersIn: postersHeld } = useNoticeProject(noticeRows);
  // A notice dismissed here says its title and where it lives in its toast (Option C, #19748).
  nameNoticesWith((id) => {
    const n = untrack(noticeRows).find((x) => str(x.id) === id);
    if (!n) return undefined;
    const project = noticeProject(n) || null;
    const thread = str((n.from as Row | undefined)?.thread) || str(n.thread);
    return noticeAbout(n, {
      project,
      threadTitle: str(untrack(m.askThreads).get(thread)?.title) || undefined,
      projectName: project ? str(untrack(m.projects).find((x) => str(x.id) === project)?.name) || undefined : t("asks.home"),
    });
  });
  // The notices listed here: not dismissed (nor held back for an Undo), in this scope.
  const notices = createMemo(() => noticeRows().filter((n) => listedNotice(n) && !heldNotices().has(str(n.id)) && matchesInboxScope(noticeProject(n), where)));
  // On a working set the notices held are the newest 100 of every place's (and those unread since the last look): a
  // quiet project's older notices, or Home's once those are all dismissed, come in the Inbox's first page. Counted once
  // that page is in, so the phone's Inbox never lands on an empty Asks a notice was on its way to (S3b): the page read
  // and its rows in the device's list, which the worker tells a moment after its answer, so the page's own ids are
  // looked for. A page read again (taken too early) waits on; a read that failed counts what is held. A notice already
  // held in scope settles the landing whatever the page brings. A first page that never comes (offline, the line never
  // ready again) holds the count up for 4s at most.
  const firstPageIn = createMemo(() => {
    if (!noticesPage.active()) return true;
    const s = noticesPage.state();
    if (s.error !== null) return true;
    if (!s.started || s.loading || s.stale) return false;
    if (!s.ids.length) return true;
    const held = new Set(noticeRows().map((n) => str(n.id)));
    return s.ids.every((id) => held.has(id));
  });
  // The notices are counted once they, the first page and the threads they are filed by have loaded (one that names no
  // project takes that of who posted it, else of the thread it is about, a step after the notices load); a thread the copy
  // does not hold is answered for like any other, and one never answered for holds the count up for 1.5s at most. Keyed on
  // memos: `noticesLoaded` reads the sync status, which every post moves, and an effect never compares, so keyed on it
  // the graces would start over with each command sent or answered.
  const noticesIn = createMemo(noticesLoaded);
  const [pageGrace, setPageGrace] = createSignal(false, { ownedWrite: true });
  createEffect(noticesIn, (loaded) => {
    if (!loaded) return;
    const t = setTimeout(() => setPageGrace(true), FIRST_PAGE_GRACE_MS);
    return () => clearTimeout(t);
  });
  const firstPage = createMemo(() => pageGrace() || firstPageIn() || notices().length > 0);
  const listedIn = createMemo(() => noticesIn() && firstPage());
  const [posterGrace, setPosterGrace] = createSignal(false, { ownedWrite: true });
  createEffect(listedIn, (loaded) => {
    if (!loaded) return;
    const t = setTimeout(() => setPosterGrace(true), 1500);
    return () => clearTimeout(t);
  });
  const postersIn = () => posterGrace() || postersHeld();
  // Loaded with none in scope: counted empty only once that has held for a moment, so a notice posted just before the
  // Inbox opened, which the copy brings a beat after it says the list has loaded, still lands the phone on Notices.
  // The list and its posters count as in from the first moment they are, latched: under hub-wide notice churn a new
  // poster's thread, read a beat after its key, dips `postersIn` for a microtask, which would start the settle over.
  const firstIn = createMemo((was?: boolean) => !!was || (listedIn() && postersIn()));
  const loadedEmpty = createMemo(() => firstIn() && notices().length === 0);
  const [emptySettled, setEmptySettled] = createSignal(false, { ownedWrite: true });
  createEffect(loadedEmpty, (empty) => {
    if (!empty) return;
    const t = setTimeout(() => setEmptySettled(true), EMPTY_SETTLE_MS);
    return () => clearTimeout(t);
  });
  // The wide list stands its notices above its asks, and they are read a frame after them: drawn without them first, every
  // ask would jump down as they come. So the list's first frame waits for them, unseen (never `visibility`, which would
  // refuse the keyboard its row), for `PARTS_WAIT_MS` at most once it is painted: a first frame slow to lay out never uses
  // the wait up by itself. The phone has them in a tab of their own.
  const partsIn = createMemo((was?: boolean) => !!was || (noticesIn() && postersHeld()));
  const [waited, setWaited] = createSignal(false, { ownedWrite: true });
  onSettled(() => {
    let t: ReturnType<typeof setTimeout> | undefined;
    // The second frame's turn: the first has been painted by then.
    let f = requestAnimationFrame(() => (f = requestAnimationFrame(() => (t = setTimeout(() => setWaited(true), PARTS_WAIT_MS)))));
    return () => (cancelAnimationFrame(f), clearTimeout(t));
  });
  const comingIn = () => !partsIn() && !waited();
  const noticesReady = () => noticesCounted({ listed: listedIn(), postersIn: postersIn(), inScope: notices().length, settled: emptySettled() });
  // The plain notice open in its sheet, kept over the list (never inside the Notices group, which goes with the last
  // notice): one dismissed elsewhere (its own screen, another device) closes it for good.
  const [reading, setReading] = createSignal<string | null>(null, { ownedWrite: true });
  const readingRow = () => notices().find((n) => str(n.id) === reading()) ?? null;
  createEffect(
    () => !!reading() && !readingRow(),
    (gone) => {
      if (gone) setReading(null);
    },
  );
  const groups = createMemo(() => groupsOf(all()));
  const order = createMemo(() => queueIds(groups()));
  /** Whether a group stands open until the member folds it: Blocking, or the only one. */
  const opens = (g: Group) => g.k === "blocking" || groups().length === 1;
  // Integration access requests (Integrations 8.2): asks of their own rows, listed in this Inbox with the others.
  const integrations = integrationRows();
  const requests = createMemo(() => inboxRequests(integrations.requests(), where));
  // Read once a request is listed: an Inbox with none asks the hub for no manifest.
  createEffect(
    () => requests().length > 0,
    (some) => {
      if (some) useCatalog();
    },
  );
  const machines = useMachines();

  // The list in view: the desktop's or the phone's, and a crossing of 600px swaps one for the other, so what
  // watches it (below) follows the element itself (an effect on it, never the ref), letting the old one go.
  const [listEl, setListEl] = createSignal<HTMLDivElement | null>(null, { ownedWrite: true });

  // ---- One sweep over every row a tick answers (`inboxSweep.ts`), on the desktop's list and the phone's ----
  const askAt = createMemo(() => new Map([...all(), ...snoozed()].map((a) => [askKey(str(a.id)), a] as const)));
  const requestAt = createMemo(() => new Map(requests().map((r) => [reqKey(r.id), r] as const)));
  const sweep = createInboxSweep({
    list: () => (props.away ? null : listEl()),
    all: () => [...requestAt().keys(), ...order().map(askKey), ...snoozed().map((a) => askKey(str(a.id)))],
    // Something to send, not already on its way, nor acted on in a Quick review while it is still listed as waiting for a
    // moment (one snoozed there is Snoozed's own row, and answers as any).
    tickable: (key) => {
      const a = askAt().get(key);
      if (a) return !answering().has(str(a.id)) && !(isQueueActedOn(str(a.id)) && order().includes(str(a.id))) && answerOf(a).ok;
      const r = requestAt().get(key);
      return !!r && !answeringRequests().has(r.id);
    },
    // Never taken with others: an ask that sends something out or cannot be undone, or a script approval. Its own tick or
    // A answers it alone.
    risky: (key) => {
      const a = askAt().get(key);
      return !!a && (outsideOrDeleting(a) || neverSwept(a));
    },
    final: (key) => {
      const a = askAt().get(key);
      if (!a) return requestAt().has(key) && !grantUndoable("grant_to_project", integrations.policiesLoaded() && integrations.profilesLoaded(), false);
      const r = answerOf(a);
      return r.ok && r.parts.some((p) => !canRecallAnswer(p.part, p.step.how === "draft" ? { kind: "yes" } : (p.step.value as Row)));
    },
    says: (keys) => sweepWords(keys.map((k) => askAt().get(k)).map((a) => (a ? answerOf(a) : null))),
    approve: (keys) => {
      const granted = keys.map((k) => requestAt().get(k)).filter((r) => r !== undefined);
      const answered = keys.map((k) => askAt().get(k)).filter((a) => a !== undefined);
      if (granted.length) void answerRequests(granted, { catalog: () => useCatalog()(), rows: integrations, machines, projects: m.projects }, answered.length > 0);
      if (answered.length) void answerRows(answered);
      // Several taken together never leave the list, though only one of them is an ask (a yes to a proposed project goes
      // on into its setup: `answerRows`).
      if (keys.length > 1) otherAnswer();
    },
  });
  // Leaving the Inbox sends nothing early: what is held, its timer and its Undo are the module's, so Undo still brings a
  // notice back after the list was left (an ask opened from it); the toast's end, or the page's, sends it.

  // Asks raised, or brought back to the member (passed on, released, merged into, opened again: `surfaced_rev`), since
  // the member last looked here are new, and so is a notice posted since; this look counts from now, on every device.
  // A row of no project is read by Home's look too (`seen.ts`): seen in Home's own Inbox, it is not new in every place's.
  const lastLook = untrack(() => ({ here: m.seen.seen("needs_you", where), home: m.seen.seen("needs_you", HOME_SCOPE) }));
  const before = (project: string) => (project ? lastLook.here : lastLook.home);
  onSettled(() => m.seen.look("needs_you", where, untrack(m.asks).map((a) => ({ row: a, project: m.projectOf(a) || null }))));

  // ---- Review queue (`reviewQueue.ts`) ----
  // The list shown again (Back, Escape, any way here) ends a session that was running: one left is never picked up
  // again by the next ask opened. A cleared one stays, for its panel.
  onSettled(() => {
    if (untrack(isReviewQueueActive) && !untrack(openBeside)) exitReviewQueue();
  });
  // Leaving the Inbox puts a cleared queue's panel away (Undo or Review new has made it active again first).
  onCleanup(() => {
    if (untrack(isReviewQueueCompleted)) clearReviewQueue();
  });
  // Where a session started with no asks given (the command bar, while this Inbox is drawn) reads them: this list's.
  onSettled(() => registerReviewQueueSource((p) => (p === undefined || (p ?? null) === where ? untrack(queueAll) : [])));
  /** The asks that wait: one just answered in a Quick review may still be listed for a moment, and waits for nobody. */
  const waitIds = () => order().filter((id) => !isQueueActedOn(id));
  const waits = () => waitIds().length;
  /** Everything there is to answer here, in the list's order: the access requests, then the asks. */
  const queueAll = createMemo(() => [...requests().map((r) => r.id).filter((id) => !isQueueActedOn(id)), ...waitIds()], { equals: (a, b) => a.length === b.length && a.every((id, i) => id === b[i]) });
  const startQueue = () => void startReviewQueue(where, untrack(queueAll));
  /** The cleared panel, for a session of this Inbox. */
  const cleared = () => {
    const q = reviewQueue();
    return isReviewQueueCompleted() && q && q.project === where ? q : null;
  };
  /** The last ask that waited here has just gone by the member's hand (`cleared.ts`). */
  const clear = useAllClear(where, () => [
    ...groups().flatMap((g) => g.asks.filter((a) => !isQueueActedOn(str(a.id))).map((a) => ({ id: str(a.id), thread: str(a.thread) || null }))),
    ...requests().map((r) => ({ id: r.id })),
  ]);
  // Heard as well as seen. A Quick review's own end takes the focus instead (`ReviewQueueComplete`).
  createEffect(() => clear() && !cleared(), (on, was) => {
    if (on && !was) announce(t("asks.allClear"));
  });
  /** The Inbox says it is cleared, by All clear or by the queue's own panel. */
  const saysClear = () => clear() || !!cleared();
  /** Nothing else is listed: All clear has the pane to itself. */
  const bare = () => waits() + notices().length + requests().length + snoozed().length + settled().length === 0;
  // The ask just answered leaves over the list as it comes (`kit/handoff.ts`).
  onSettled(() => void (handingOver() && !phone() && arriveFrom(document.querySelector<HTMLElement>(".app.r27 > .main.akn"))));

  // The row cursor: J and K move it down the list as it stands, the notices, then the asks; Enter opens its notice or
  // ask, E dismisses a notice and A presses an ask's tick, each stepping on, and 1 to 9 pick another of the answers an
  // ask's row offers. Nothing is picked until a key
  // picks it (owner, 20 Dec 2026: "No need for anything to be selected here at all"): the list opens, and comes back
  // from an ask, with no row drawn as picked; a press anywhere, or Escape, lets the cursor go again.
  const [cursor, setCursor] = createSignal<string | null>(null);
  // The desktop's rows and the phone's (`MobileInbox`'s `.mbi-l`): Back from an ask puts the keyboard on its row on both.
  const rowButton = (aid: string) => document.querySelector<HTMLElement>(`.main :is(.akrl, .mbi-l) > li[data-ask-id="${CSS.escape(aid)}"] > .ar`);
  /** The notices the list shows now, first in it: J and K step through them, never unfolding any. */
  const shownNotices = () => (isFolded(where, "notices", false) ? [] : notices().slice(0, foldOf(notices().length, shownWhole(where, "notices"), SHOWN, LEAST).shown).map((n) => str(n.id)));
  /** The asks J and K go on into: every one of a group that stands open, none of one folded away, nor once none waits. */
  const openGroups = () => (waits() > 0 ? groups() : []).filter((g) => !isFolded(where, g.k, !opens(g)));
  const shownAsks = () => queueIds(openGroups());
  /** Whether a row is drawn now: not folded away with its group, nor behind its "Show more". */
  const drawnNow = (id: string) => shownNotices().includes(id) || openGroups().some((g) => g.asks.slice(0, foldOf(g.asks.length, shownWhole(where, g.k), SHOWN, LEAST).shown).some((a) => str(a.id) === id));
  const isNotice = (id: string) => notices().some((n) => str(n.id) === id);
  const notDismissable = useNotDismissable();
  // The keyboard put on the list a frame on, as it is drawn by then. A busy machine's frame comes late, over half a
  // second at times: with an ask or a notice opened meanwhile the keyboard is that one's (its title, its Snooze menu, a
  // field being written in), and never taken back to the list.
  const focusList = (to: () => HTMLElement | null | undefined, sight = false) =>
    void requestAnimationFrame(() => {
      if (openBeside()) return;
      const el = to();
      if (sight) el?.scrollIntoView({ block: "nearest" });
      el?.focus({ preventScroll: true });
    });
  const reveal = (aid: string) => {
    if (isNotice(aid)) return focusList(() => face(aid), true);
    const g = groups().find((x) => x.asks.some((a) => str(a.id) === aid));
    if (g && g.asks.findIndex((a) => str(a.id) === aid) >= SHOWN) showWhole(where, g.k);
    if (g && isFolded(where, g.k, false)) setFold(where, g.k, false);
    focusList(() => rowButton(aid), true);
  };
  // Back from an ask: the keyboard (focus alone, no cursor drawn) on its row, or, if it has left the list (answered,
  // withdrawn), on the row nearest where it stood, else on the list's heading, never nowhere. Taken once: the row is
  // forgotten, so a later visit opens on nothing. Opened afresh (the dock, the sidebar, Search, a link) the list is at its
  // top, whatever ask was read before: the keyboard is on its heading.
  const backToRow = (afresh = false) => {
    const back = untrack(rowToFocus);
    if (!back) return;
    forgetRow();
    const now = untrack(order);
    const near = afresh ? null : now.includes(back) ? back : nearestIn(back, now);
    if (near) reveal(near);
    else focusList(() => document.querySelector<HTMLElement>(".main.akn h1"));
  };
  // What is open beside the list has its row in sight: an answer, J or K moves on to one further down. Closed, the
  // keyboard goes back to its row (a notice dismissed there: the next one's, else the one before, else the group's
  // head): the list was here all along, so nothing below puts it there as it does on a visit.
  let stoodThen: string[] | null = null;
  const face = (id: string) => document.querySelector<HTMLElement>(`.main.akn li.akno[data-notice-id="${CSS.escape(id)}"] > .akno-face`);
  const backToNotice = (id: string, stood: string[]) => {
    const i = stood.indexOf(id);
    const near = [id, ...stood.slice(i + 1), ...stood.slice(0, Math.max(i, 0)).reverse()];
    // Two frames on, its row has left the list if it was dismissed.
    requestAnimationFrame(() => focusList(() => near.map(face).find(Boolean) ?? noticesHead()));
  };
  /** The one open beside the list whose row was last brought into sight. */
  let inSight: string | null = null;
  /** The one open beside the list that no group held a row of as it opened: its address can be up before the rows load. */
  let awaited: string | null = null;
  // Its row unfolded into sight only while the list stands beside it: narrower, the open one takes the list's place
  // and its groups keep their folds (an ask opened by Undo or the command bar never unfolds one for good). Read a
  // frame on, once the frame has said whether the list stands beside it (`App.tsx`, `setInboxBeside`).
  const showOpen = (at: string) =>
    void requestAnimationFrame(() => {
      if (!inboxBeside() || openBeside() !== at) return;
      inSight = at;
      const g = untrack(groups).find((x) => x.asks.some((a) => str(a.id) === at));
      if (g && g.asks.findIndex((a) => str(a.id) === at) >= SHOWN) showWhole(where, g.k);
      if (g) setFold(where, g.k, false);
      // A notice's row the same: one stepped to with J may be folded away under "Show more".
      const ids = untrack(notices).map((n) => str(n.id));
      const i = ids.indexOf(at);
      awaited = g || i >= 0 ? null : at;
      if (i >= 0) setFold(where, "notices", false);
      if (i >= foldOf(ids.length, untrack(() => shownWhole(where, "notices")), SHOWN, LEAST).shown) showWhole(where, "notices");
      // A frame further: a fold just opened has its rows by then, and the list its narrower width.
      requestAnimationFrame(() => document.querySelector(".main.akn .akr-op")?.scrollIntoView({ block: "nearest" }));
    });
  createEffect(openBeside, (at, was) => {
    const screen = untrack(place).screen;
    if (screen.kind !== "needs") return;
    if (!at) {
      inSight = awaited = null;
      if (was && stoodThen) backToNotice(was, stoodThen);
      else if (was) backToRow(untrack(saysClear));
      return;
    }
    stoodThen = screen.notice ? [...document.querySelectorAll<HTMLElement>(".main.akn li.akno")].map((l) => l.dataset.noticeId!) : null;
    showOpen(at);
  });
  // Its row listed late, its group is unfolded then: once, so a group the member folds after that stays folded.
  const openListed = createMemo(() => {
    const at = openBeside();
    return at && (order().includes(at) || isNotice(at)) ? at : null;
  });
  createEffect(openListed, (at) => {
    if (at && at === awaited) showOpen(at);
  });
  // Back in sight (the window wide again) with another open than the one it was left on, stepped to meanwhile: that one's
  // row. The same one still open, the list stays where it was scrolled.
  createEffect(
    () => !!props.away,
    (away) => {
      const at = untrack(openBeside);
      if (!away && at && (at !== inSight || at === awaited)) showOpen(at);
    },
    { defer: true },
  );
  onSettled(() => backToRow(untrack(saysClear) || !kept.back()));
  createEffect(
    () => [...requests().map((r) => r.id), ...order()],
    (o) => rememberQueue(o),
  );
  // ---- The reading pane: the first thing that waits opens beside the list, once a visit (`inboxVisit.ts`) ----
  onSettled(() => {
    // Come to in a narrower window, the list is what was come to: widened later, nothing opens by itself.
    if (untrack(phone) || !untrack(inboxWide) || isPopoutWindow()) return visitDecided(where);
    if (!mayOpenFirst(where)) return;
    // The member is on the list already: what opens is theirs to say.
    const theirs = () => visitDecided(where);
    window.addEventListener("pointerdown", theirs, true);
    window.addEventListener("keydown", theirs, true);
    return () => {
      window.removeEventListener("pointerdown", theirs, true);
      window.removeEventListener("keydown", theirs, true);
    };
  });
  const asksHere = useListLoaded(() => ({ kind: "ask", where: { state: "open" }, limit: 1 }));
  createEffect(
    () => (inboxWide() && !phone() && !props.away && !openBeside() ? ([queueAll()[0] ?? "", asksHere() !== undefined] as const) : null),
    (now) => {
      if (!now || !opensFirst() || !mayOpenFirst(where) || untrack(isReviewQueueActive) || untrack(isReviewQueueCompleted)) return;
      const [first, loaded] = now;
      if (first) {
        visitDecided(where);
        // It opens by itself: a key or a press meant for the list waits before it counts there.
        moved([`ask:${first}`]);
        return void openAsk(first, { fromList: true });
      }
      // Read, and nothing waits: one that comes later is the member's to open. A beat, as the rows come just after the list.
      if (!loaded) return;
      const timer = setTimeout(() => visitDecided(where), 400);
      return () => clearTimeout(timer);
    },
  );
  // What J and K step through on a notice open beside the list (`NoticeView`).
  createEffect(
    () => notices().map((n) => str(n.id)),
    (ids) => rememberNotices(ids),
  );
  const modalUp = () => [...document.querySelectorAll<HTMLElement>('[aria-modal="true"], dialog[open]')].some((d) => d.getClientRects().length > 0);
  onSettled(() => {
    const onKey = (e: KeyboardEvent) => {
      // The phone draws no row cursor: J, K and A are the desktop's and the tablet's, so a key never answers an ask
      // the screen does not show as picked (a hardware keyboard in a narrow window).
      if (phone()) return;
      // One open beside the list (`shell/inboxSplit.ts`) has the keys: J and K step it, A answers it.
      if (openBeside()) return;
      if (e.metaKey || e.ctrlKey || e.altKey || e.defaultPrevented) return;
      const t = e.target as HTMLElement | null;
      if (t && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName))) return;
      if (t?.closest?.("[role=menu], [role=dialog]")) return;
      // A modal over the list (a file in the Deliverable Overlay, a sheet) has the keys, whether focus went into it or
      // not, as the ask view reads it.
      if (modalUp()) return;
      const k = e.key.toLowerCase();
      const ids = [...shownNotices(), ...shownAsks()];
      if (!ids.length) return;
      // The row the keyboard is on, if it is on one; else the cursor.
      const row = t?.closest?.<HTMLElement>(".akrl > li:is([data-ask-id], [data-notice-id])");
      const on = row?.dataset.askId ?? row?.dataset.noticeId ?? cursor();
      // What A answers: the J/K cursor's row alone, the only row drawn as picked. Never a row that merely has the focus
      // (put back there after Back or Escape, or reached by Tab): no focus ring is drawn (no-focus-outline.css), so such
      // a row looks like every other. Nor one no longer drawn (its group folded from the keyboard, or newer rows pushing
      // it behind "Show more"): A, E and the digits do nothing to a row out of sight.
      const lit = cursor();
      const picked = lit && drawnNow(lit) ? lit : null;
      if (k === "j" || k === "k") {
        e.preventDefault();
        const cur = on ? ids.indexOf(on) : -1;
        const next = cur < 0 ? (k === "j" ? 0 : ids.length - 1) : k === "j" ? Math.min(ids.length - 1, cur + 1) : Math.max(0, cur - 1);
        setCursor(ids[next]!);
        reveal(ids[next]!);
      } else if (k === "a" && picked && !e.repeat) {
        const a = all().find((x) => str(x.id) === picked);
        if (!a || !answerOf(a).ok) return;
        e.preventDefault();
        const i = ids.indexOf(picked);
        const next = ids[i + 1] ?? ids[i - 1] ?? null;
        void answerRows([a]);
        if (next) {
          setCursor(next);
          reveal(next);
        } else setCursor(null);
      } else if (k === "e" && picked && !e.repeat && isNotice(picked)) {
        // A notice is dismissed, with Undo, and the cursor steps on.
        e.preventDefault();
        if (notDismissable(notices().find((n) => str(n.id) === picked))) return;
        const i = ids.indexOf(picked);
        const next = ids[i + 1] ?? ids[i - 1] ?? null;
        dismissNoticeRow(notices(), picked);
        setCursor(next);
        if (next) reveal(next);
      } else if (/^[1-9]$/.test(k) && picked && !e.repeat) {
        // An answer picked by its place, as in Quick review: held and printed on the row; A or the tick sends it.
        const a = all().find((x) => str(x.id) === picked);
        const c = a ? choicesNow(a) : null;
        const o = c?.options[Number(k) - 1];
        if (!a || !c || !o || answering().has(picked)) return;
        e.preventDefault();
        pickFromRow(a, c, o.id);
      } else if (k === "escape" && cursor() !== null) {
        setCursor(null);
      }
    };
    // A press anywhere (a click, a tap) lets the cursor go: only the keys draw a row as picked. Not under a modal, which
    // keeps the list as it was behind it.
    const onDown = () => {
      if (cursor() === null || modalUp()) return;
      setCursor(null);
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onDown, true);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onDown, true);
    };
  });

  // Rows that move under the pointer (one answered above them, back with Undo, a group shown whole, a new ask) wait
  // before a press on their tick counts: measured after each change to the list, against where each row stood.
  // Back from what was opened here finds the list where it was scrolled; opened afresh, it is at its top.
  const kept = keepListScroll(t("asks.needs", { what: where ?? "" }));
  // All clear, or a cleared queue's panel, stands where the asks were, under the notices: as it comes, on the list come
  // back to or on the one here all along, the list is at its top, wherever it was scrolled, or as little under it as shows
  // all of that where the notices are many (the phone's stands first in a tab of its own). Once for each, as it is first in
  // view: a list out of sight (`away`) cannot be scrolled, and the phone's Notices tab, which shares its scroller, stays
  // where it is.
  const [phoneTab, setPhoneTab] = createSignal<InboxTab>("asks", { ownedWrite: true });
  const clearInView = () => !props.away && (!phone() || phoneTab() === "asks");
  let clearSeen = false;
  createEffect(
    () => (!saysClear() ? "none" : clearInView() ? "seen" : "unseen"),
    (clear) => {
      if (clear === "seen" && !clearSeen) kept.drop(untrack(phone) ? undefined : (list) => list.querySelector(".rq-done"));
      clearSeen = clear === "seen" || (clearSeen && clear === "unseen");
    },
  );
  // Out of sight (`away`) its rows stand nowhere: watched afresh once it is back, as a list just drawn.
  createEffect(() => (props.away ? null : listEl()), (list) => {
    if (!list) return;
    let tops = new Map<string, string>();
    let first = true;
    let changed = false;
    let frame = 0;
    // Rows close the gap a cleared one left, and open one for a row put back with Undo (Wave N9b): played after the
    // guard's own read of where each row truly stands, in the same frame, before it is painted. Its scroller (the
    // desktop's or the phone's `.mbi-scroll`) is heard from the first commit: a change's mark then reads no layout.
    const reflow = createReflow(() => list, { anchor: true });
    const measure = () => {
      frame = 0;
      rowsUnmeasured(false);
      if (!list.isConnected) return;
      // Rows still moving are stopped where they are seen first, so the guard reads true layout, never a move's offset.
      reflow.sample();
      const base = list.getBoundingClientRect().top;
      // Where each row stands, and what its tick would send: a row whose answer changed in place (a new
      // recommendation, an update) waits as one that moved does.
      const now = new Map<string, string>();
      for (const li of list.querySelectorAll<HTMLElement>("li:is([data-ask-id], [data-request-id])")) {
        const top = Math.round(li.getBoundingClientRect().top - base);
        now.set((li.dataset.askId ?? li.dataset.requestId)!, `${top}\u0001${li.querySelector(".akr-an")?.textContent ?? ""}${li.querySelector(".akr-ch-w")?.textContent ?? ""}\u0001${li.querySelector(":scope > :is(.apr, .mbi-tick)")?.getAttribute("aria-label") ?? ""}`);
      }
      if (!first) {
        const shifted = [...now].filter(([aid, y]) => tops.get(aid) !== y).map(([aid]) => `row:${aid}`);
        // Closed up over a row the member's own answer took, and nothing else came or went: their next tick is a moment
        // away. Anything else (another device's answer, a new ask) moved them under the pointer by itself.
        const went = [...tops.keys()].filter((id) => !now.has(id));
        const mine = went.length > 0 && went.every((id) => byHand([id])) && [...now.keys()].every((id) => tops.has(id));
        if (shifted.length) (mine ? advanced : moved)(shifted);
      }
      first = false;
      tops = now;
      // Then, in this same frame, each row moved by a row gone or put back starts where it was seen and settles.
      reflow.commit([...list.querySelectorAll<HTMLElement>(REFLOW_ROWS)].map((el) => ({ key: rowKey(el), el })));
    };
    // What can move a row or change what it sends: rows coming and going, and their words. A pal drawing itself (its
    // picture swapped many times a second) moves nothing, and never holds a press up.
    const matters = (m: MutationRecord) => {
      const el = m.target.nodeType === Node.ELEMENT_NODE ? (m.target as Element) : m.target.parentElement;
      return !el?.closest(".pal-l1");
    };
    const obs = new MutationObserver((records) => {
      if (!records.some(matters)) return;
      changed = true;
      // Changed: every row waits until it is measured, then only those that moved go on waiting.
      rowsUnmeasured(true);
      // A scroll before the measure is the browser holding rows in view for the change, never a move of the member's.
      reflow.markDirty();
      if (!frame) frame = requestAnimationFrame(measure);
    });
    obs.observe(list, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ["aria-label"] });
    measure();
    // Read once more when the first frame is painted: the list is told its width as that frame is laid out
    // (`shell/viewport.ts`, `data-pw`), and its rows, taller until then, stand elsewhere. Kept from before, the first ask
    // cleared would have the rows under it come from places nobody saw them in. A list changed meanwhile was read again
    // for that, its rows that moved waiting as ever: it is left at that.
    let after = requestAnimationFrame(() => {
      after = requestAnimationFrame(() => {
        if (changed) return;
        first = true;
        measure();
      });
    });
    return () => {
      obs.disconnect();
      cancelAnimationFrame(after);
      if (frame) cancelAnimationFrame(frame);
      reflow.dispose();
      rowsUnmeasured(false);
    };
  });

  // The phone draws its own Inbox (`MobileInbox.tsx`): two tabs, Asks and Notices, flat rows. The desktop and the tablet
  // keep this list as it is.
  return (
    <>
    <SweepCount sweep={sweep} />
    <Show
      when={!phone()}
      fallback={
        <MobileInbox
          where={where}
          groups={groups()}
          snoozed={snoozed()}
          settled={settled()}
          requests={requests()}
          notices={notices()}
          noticesPage={noticesPage}
          noticeProject={noticeProject}
          answerOf={answerOf}
          answering={answering()}
          sweep={sweep}
          before={before}
          noticesLoaded={noticesReady()}
          clear={clear()}
          onTab={setPhoneTab}
          listRef={(el: HTMLDivElement) => (setListEl(el), kept(el))}
        />
      }
    >
      <div class="main akn" hidden={props.away ? true : undefined}>
        <div class="mh">
          {/* A pop-out's alone: it has no sidebar, and never this list beside what is open from it, whose trail would stand here. */}
          <Show when={isPopoutWindow()}>
            <ScreenTrail />
          </Show>
          {/* The title and which Inbox it is (All, Home's or one project's, switched in place with Cmd+J), one block: what the
              shell puts in a head (the live sessions' pill, `placeIn`) stands after it, never between the two. */}
          <div class="who akn-who">
            <h1 class="tt" tabindex="-1">
              {t("asks.inbox")}
            </h1>
            <InboxScopePicker project={where} away={props.away} />
          </div>
          <SyncChromeStatus />
          <HistoryLink where={where} class="mh-hist" />
          <Show when={queueAll().length > 0}>
            <button type="button" class="btn rq-go" onClick={startQueue}>
              {t("asks.queue.quick")}
              <span class="num rq-cnt">{queueAll().length}</span>
            </button>
          </Show>
        </div>
        <SyncOfflineBar />
        <ShownOnce />
        <div class="akn-l" data-pops={canOpenNewWindow() ? "" : undefined} style={{ opacity: comingIn() ? "0" : undefined }} ref={(el: HTMLDivElement) => (setListEl(el), kept(el))}>
          <Show when={waits() + notices().length + requests().length > 0 || saysClear()} fallback={<p class="nil">{where ? t("asks.nothingHere") : <>{t("asks.nothingInbox")}</>}</p>}>
            <div class="ng">
              {/* Always first (owner, 24 Dec 2026: "Always keep notice at the top"), and first to J and K. */}
              <Show when={notices().length > 0}>
                <NoticeGroup where={where} notices={notices()} before={before} cursor={cursor()} showProject={!where} projectOf={noticeProject} page={noticesPage} onRead={setReading} />
              </Show>
              {/* Where the asks were: under the notices, over any ask that came since (owner, 27 Dec 2026: "Make all clear
                  under notices"). */}
              <Show when={cleared()}>
                {(q) => (
                  <ReviewQueueComplete
                    answered={q().answered.length}
                    snoozed={q().snoozed.length}
                    dismissed={q().dismissed.length}
                    waiting={queueAll().length}
                    notices={notices().length}
                    remote={q().remote}
                    alone={bare()}
                    onReview={startQueue}
                    onNotices={() => {
                      clearReviewQueue();
                      if (isFolded(where, "notices", false)) setFold(where, "notices", false);
                      requestAnimationFrame(() => {
                        const head = document.querySelector<HTMLElement>(".main.akn [data-group=\"notices\"] .akno-gh button");
                        head?.scrollIntoView({ block: "nearest" });
                        head?.focus({ preventScroll: true });
                      });
                    }}
                    onDone={clearReviewQueue}
                  />
                )}
              </Show>
              <Show when={clear() && !cleared()}>
                <AllClear alone={bare()} />
              </Show>
              <AccessRequestGroup where={where} showProject={!where} sweep={sweep} />
              <For each={waits() > 0 ? groups() : []} keyed={(g) => g.k}>
                {(g) => <GroupList where={where} group={g()} open={opens(g())} before={before} showProject={!where} cursor={cursor()} sweep={sweep} />}
              </For>
            </div>
          </Show>
          <Show when={snoozed().length > 0 || settled().length > 0}>
            <div class="ng nya">
              <Show when={snoozed().length > 0}>
                <GroupList where={where} group={{ k: "snoozed", title: t("asks.snoozed"), asks: snoozed() }} open={false} before={before} showProject={!where} cursor={cursor()} sweep={sweep} away="snoozed" />
              </Show>
              <Show when={settled().length > 0}>
                <GroupList where={where} group={{ k: "settled", title: t("asks.settled"), asks: settled() }} open={false} before={before} showProject={!where} cursor={cursor()} sweep={sweep} away="settled" />
              </Show>
            </div>
          </Show>
        </div>
        <NoticeDetailSheet notice={readingRow()} project={readingRow() ? noticeProject(readingRow()!) : ""} showProject={!where} onClose={() => setReading(null)} onDismiss={(id) => (setReading(null), dismissNoticeRow(notices(), id, true))} />
      </div>
    </Show>
    </>
  );
}
