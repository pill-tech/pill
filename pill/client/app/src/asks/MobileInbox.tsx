// The Inbox on a phone (16 Dec 2026): its own screen, not the desktop's table
// pressed into a card. A root screen's bar (no Back, at Home and in a project, but in a pop-out: `rootBack`),
// two tabs under it, Asks and Notices, each with its exact count (Asks is the Dock's), and a flat list of rows on the
// ground, one hairline between them. Every row reads the same three lines on one 13px scale: who and when, the title (two
// lines at most), then the answer its tick would send or why none (an ask), or the rest of its words (a notice).
//
// An ask's row opens the ask; its tick, when it has something to send, answers it as it prints, with Undo, and an access
// request's grants it. A finger drawn down the ticks scrolls the list; held on one first, it sweeps every row it is then
// drawn over (`inboxSweep.ts`). Snooze is the row's swipe, as it was. A notice's row opens its file in Notice Focus when it
// delivers one (its file is a single line under it, never the file drawn in the list), else a sheet with its words,
// Dismiss and Open thread (`NoticeDetailSheet`, the desktop's and the tablet's too). Dismiss also stands on the row, by
// its time. The desktop and the tablet keep `NeedsYou`'s own list: this is drawn only while `phone()`.

import { For, Show, createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { gistOf, titleOf } from "./gist";
import { spendAmount } from "./Questions";
import { useRow } from "../sync";
import type { PageHandle } from "../sync";
import { go } from "../route";
import { Btn } from "../kit/Button";
import { Page } from "../kit/Page";
import { folded as foldOf } from "../kit/say";
import { Ic, cap, str } from "../ui";
import { SnoozeMenu, ThreadActions, presets, snoozeSaid, snoozedUntil, wakeLabel, restore } from "../shell/settle";
import { rootBack, rootBackTo } from "../shell/wideBack";
import { SwipeLead, swipeLeadFull } from "../kit/SwipeLead";
import { hapticTick } from "../platform/haptics";
import { swipeable } from "../shell/swipe";
import { wakeNow } from "../shell/wake";
import { madeAt } from "../seen";
import { AskMoreMenu } from "./DismissAsk";
import { ShownOnce } from "./ShownOnce";
import { rowRewrites } from "./held";
import { CONNECT_ROW, SECRET_ROW, SHARE_ROW } from "./rowAnswer";
import { UNLOCK_ROW } from "./vaultLocked";
import type { RowAnswer } from "./rowAnswer";
import { noticeLead } from "./rowAnswer";
import { SHOWN, isFolded, queueIds, setFold, showWhole, shownWhole } from "./focusQueue";
import { clearReviewQueue, isQueueActedOn, isReviewQueueCompleted, reviewQueue, startReviewQueue } from "./reviewQueue";
import { ReviewQueueComplete } from "./ReviewQueueBar";
import { AllClear } from "./AllClear";
import { wasLast } from "./cleared";
import { HistoryLink } from "./HistoryLink";
import type { Group } from "./focusQueue";
import { openAsk } from "./openAsk";
import { askKey, reqKey } from "./sweepApprove";
import { sweepableTick } from "./inboxSweep";
import type { InboxSweep } from "./inboxSweep";
import { RowCarries, RowChooser, choicesNow } from "./RowChooser";
import { pickSays, rowWho } from "./rowChoices";
import "./inbox-rows.css";
import { noticePinModel, noticePinsKey, pinsComing } from "./askPin";
import { dropNotices } from "./noticeDismiss";
import { answerWord, answeringRequests, placeWord, requestTitle } from "../settings/integrations/AccessRequestCard";
import { profilesOf, integrationRows, useCatalog } from "../settings/integrations/api";
import { namedEntry } from "../settings/integrations/catalog";
import type { AccessRequestRow } from "../settings/integrations/types";
import { chooseTab, emptyWords, landingTab, metaWords, noticePreviewParts, pickedTab, tabCounts, tabLabel } from "./mobileInbox";
import { shortAgo } from "../shell/threadOrder";
import type { InboxTab } from "./mobileInbox";
import { Mark, NoticeDetailSheet, useNoticeFrom, useNoticePins } from "./NoticeDetailSheet";
import { noticeAttachLine, noticeLinks } from "./noticeAttachments";
import { InboxScopePicker } from "./InboxScopePicker";
import { tabKeyStep } from "./inboxHistory";
import "./mobile-inbox.css";
import { useViews } from "../views/data";
import { pageAttribution, viaWords } from "../views/model";

/** A group never hides a single row behind "Show N more" (as the desktop's). */
const LEAST = 2;

const behind = (a: Row) => Number(a.behind ?? 0);

export interface MobileInboxProps {
  /** The project whose own Inbox this is, or null at Home. */
  where: string | null;
  /** Blocking, then Non-blocking: the open asks, never one from a channel. */
  groups: Group[];
  snoozed: Row[];
  settled: Row[];
  /** The open integration access requests listed here. */
  requests: AccessRequestRow[];
  /** The notices still listed, newest first. */
  notices: Row[];
  /** The older notices a working set reads a page at a time (Wave S3b). */
  noticesPage?: PageHandle;
  noticeProject: (n: Row) => string;
  /** What a row's tick would send (`NeedsYou.answerOf`). */
  answerOf: (a: Row) => RowAnswer;
  /** The asks whose answer is on its way. */
  answering: ReadonlySet<string>;
  /** The ticks: a press, a hold and the sweep it begins, shared with the desktop's list. */
  sweep: InboxSweep;
  /** The last look, for what is new. */
  before: number;
  noticesBefore: number;
  /** Whether the notices have loaded: the first tab is picked only once they have. */
  noticesLoaded: boolean;
  /** The last ask that waited here has just gone by the member's hand: All clear is said (`cleared.ts`). */
  clear: boolean;
  /** The list's element, for the tick's 400ms guard (rows measured as they move). */
  listRef?: (el: HTMLDivElement) => void;
}

export function MobileInbox(props: MobileInboxProps): JSX.Element {
  /** The asks that wait: one just answered in a Quick review may be listed for a moment more, and is counted nowhere. */
  const waitIds = () => queueIds(props.groups).filter((id) => !isQueueActedOn(id));
  const waits = () => waitIds().length;
  const counts = createMemo(() => tabCounts({ asks: waits(), requests: props.requests.length, notices: props.notices.length }));
  // The tab it lands on: the member's pick in this scope; else, once the notices have loaded, Notices when no ask waits
  // and a notice does (kept, so Back from a notice comes back to it), and Asks otherwise. Picked once: a row answered
  // later never throws the member onto the other tab.
  /** The Review queue's cleared panel, for a session of this Inbox (`reviewQueue.ts`): shown on the Asks tab. */
  const cleared = () => {
    const q = reviewQueue();
    return isReviewQueueCompleted() && q && q.project === (props.where ?? null) ? q : null;
  };
  /** Nothing else on the Asks tab, nor a notice to look at: All clear has it to itself. */
  const bare = () => waits() + props.requests.length + props.notices.length + props.snoozed.length + props.settled.length === 0;
  // Back from a cleared queue, or from the last ask that waited: the Asks tab, where that is said, never moved to
  // Notices by the landing below.
  const [tab, setTab] = createSignal<InboxTab>(untrack(() => (cleared() || wasLast(props.where) ? "asks" : (pickedTab(props.where) ?? "asks"))), { ownedWrite: true });
  let landed = untrack(() => pickedTab(props.where) !== null || !!cleared() || wasLast(props.where));
  createEffect(
    () => (props.noticesLoaded ? counts() : null),
    (c) => {
      if (!c || landed) return;
      landed = true;
      // An Inbox that has loaded empty (its notices and their posting threads in) stays on Asks: a notice that comes
      // later is counted on its tab, never moves the member there. Nothing is kept for the scope, so the next look
      // lands afresh.
      if (c.asks === 0 && c.notices === 0) return;
      const t = landingTab(props.where, c.asks, c.notices);
      if (t === "notices") chooseTab(props.where, t);
      setTab(t);
    },
  );
  const pick = (t: InboxTab) => {
    // A tab chosen clicks under the finger (once, however it was chosen: a press or an arrow key).
    if (t !== untrack(tab)) hapticTick();
    landed = true;
    chooseTab(props.where, t);
    setTab(t);
  };
  const tabs: InboxTab[] = ["asks", "notices"];
  const tabEls: Partial<Record<InboxTab, HTMLButtonElement>> = {};
  // Arrow keys move along the tabs, and Home and End to their ends, as a tab list's do (`tabKeyStep`, History's too).
  const onTabKey = (e: KeyboardEvent) => {
    const to = tabKeyStep(e, tabs.indexOf(tab()), tabs.length);
    if (to < 0) return;
    e.preventDefault();
    pick(tabs[to]!);
    tabEls[tabs[to]!]?.focus();
  };
  // Undo: the keyboard back on the first notice it brought back.
  const focusBack = (first: string) => requestAnimationFrame(() => document.querySelector<HTMLElement>(`.mbi [data-notice-id="${CSS.escape(first)}"] > .mbi-face`)?.focus({ preventScroll: true }));
  const heading = () => document.querySelector<HTMLElement>(".main.mbi h1");
  const dismiss = (id: string) => {
    const ids = props.notices.map((n) => str(n.id));
    const i = ids.indexOf(id);
    const near = ids[i + 1] ?? ids[i - 1];
    const had = !!(document.activeElement as HTMLElement | null)?.closest?.(`[data-notice-id="${CSS.escape(id)}"]`);
    dropNotices([id], "dismissed", focusBack);
    if (had) requestAnimationFrame(() => (near ? document.querySelector<HTMLElement>(`.mbi [data-notice-id="${CSS.escape(near)}"] > .mbi-face`) : heading())?.focus({ preventScroll: true }));
  };
  const clearAll = () => {
    dropNotices(
      props.notices.map((n) => str(n.id)),
      "cleared",
      focusBack,
    );
    requestAnimationFrame(() => heading()?.focus({ preventScroll: true }));
  };
  // The plain notice open in its sheet.
  const [reading, setReading] = createSignal<string | null>(null, { ownedWrite: true });
  const readingRow = () => props.notices.find((n) => str(n.id) === reading()) ?? null;
  // A notice dismissed elsewhere (its own screen, another device) closes its sheet for good: never back by itself.
  createEffect(
    () => !!reading() && !readingRow(),
    (gone) => {
      if (gone) setReading(null);
    },
  );
  // An empty tab's panel takes the keyboard itself, so Tab still reaches what it says.
  const empty = () => (tab() === "asks" ? counts().asks === 0 && props.snoozed.length + props.settled.length === 0 : props.notices.length === 0);

  // ---- Review queue (`reviewQueue.ts`): the asks that wait, one at a time, from the Asks tab's head ----
  const startQueue = () => void startReviewQueue(props.where, waitIds());

  // The bar holds what is the screen's alone: its name and its scope, and History's clock, a 44px press at the end. Always
  // there, on both tabs and with nothing in the Inbox. A tab's own action is at the end of the tabs.
  const tools = () => <HistoryLink where={props.where ?? null} class="mbi-hist" iconOnly />;

  return (
    <div class="main akn mbi">
      <Page title="Inbox" root={!!rootBack()} back={rootBack()} backLabel={rootBackTo()} titleEnd={<InboxScopePicker project={props.where} />} tools={tools()} layout="full" class="mbi-page">
        {/* The tabs stand still under the bar; only the list under them scrolls (the kit's `.u-body`, on its column). The
            picked tab's own action is at their end: beside the tab list, never in it (a tab list holds tabs alone). */}
        <div class="mbi-body">
        <div class="mbi-tabs">
          <div class="mbi-tabl" role="tablist" aria-label="Inbox" onKeyDown={onTabKey}>
            <For each={tabs}>
              {(t) => (
                <button
                  type="button"
                  role="tab"
                  id={`mbi-tab-${t}`}
                  class="mbi-tab"
                  aria-selected={tab() === t ? "true" : "false"}
                  aria-controls={tab() === t ? `mbi-panel-${t}` : undefined}
                  tabindex={tab() === t ? 0 : -1}
                  aria-label={tabLabel(t, t === "asks" ? counts().asks : counts().notices)}
                  ref={(el: HTMLButtonElement) => (tabEls[t] = el)}
                  onClick={() => pick(t)}
                >
                  <span class="mbi-tab-w">{t === "asks" ? "Asks" : "Notices"}</span>
                  <span class="mbi-tab-n num">{t === "asks" ? counts().asks : counts().notices}</span>
                </button>
              )}
            </For>
          </div>
          <Show when={tab() === "asks" && waits() > 0}>
            <Btn kind="quiet" class="mbi-rq" onClick={startQueue}>
              Quick review
            </Btn>
          </Show>
          <Show when={tab() === "notices" && props.notices.length > 0}>
            <Btn kind="quiet" class="mbi-clear" onClick={clearAll}>
              Clear all
            </Btn>
          </Show>
        </div>
        <div class="u-body mbi-scroll">
        <div class="u-col">
        <ShownOnce />
        <div class="mbi-panel" role="tabpanel" id={`mbi-panel-${tab()}`} aria-labelledby={`mbi-tab-${tab()}`} tabindex={empty() ? 0 : undefined} ref={(el: HTMLDivElement) => props.listRef?.(el)}>
          <Show
            when={tab() === "asks"}
            fallback={
              <Show when={props.notices.length > 0} fallback={<p class="mbi-nil">{emptyWords("notices", counts())}</p>}>
                <NoticeList where={props.where} notices={props.notices} before={props.noticesBefore} showProject={!props.where} projectOf={props.noticeProject} onDismiss={dismiss} onRead={setReading} page={props.noticesPage} />
              </Show>
            }
          >
            <Show when={cleared()}>
              {(q) => (
                <ReviewQueueComplete
                  answered={q().answered.length}
                  snoozed={q().snoozed.length}
                  dismissed={q().dismissed.length}
                  waiting={waits()}
                  notices={props.notices.length}
                  remote={q().remote}
                  alone={bare()}
                  onReview={startQueue}
                  onNotices={() => {
                    clearReviewQueue();
                    pick("notices");
                  }}
                  onDone={clearReviewQueue}
                />
              )}
            </Show>
            <Show when={props.clear && !cleared()}>
              <AllClear alone={bare()} />
            </Show>
            <Show when={waits() + props.requests.length > 0} fallback={<Show when={!cleared() && !props.clear}><p class="mbi-nil">{emptyWords("asks", counts())}</p></Show>}>
              <Show when={props.requests.length > 0}>
                <section class="gp mbi-g" data-group="access" aria-labelledby="mbi-g-access">
                  <h2 class="mbi-h" id="mbi-g-access">
                    Access requests<span class="mbi-hn num">{props.requests.length}</span>
                  </h2>
                  <ul class="mbi-l" data-reflow="">
                    <For each={props.requests} keyed={(r) => r.id}>
                      {(r) => <RequestRow request={r()} showProject={!props.where} swept={props.sweep.swept().has(reqKey(r().id))} onTickDown={(e) => props.sweep.down(reqKey(r().id), e)} onTick={(e) => props.sweep.tick(reqKey(r().id), e)} />}
                    </For>
                  </ul>
                </section>
              </Show>
              <For each={props.groups} keyed={(g) => g.k}>
                {(g) => <AskGroup {...props} k={g().k} title={g().title} asks={g().asks} />}
              </For>
            </Show>
            <Show when={props.snoozed.length > 0}>
              <AskGroup {...props} k="snoozed" title="Snoozed" asks={props.snoozed} away="snoozed" />
            </Show>
            <Show when={props.settled.length > 0}>
              <AskGroup {...props} k="settled" title="Settled" asks={props.settled} away="settled" />
            </Show>
          </Show>
        </div>
        </div>
        </div>
        </div>
      </Page>
      <NoticeDetailSheet notice={readingRow()} project={readingRow() ? props.noticeProject(readingRow()!) : ""} showProject={!props.where} onClose={() => setReading(null)} onDismiss={(id) => (setReading(null), dismiss(id))} />
    </div>
  );
}

// ---- Asks ----

/** A group of asks: Blocking and Non-blocking under a plain head; Snoozed and Settled as folds, closed at first. */
function AskGroup(props: MobileInboxProps & { k: string; title: string; asks: Row[]; away?: "snoozed" | "settled" }): JSX.Element {
  const folds = () => !!props.away;
  const open = () => !folds() || !isFolded(props.where, props.k, true);
  const fold = () => foldOf(props.asks.length, shownWhole(props.where, props.k), SHOWN, LEAST);
  const shown = () => props.asks.slice(0, fold().shown);
  const id = () => `mbi-g-${props.k}`;
  return (
    <section class={{ gp: true, "mbi-g": true, "mbi-away": folds() }} data-group={props.k} aria-labelledby={`${id()}-h`}>
      <Show
        when={folds()}
        fallback={
          <h2 class="mbi-h" id={`${id()}-h`}>
            {props.title}
            <span class="mbi-hn num">{props.asks.length}</span>
          </h2>
        }
      >
        <h2 class="mbi-fh" id={`${id()}-h`}>
          <button type="button" class="fw mbi-fold" aria-expanded={open() ? "true" : "false"} aria-controls={id()} onClick={() => setFold(props.where, props.k, open())}>
            <Ic i="i-chev" class="ic s mbi-chev" />
            <span class="mbi-fw">{props.title}</span>
            <span class="mbi-hn num">{props.asks.length}</span>
          </button>
        </h2>
      </Show>
      <Show when={open()}>
        <div id={id()}>
          <ul class="mbi-l" data-reflow="">
            <For each={shown()} keyed={(a) => str(a.id)}>
              {(a) => <AskRow {...props} ask={a()} />}
            </For>
          </ul>
          <Show when={fold().hidden > 0}>
            <button type="button" class="lk sa num mbi-more" onClick={() => showWhole(props.where, props.k)}>
              Show {fold().hidden} more
            </button>
          </Show>
        </div>
      </Show>
    </section>
  );
}

/** One ask: who asked and when, its title, what its tick would send or why nothing is ready; the tick beside it. */
function AskRow(props: MobileInboxProps & { ask: Row; away?: "snoozed" | "settled" }): JSX.Element {
  const m = useModel();
  const a = () => props.ask;
  const id = () => str(a().id);
  const t = () => m.askThreads().get(str(a().thread));
  const role = useRow("role", () => str(t()?.role) || null);
  // An ask a View raised is the View's (Sidebar Pages S4): no thread, no role, its title said instead.
  const views = useViews();
  const viaPage = () => pageAttribution(a().raised as Row | null | undefined, views());
  const who = () => (viaPage() ? viaWords(viaPage()!.title) : cap(str(role()?.name)) || (t()?.project ? "Hive" : ""));
  const pid = () => m.projectOf(a());
  const projName = () => (pid() ? str(m.projects().find((p) => str(p.id) === pid())?.name) || "Project" : "Home");
  const wake = () => snoozedUntil(t(), wakeNow());
  const thread = () => str(a().thread);
  const threadName = () => str(t()?.title) || str(a().title);
  const settled = () => props.away === "settled";
  /** Its thread pinned now; unknown (no Pin offered) until the thread's row has come, so Undo never unpins a pin. */
  const pinnedNow = (): boolean | undefined => (t() ? t()?.pinned === true : undefined);
  /** A long swipe left on an open ask's row: its thread snoozed by Snooze's first preset, said with Undo. */
  const snoozeFirst = () => {
    const p = presets(Date.now())[0];
    if (p && thread()) snoozeSaid([thread()], p.until, threadName());
  };
  // A part read before and rewritten while it was drawn nowhere is marked as its own draw would (`held.ts`).
  createEffect(
    () => (settled() ? null : ([a(), Number(a().rev ?? 0)] as const)),
    (got) => {
      if (got) rowRewrites(got[0]);
    },
  );
  const ans = createMemo(() => (settled() ? null : props.answerOf(a())));
  const ready = () => {
    const r = ans();
    return r && r.ok ? r : null;
  };
  // Its one question's answers, changed from the row: the pill is then a button of its own, under the row's.
  const choices = createMemo(() => (settled() ? null : choicesNow(a())));
  const gist = createMemo(() => (settled() ? "" : pickSays(choices()) ?? gistOf(a(), spendAmount)));
  const updated = () => ((a().updates as unknown[] | undefined) ?? []).length > 0;
  const waiting = () => updated() || behind(a()) > 0;
  const meta = () => metaWords(!props.where && projName(), rowWho(who(), !props.where && !!pid()), wake() ? `Until ${wakeLabel(wake()!, wakeNow())}` : "");
  const fresh = () => madeAt(a()) > props.before;
  // Why nothing is ready: a Settled row names its thread (both of its actions are about it); else the answer's why.
  const why = () => {
    if (settled()) return thread() && str(t()?.title) ? `In ${str(t()?.title)}` : "";
    const r = ans();
    return r && !r.ok && !choices() ? r.why : "";
  };
  const key = () => askKey(id());
  const swept = () => props.sweep.swept().has(key());
  const passed = () => props.sweep.passed().has(key());
  let fromAction = false;
  // A Settled row dismissed leaves the list: the keyboard goes to the next Settled row's More, else the one before, else
  // the screen's heading, never to the page itself. Restored, it goes there once the row has left Settled, else to the
  // restored ask's row where it now stands (as the desktop's list does).
  const SETTLED = ".main.mbi li.akd-st";
  let neighbours: string[] = [];
  const noteNeighbours = () => {
    const rows = [...document.querySelectorAll<HTMLElement>(SETTLED)].map((li) => li.dataset.askId ?? "");
    const at = rows.indexOf(id());
    neighbours = at < 0 ? [] : [...rows.slice(at + 1), ...rows.slice(0, at).reverse()];
  };
  const moreOf = (aid: string) => document.querySelector<HTMLElement>(`${SETTLED}[data-ask-id="${CSS.escape(aid)}"] .akd-more`);
  const heading = () => document.querySelector<HTMLElement>(".main.mbi h1");
  const focusNeighbour = () =>
    requestAnimationFrame(() => {
      for (const n of neighbours) {
        const more = moreOf(n);
        if (more) return more.focus({ preventScroll: true });
      }
      heading()?.focus({ preventScroll: true });
    });
  const focusAfterRestore = (answer: Promise<unknown>) => {
    const me = id();
    const end = performance.now() + 8000;
    const look = () => {
      if (document.querySelector(`${SETTLED}[data-ask-id="${CSS.escape(me)}"]`)) {
        if (performance.now() < end) requestAnimationFrame(look);
        return;
      }
      const at = document.activeElement;
      if (at && at !== document.body) return;
      for (const n of neighbours) {
        const more = moreOf(n);
        if (more) return more.focus({ preventScroll: true });
      }
      (document.querySelector<HTMLElement>(`.main.mbi li[data-ask-id="${CSS.escape(me)}"] > .mbi-face`) ?? heading())?.focus({ preventScroll: true });
    };
    void answer.then(
      () => requestAnimationFrame(look),
      () => undefined,
    );
  };
  return (
    <li
      data-ask-id={id()}
      class={{ "mbi-r": true, "mbi-ask": true, swr: !!thread(), tk: !!ready(), "akd-st": settled(), swept: swept(), pass: passed(), "akr-cs": !!choices() }}
      ref={(li: HTMLLIElement) => {
        li.addEventListener("pointerdown", (e) => (fromAction = !!(e.target as Element | null)?.closest?.(".mbi-tick, .akd-more, .akr-ch")), true);
        // An ask's row never settles its thread: a long swipe left brings a settled thread back, or snoozes an open one
        // by Snooze's first preset; a long swipe right pins it (its leading actions, `SwipeLead`).
        swipeable(li, {
          off: () => !thread() || fromAction || swept(),
          full: () => (settled() ? restore(thread()) : snoozeFirst()),
          fullLead: () => (settled() ? undefined : swipeLeadFull({ thread: thread(), name: threadName(), pinned: pinnedNow(), row: t(), canRead: false })),
        });
      }}
    >
      {/* Line 1 is the row's own (its time on the row's edge, tick or none); the button below spreads its press over
          the whole row (its ::after), and says line 1 to a screen reader by `aria-describedby`. */}
      <div class="mbi-m">
        <Mark project={pid() || null} />
        <span class="mbi-who" id={`mbi-w-${id()}`}>
          <bdi>{meta()}</bdi>
        </span>
        <span class="mbi-at num" id={`mbi-a-${id()}`}>
          {/* Passed over by a sweep, it says so in the time's place: the row keeps its height under the finger. */}
          <Show when={passed()} fallback={<bdi>{shortAgo(Number(a().surfaced_at ?? (a().raised as Row | undefined)?.at ?? 0) || null)}</bdi>}>
            One at a time
          </Show>
        </span>
      </div>
      <button type="button" class="ar mbi-face" data-ask={id()} aria-describedby={`mbi-w-${id()} mbi-a-${id()}`} onClick={() => openAsk(id())}>
        <span class="l1 mbi-t">
          <span class="pal-t">
            <bdi>{titleOf(a())}</bdi>
          </span>
          <Show when={fresh()}>
            <span class="sr">, new</span>
          </Show>
          <Show when={waiting()}>
            <span class="mbi-wt num">
              <bdi>
                <Show when={updated()}>Updated</Show>
                <Show when={updated() && behind(a()) > 0}>{", "}</Show>
                <Show when={behind(a()) > 0}>{behind(a())} behind</Show>
              </bdi>
            </span>
          </Show>
        </span>
        {/* What the answer it offers does (`gist.ts`), so it can be decided from the list. */}
        <Show when={gist()}>
          <span class="mbi-gist">
            <bdi>{gist()}</bdi>
          </span>
        </Show>
        <span class={{ "mbi-3": true, "akr-an": true, "is-mk": !choices() && !!ready()?.own }}>
          <Show
            when={choices() ? null : ready()}
            fallback={
              // Drawn only when there is a why: an empty one would hold line 3 open.
              <Show when={why()}>
                <span class="mbi-why">
                  <Show when={why() === SECRET_ROW}>
                    <Ic i="i-key" class="ic s akr-key" />
                  </Show>
                  <Show when={why() === CONNECT_ROW || why() === UNLOCK_ROW}>
                    <Ic i="i-lock" class="ic s akr-key" />
                  </Show>
                  <Show when={why() === SHARE_ROW}>
                    <Ic i="i-link" class="ic s akr-key" />
                  </Show>
                  {why()}
                </span>
              </Show>
            }
          >
            {(r) => (
              <>
                <span class="akr-a1">
                  <span class="rt mbi-chip">{r().says[0]}</span>
                  <Show when={r().says.length > 1}>
                    <span class="mbi-x num">
                      <bdi>+{r().says.length - 1}</bdi>
                    </span>
                  </Show>
                </span>
                <RowCarries answer={r()} />
              </>
            )}
          </Show>
        </span>
      </button>
      <Show when={choices()}>
        {(c) => (
          <span class="mbi-chw">
            <RowChooser ask={a()} choices={c()} title={str(a().title)} phone disabled={props.answering.has(id())} />
            <Show when={ready()}>{(r) => <RowCarries answer={r()} />}</Show>
          </span>
        )}
      </Show>
      {/* The swipe's room: Snooze on an open row; Copy ID and Restore on a Settled one (a long swipe restores). */}
      {/* Swiped right: Pin and Unread for the ask's thread (never on a Settled row). */}
      <Show when={thread() && !settled()}>
        <SwipeLead thread={thread()} name={threadName()} pinned={pinnedNow()} row={t()} canRead={false} />
      </Show>
      <Show when={thread()}>
        <Show when={!settled()} fallback={<ThreadActions id={thread()} project={pid() || null} name={threadName()} wake={wake()} settled />}>
          <span class="ra">
            <SnoozeMenu thread={thread()} until={wake() ?? null} label={`Snooze ${threadName()}`} tile />
          </span>
        </Show>
      </Show>
      {/* A Settled row's More, in the tick's place: Restore thread, then Dismiss ask. */}
      <Show when={settled()}>
        <AskMoreMenu ask={a()} thread={t()} role={role()} settled restore={thread() || undefined} label={`More: ${str(a().title)}`} class="mbi-more-menu" onOpen={noteNeighbours} onDone={focusNeighbour} onRestore={focusAfterRestore} focuses={() => true} />
      </Show>
      <Show when={settled() ? null : ready()}>
        {(r) => (
          <button type="button" class="u-ib mbi-tick" data-hold="" ref={(el: HTMLButtonElement) => sweepableTick(el)} aria-label={`${r().label}: ${str(a().title)}`} title={r().label} disabled={props.answering.has(id())} onPointerDown={(e) => props.sweep.down(key(), e)} onClick={(e) => props.sweep.tick(key(), e)}>
            <Ic i="i-check" class="ic s" />
          </button>
        )}
      </Show>
    </li>
  );
}

/** One open access request, as an ask's row: whose and when, what it asks and why, and the grant its tick gives. It opens its page. */
function RequestRow(props: { request: AccessRequestRow; showProject: boolean; swept: boolean; onTickDown: (e: PointerEvent) => void; onTick: (e: MouseEvent) => void }): JSX.Element {
  const m = useModel();
  const catalog = useCatalog();
  const rows = integrationRows();
  const r = () => props.request;
  const thread = useRow("thread", () => str(r().thread) || null);
  const role = useRow("role", () => str(thread()?.role) || null);
  const entry = createMemo(() => namedEntry(catalog(), r().integration_id));
  const profile = createMemo(() => (r().profile && !r().all_profiles ? profilesOf(rows.profiles(), r().integration_id).find((p) => p.id === r().profile) : undefined));
  const place = () => placeWord(r().place, m.projects());
  const title = () => requestTitle(place(), entry()?.name ?? "An integration", profile()?.name);
  const pid = () => (r().place?.kind === "project" ? (r().place as { project: string }).project : "");
  const projName = () => (pid() ? str(m.projects().find((p) => str(p.id) === pid())?.name) || "Project" : "Home");
  const meta = () => metaWords(props.showProject && projName(), cap(str(role()?.name)) || "The agent");
  const quiet = () => str(r().reason).trim().split("\n")[0];
  const grant = () => answerWord("grant_to_project", place());
  return (
    <li class={{ "mbi-r": true, "mbi-rq": true, tk: true, swept: props.swept }} data-request-id={r().id}>
      <div class="mbi-m">
        <Mark project={pid() || null} icon="i-plug" />
        <span class="mbi-who" id={`mbi-w-${r().id}`}>
          <bdi>{meta()}</bdi>
        </span>
        <span class="mbi-at num" id={`mbi-a-${r().id}`}>
          <bdi>{shortAgo(Number(r().created_at ?? 0) || null)}</bdi>
        </span>
      </div>
      <button type="button" class="ar mbi-face" data-request={r().id} aria-describedby={`mbi-w-${r().id} mbi-a-${r().id}`} onClick={() => openAsk(r().id)}>
        <span class="l1 mbi-t">
          <span class="pal-t">
            <bdi>{title()}</bdi>
          </span>
        </span>
        <Show when={quiet()}>
          <span class="mbi-gist">
            <bdi>{quiet()}</bdi>
          </span>
        </Show>
        <span class="mbi-3 akr-an">
          <span class="akr-a1">
            <span class="rt mbi-chip">{grant()}</span>
          </span>
        </span>
      </button>
      <button type="button" class="u-ib mbi-tick" data-hold="" ref={(el: HTMLButtonElement) => sweepableTick(el)} aria-label={`${grant()}: ${title()}`} title={grant()} disabled={answeringRequests().has(r().id)} onPointerDown={(e) => props.onTickDown(e)} onClick={(e) => props.onTick(e)}>
        <Ic i="i-check" class="ic s" />
      </button>
    </li>
  );
}

// ---- Notices ----

function NoticeList(props: { where: string | null; notices: Row[]; before: number; showProject: boolean; projectOf: (n: Row) => string; onDismiss: (id: string) => void; onRead: (id: string) => void; page?: PageHandle }): JSX.Element {
  const k = "notices";
  const fold = () => foldOf(props.notices.length, shownWhole(props.where, k), SHOWN, LEAST);
  const shown = () => props.notices.slice(0, fold().shown);
  return (
    <section class="gp mbi-g" data-group={k} aria-label="Notices">
      <ul class="mbi-l" data-reflow="">
        <For each={shown()} keyed={(n) => str(n.id)}>
          {(n) => <NoticeRow notice={n()} project={props.projectOf(n())} showProject={props.showProject} before={props.before} onDismiss={props.onDismiss} onRead={props.onRead} />}
        </For>
      </ul>
      <Show when={fold().hidden > 0}>
        <button type="button" class="lk sa num mbi-more" onClick={() => showWhole(props.where, k)}>
          Show {fold().hidden} more
        </button>
      </Show>
      {/* Every notice read is shown and the hub holds older ones (a working set): the next page. */}
      <Show when={fold().hidden === 0 && props.page?.hasMore() ? props.page : null}>
        {(page) => (
          <button type="button" class="lk sa num mbi-more" aria-busy={page().state().loading ? "true" : undefined} onClick={() => page().more()}>
            {page().label()}
          </button>
        )}
      </Show>
    </section>
  );
}

/**
 * One notice: who and when with Dismiss, its title, the rest of its words; what it carries as one line when it delivers
 * files or links (the first file's name, else the first link's, then short tokens: `+2 more`, `3 links`). A notice that
 * delivers files opens Notice Focus; any other (links alone too) opens its sheet.
 */
function NoticeRow(props: { notice: Row; project: string; showProject: boolean; before: number; onDismiss: (id: string) => void; onRead: (id: string) => void }): JSX.Element {
  const n = () => props.notice;
  const id = () => str(n().id);
  const from = useNoticeFrom(n, () => props.project, () => props.showProject, true);
  const parts = createMemo(() => noticePreviewParts(str(n().text)));
  const fresh = () => madeAt(n()) > props.before;
  const pins = useNoticePins(id, () => noticePinsKey(n()));
  const pin = () => pins()?.[0] ?? null;
  // Whether it delivers files, known from its row before they are read: opened at once, it never opens without them.
  const hasPins = () => !!pin() || pinsComing(n());
  // The notice's own title alone: one with no words (links only) is "Open notice", never "Open notice: Notice".
  const noticeTitleWords = () => parts().title;
  const att = createMemo(() => noticeAttachLine({ files: pins(), links: noticeLinks(n()), cardWord: pin() ? noticePinModel({ pin: pin()! }).cardWord : "" }));
  const focus = () => go({ project: props.project || null, screen: { kind: "needs", notice: id() } });
  const open = () => (hasPins() ? focus() : props.onRead(id()));
  return (
    <li class={{ "mbi-r": true, "mbi-no": true, "mbi-pinned": hasPins() }} data-notice-id={id()}>
      {/* Line 1 holds Dismiss beside the time; the button below spreads its press over the whole row (its ::after),
          Dismiss and the file's line standing over it. */}
      <div class="mbi-m">
        <Mark project={props.project || null} />
        <span class="mbi-who" id={`mbi-w-${id()}`}>
          <bdi>{from.who()}</bdi>
        </span>
        <span class="mbi-at num" id={`mbi-a-${id()}`}>
          <bdi>{shortAgo(Number(n().at ?? 0) || null)}</bdi>
        </span>
        <button type="button" class="mbi-dx" aria-label={`Dismiss: ${noticeLead(n())}`} title="Dismiss" data-k={`x-${id()}`} onClick={() => props.onDismiss(id())}>
          <Ic i="i-x" class="ic s" />
        </button>
      </div>
      <button type="button" class="mbi-face" data-notice={id()} aria-describedby={`mbi-w-${id()} mbi-a-${id()}`} onClick={open}>
        <span class="mbi-t">
          <bdi>{parts().title || noticeLead(n())}</bdi>
          <Show when={fresh()}>
            <span class="sr">, new</span>
          </Show>
        </span>
        <Show when={parts().preview}>
          <span class="mbi-3 mbi-pv">
            <bdi>{parts().preview}</bdi>
          </span>
        </Show>
      </button>
      <Show when={att()}>
        {(a) => (
          // A file opens Notice Focus, named by the file; links alone open the notice's sheet, named by the notice.
          <button type="button" class="mbi-att" aria-label={pin() ? `Open ${a().name}` : noticeTitleWords() ? `Open notice: ${noticeTitleWords()}` : "Open notice"} onClick={open}>
            <Ic i={a().icon} class="ic s mbi-att-i" />
            <span class="mbi-att-n">{a().name}</span>
            <Show when={a().meta}>
              <span class="mbi-att-s">
                <bdi>{a().meta}</bdi>
              </span>
            </Show>
            <Ic i="i-chev" class="ic s mbi-att-c" />
          </button>
        )}
      </Show>
    </li>
  );
}
