// Now, at the head of a project's Overview (`ProjectOverview.tsx`): what waits on the member, what is being worked on and
// what was told, one list at a time under a switch whose counts are the project's pulse. Three rows at most (two on a
// phone), so the outcomes under it start at the same height however busy the project is. The rows are an overview's own
// (`glance/Glance.tsx`), with every guard they have; which list is open is `nowLists.ts`'s.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { AskRows, NoticeRows, WorkRows, useAsksHere, useAtWork, useTold } from "../glance/Glance";
import type { Ranked } from "../glance/Glance";
import "../i18n/catalogs/en/home";
import "../i18n/catalogs/en/outcomes";
import { t } from "../i18n/t";
import { useCounts } from "../outcome/useCounts";
import { go, phone } from "../route";
import { status, the, workingSetActive } from "../sync";
import { Ic, str } from "../ui";
import { nowShown, opensOn } from "./nowLists";
import type { Now, NowCounts } from "./nowLists";

/** The list a member last chose in each project, for a step back to its page. */
const chosen = new Map<string, Now>();
/** How long the lists have to come in before the one opened on is settled. */
const SETTLE_MS = 500;
/** How long after a finger's press the band keeps its height, for the press after it. */
const PRESS_MS = 1_200;
/** The one list of the band's that the hub counts. */
const NOTICES = "notices";

const WORDS = {
  waiting: { name: "home.glance.waitingOnYou", short: "outcomes.now.you", none: "outcomes.now.noneWaiting", all: "common.inbox" },
  working: { name: "home.glance.workingNow", short: "outcomes.now.working", none: "outcomes.now.noneWorking", all: "common.queue" },
  notices: { name: "common.notices", short: "common.notices", none: "outcomes.now.noNotices", all: "common.inbox" },
} as const satisfies Record<Now, Record<string, string>>;

