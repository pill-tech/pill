// The phone's dock (UNIFIED_SPEC 4.2; slice S3): five places in a pill at the foot, 12px in from each side and
// `max(10px, safe-b)` above it. "Home" with the assistant's unread In-app messages (IM-2), "Inbox" with its count (ruling 45), New (the inverted pill, named "New thread"
// at Home and "New discussion" in a project), "Search" and "More". It shows on every root and stays under a pushed
// screen; a focused flow with its own foot hides it (ruling 9), as the keyboard does. It is decided by what is on
// screen: a screen's Back on the phone puts the root list up over it while the address still names the screen, and the
// list keeps the dock (`dockState`). The rules are `dock.ts`'s.
//
// The dock's room has one owner, the app's frame (`design/sidebar-ux.css`), which ends its screens above `--u-dock`.
// On a screen with no dock the shell says so on the page's root (`html[data-u-dock="off"]`), which puts `--u-dock` to
// 0px for the frame and for what floats above it (the toast).

import { For, Show, createEffect, createRoot, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { go, drawer, phone, place } from "../route";
import { setSearching } from "../search/Search";
import { Ic } from "../ui";
import { hapticTick } from "../platform/haptics";
import { BEAT, arrive, beat } from "../kit/motion";
import { useWaiting } from "../assistant/data";
import { DOCK_TABS, dockCount, dockState, homeName, homeOf, isRoot, moreCount, moreName, needsName, newName } from "./dock";
import { useInAppOn, useInAppUnread } from "../chat/inAppData";
import type { DockTab, MoreSignals } from "./dock";
import { inboxCountAt } from "./inbox";
import { useHealthSummary, useHomeRoutinesFailed, useInbox } from "./Sidebar";
import { MoreSheet } from "./MoreSheet";
import { dockOn } from "./dockOn";
import { swipePeeking } from "./swipePeek";
import "./dock.css";
import { lessMotion } from "../appearance/motion";

/** What the dock does now: shown or not, and the place it marks: Home from the first frame of a swipe back to the list. */
const state = () => dockState(place(), phone() && (drawer() || swipePeeking()));

/** Whether the dock is on screen (`dockOn.ts`, a leaf: what reads it need not reach this file). */
export { dockOn };

// The page's root says when the phone has no dock, so nothing keeps room for one. The one writer of `data-u-dock`:
// a flow's foot (`kit/PhoneFoot.tsx`) is counted here, never written by the foot itself.
if (typeof document !== "undefined") {
  createRoot(() =>
    createEffect(
      () => phone() && !dockOn(),
      (off) => {
        if (off) document.documentElement.dataset.uDock = "off";
        else delete document.documentElement.dataset.uDock;
      },
    ),
  );
}

/**
 * On screen where the screen keeps it, and under a swipe back to the list, which has it (`dockOn.ts`): it comes in with the
 * list, as a tap's Back brings it, marked as it will be there, rather than popping up or changing as the swipe lands.
 */
export function Dock(): JSX.Element {
  return (
    <Show when={dockOn()}>
      <DockBar />
    </Show>
  );
}

/** What each tab's count last was, whatever drew it: a dock drawn again (the keyboard gone) has nothing new to say. */
const counted = new Map<DockTab, number>();

/** The dock while it is on screen: what it reads (the Inbox's count, the health, More's signals) is read only then, and once. */
function DockBar(): JSX.Element {
  const inbox = useInbox();
  // Health has no place of its own on the phone: it is More's, and More carries a dot while something is wrong. The
  // sheet reads the same summary, handed down.
  const summary = useHealthSummary();
  const { well, faultText } = summary;
  // What the phone's Home rows no longer say (the Assistant and Routines are More's): the senders waiting for the
  // owner's OK and Home's failing routines. More's count sums them, and its sheet says each on its row, handed down.
  const waiting = useWaiting();
  const failed = useHomeRoutinesFailed();
  const signals = (): MoreSignals => ({ waiting: waiting(), failed: failed() });
  // More's count, drawn in the fault's colour while something is wrong (dock.css).
  const moreN = () => moreCount(signals());
  const [more, setMore] = createSignal(false);
  const needs = () => inboxCountAt(inbox(), place().project);
  // Home carries the assistant's unread In-app messages (its chat is Home's), the same count on every screen.
  const inAppOn = useInAppOn();
  const inAppUnread = useInAppUnread();
  const unread = () => (inAppOn() ? inAppUnread() : 0);
  const current = () => state().tab;
  // A count comes up as the first thing lands there, and beats once as it goes up; going down, it only says less.
  let bar: HTMLElement | undefined;
  createEffect(
    (): Array<[DockTab, number]> => [
      ["home", unread()],
      ["needs", needs()],
      ["more", signals().waiting + signals().failed],
    ],
    (all) => {
      for (const [tab, n] of all) {
        const was = counted.get(tab);
        counted.set(tab, n);
        if (was === undefined || n <= was) continue;
        const el = bar?.querySelector(`[data-tab="${tab}"] > .u-dock-n`);
        if (was) beat(el, BEAT.count);
        else arrive(el);
      }
    },
  );
  // Home with the root list up scrolls it to the top; anywhere else it goes up to the list.
  const home = () => {
    const p = place();
    if (drawer() || (isRoot(p) && p.screen.kind === "none")) {
      const list = document.querySelector<HTMLElement>(".app.r27.phn > .col");
      const still = lessMotion();
      if (list && list.scrollTop > 0) return list.scrollTo({ top: 0, behavior: still ? "auto" : "smooth" });
    }
    go(homeOf(p), { under: null });
  };
  const press = (tab: DockTab) => {
    // A tab pressed clicks under the finger, as a native tab bar's does.
    hapticTick();
    const p = place();
    if (tab === "home") return home();
    if (tab === "needs") return go({ project: p.project, screen: { kind: "needs" } }, { under: null });
    if (tab === "new") return go({ project: p.project, screen: { kind: "new" } }, { under: null });
    if (tab === "search") return setSearching(true);
    setMore(true);
  };
  const name = (tab: DockTab, label: string) =>
    tab === "home" ? homeName(unread()) : tab === "needs" ? needsName(needs()) : tab === "new" ? newName(place().project) : tab === "more" ? moreName(signals(), { well: well(), fault: faultText() }) : label;
  return (
    <>
      <nav class="u-dock" aria-label="Main" ref={(el: HTMLElement) => (bar = el)}>
        <For each={[...DOCK_TABS]}>
          {(t) => (
            <button
              type="button"
              class={t.tab === "new" ? "u-dock-b u-dock-new" : "u-dock-b"}
              data-tab={t.tab}
              aria-label={name(t.tab, t.label)}
              aria-haspopup={t.tab === "more" || t.tab === "search" ? "dialog" : undefined}
              // Search and New open something over the screen: never the place it is.
              aria-current={(t.tab === "home" || t.tab === "needs" || t.tab === "more") && current() === t.tab ? "page" : undefined}
              onClick={() => press(t.tab)}
            >
              <Show when={t.tab === "new"} fallback={<Ic i={t.icon} class="u-ic" />}>
                <i aria-hidden="true">
                  <Ic i={t.icon} class="u-ic" />
                </i>
              </Show>
              <Show when={t.tab !== "new"}>
                <span aria-hidden="true">{t.label}</span>
              </Show>
              {/* One mark on More: its count, in the fault's colour while Health is not well; the dot alone when nothing is counted. */}
              <Show when={t.tab === "more" && !well() && !moreN()}>
                <span class="u-dock-dot" aria-hidden="true" />
              </Show>
              <Show when={t.tab === "more" && moreN()}>
                {(n) => (
                  <b class={{ "u-dock-n": true, num: true, bad: !well() }} aria-hidden="true">
                    {n()}
                  </b>
                )}
              </Show>
              <Show when={t.tab === "home" && dockCount(unread())}>
                {(n) => (
                  <b class="u-dock-n num" aria-hidden="true">
                    {n()}
                  </b>
                )}
              </Show>
              <Show when={t.tab === "needs" && dockCount(needs())}>
                {(n) => (
                  <b class="u-dock-n num" aria-hidden="true">
                    {n()}
                  </b>
                )}
              </Show>
            </button>
          )}
        </For>
      </nav>
      <MoreSheet open={more()} onClose={() => setMore(false)} summary={summary} signals={signals} />
    </>
  );
}