/** `back`: the page is come back to, so the list chosen on it is open. `rankOf`: the rank of the outcome a thread works on. */
export function NowBand(props: { project: string; back: boolean; rankOf: (thread: Row) => Ranked | null }): JSX.Element {
  const asks = useAsksHere(props);
  const working = useAtWork(props);
  const { told, listed, projectOf } = useTold(props);
  const most = () => (phone() ? 2 : 3);
  // Every ask and every thread at work is held here; of the notices only the newest of every project's, so how many there
  // are is the hub's to say. The page that says it brings the ones drawn.
  const saidOf = useCounts(
    () => [NOTICES],
    createMemo(() => new Map([[NOTICES, new Map(listed().map((n) => [str(n.id), Number(n.created_rev ?? 0)]))]])),
    () => the().noticesPage({ project: untrack(() => props.project), limit: most() }),
  );
  /** How many notices there are, or null until it is known: what the device happens to hold is never drawn as the count. */
  const notices = createMemo<number | null>(() => {
    // Before the hub has said what the device holds of them, that is no count either: opened offline, or before the welcome.
    if (!workingSetActive()) return status()?.caughtUp ? told().length : null;
    const said = saidOf().get(NOTICES)?.total;
    return said === undefined ? null : Math.max(told().length, said - (listed().length - told().length));
  });
  const counts = createMemo<NowCounts>(() => ({ waiting: asks().length, working: working().length, notices: notices() ?? told().length }));
  /** A list's count as it is drawn. */
  const count = (k: Now) => (k === "notices" ? notices() : counts()[k]);

  // The pointer over the band, or a finger just off it: its height is kept, so a second press never lands on an outcome that
  // slid up.
  const [held, setHeld] = createSignal(false, { ownedWrite: true });
  const [floor, setFloor] = createSignal(0, { ownedWrite: true });
  let band: HTMLElement | undefined;
  let letGo: ReturnType<typeof setTimeout> | undefined;
  const keep = () => {
    clearTimeout(letGo);
    setHeld(true);
    setFloor((h) => Math.max(h, band?.offsetHeight ?? 0));
  };
  const release = () => {
    clearTimeout(letGo);
    setHeld(false);
    setFloor(0);
  };
  createEffect(counts, () => void (untrack(held) && setFloor((h) => Math.max(h, band?.offsetHeight ?? 0))));

  // Worked out as the page is opened, once what the device holds is in; from then on it changes by a press alone.
  const [settled, setSettled] = createSignal(false, { ownedWrite: true });
  const settling = setTimeout(() => setSettled(true), SETTLE_MS);
  onCleanup(() => (clearTimeout(settling), clearTimeout(letGo)));
  const [picked, setPicked] = createSignal<Now | null>(untrack(() => (props.back ? chosen.get(props.project) : null)) ?? null, { ownedWrite: true });
  untrack(() => props.back) || chosen.delete(untrack(() => props.project));
  const first = createMemo<{ at: Now | null; kept: boolean }>((was) => {
    const at = opensOn(counts());
    // Emptied whole, and nobody over it: what comes next opens it anew.
    if (was?.kept && (at || held())) return was;
    return { at, kept: !!at && settled() && !!status()?.caughtUp };
  });
  const open = createMemo<Now | null>(() => (opensOn(counts()) || held() ? (picked() ?? first().at) : null));
  const shown = createMemo(() => nowShown(counts(), open(), held()));
  const pick = (v: Now) => {
    chosen.set(props.project, v);
    setPicked(v);
  };

  const seeAll = (of: Now) => go({ project: props.project, screen: { kind: of === "working" ? "queue" : "needs" } });
  const all = (of: Now, cls: string) => (
    <button type="button" class={`lk gl-more ${cls}`} onClick={() => seeAll(of)}>
      {t(WORDS[of].all)}
      <Ic i="i-chev" class="ic s" />
    </button>
  );
  const label = (k: Now) => (
    <>
      <span class="nb-w">{t(WORDS[k].name)}</span>
      <span class="nb-s">{t(WORDS[k].short)}</span>
      <Show when={count(k) !== null}>
        <b class={{ num: true, yours: k === "waiting" && counts().waiting > 0 }}>{count(k)}</b>
      </Show>
    </>
  );
  return (
    <Show when={open()}>
      {(k) => (
        <section
          class="gl-p nb"
          aria-label={t("outcomes.now.label")}
          ref={(el: HTMLElement) => (band = el)}
          style={{ "min-height": floor() ? `${floor()}px` : undefined }}
          onPointerEnter={(e) => e.pointerType !== "touch" && keep()}
          onPointerLeave={(e) => e.pointerType !== "touch" && release()}
          onPointerDown={(e) => {
            if (e.pointerType !== "touch") return;
            keep();
            letGo = setTimeout(release, PRESS_MS);
          }}
        >
          <div class="gl-h">
            <Show when={shown().length > 1} fallback={<h2 class="nb-one">{label(k())}</h2>}>
              <SegmentedControl class="u-seg nb-seg" aria-label={t("outcomes.now.label")} value={k()} onValueChange={(v: string | null) => v && pick(v as Now)}>
                <For each={shown()}>
                  {(s) => (
                    <SegmentedControlItem value={s} aria-label={count(s) === null ? t(WORDS[s].name) : t("common.kit.pair", { what: t(WORDS[s].name), value: String(count(s)) })}>
                      {label(s)}
                    </SegmentedControlItem>
                  )}
                </For>
              </SegmentedControl>
            </Show>
            {all(k(), "nb-top")}
          </div>
          <Show when={counts()[k()]} fallback={<p class="nb-none">{t(WORDS[k()].none)}</p>}>
            <Switch>
              <Match when={k() === "waiting"}>
                <AskRows asks={asks().slice(0, most())} everywhere={false} />
              </Match>
              <Match when={k() === "working"}>
                <WorkRows threads={working().slice(0, most())} everywhere={false} rankOf={props.rankOf} />
              </Match>
              <Match when={k() === "notices"}>
                <NoticeRows notices={told().slice(0, most())} projectOf={projectOf} everywhere={false} />
              </Match>
            </Switch>
            <Show when={counts()[k()] > most()}>{all(k(), "nb-end")}</Show>
          </Show>
        </section>
      )}
    </Show>
  );
}
