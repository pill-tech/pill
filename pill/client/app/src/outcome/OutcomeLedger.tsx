// A project's outcomes on its Overview (`project/ProjectOverview.tsx`): every open one in priority order, and where that
// order is changed (`useOutcomeOrder.ts`). One list on the page's ground: the ranked ones, those put off for later (a quiet
// "Later" where a rank would stand), then the tasks in no outcome ("Other"). Settled ones are a fold at its foot. Each row
// says how much of its open work is active (its parts' too) and what holds it up; how many are open is said once it is
// known, never as far as the device happens to hold (`figures.ts`).
//
// The keyboard has the list as one stop: Tab reaches the row it is on (its name, its handle, Copy ID), and Up and Down go
// from name to name; on a handle they move the outcome.

import { For, Show, createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Menu, MenuContent, MenuGroup, MenuGroupLabel, MenuItem, createMenuController } from "@ui-sdk/solid/menu";
import { dragProps, pointerRefDrag } from "../attach/drag";
import { CopyIdButton } from "../CopyId";
import "../i18n/catalogs/en/home";
import "../i18n/catalogs/en/outcomes";
import "../i18n/catalogs/en/project";
import { t } from "../i18n/t";
import { Btn } from "../kit/Button";
import { onAddressChange } from "../kit/frame";
import { Empty, Skeleton } from "../kit/States";
import { OTHER_OUTCOME, go, hashOf, phone, type Place } from "../route";
import { useOtherItemCount } from "../sync";
import { Ic, str } from "../ui";
import { partsOf } from "./figures";
import type { Figure } from "./figures";
import { lines } from "./Long";
import { MOVES } from "./order";
import type { Move } from "./order";
import { OutcomeFigures } from "./OutcomeFigures";
import { PriorityInfo } from "./Priority";
import type { Figures } from "./useFigures";
import { notTheRow } from "./useOutcomeOrder";
import type { OutcomeOrder } from "./useOutcomeOrder";
import "./ledger.css";

/** Settled outcomes: a page at a time. */
const SETTLED_STEP = 20;

/** Whether each project's Settled fold was left open or closed, and the outcome last opened from its list, while the app is open. */
const folds = new Map<string, boolean>();
const opened = new Map<string, string>();

/** The outcome last opened from `project`'s list, once: what a step back to the page puts the keyboard on. */
export function takeOpened(project: string): string | null {
  const id = opened.get(project) ?? null;
  opened.delete(project);
  return id;
}

const MOVE_WORDS = { top: "outcomes.ledger.toTop", up: "outcomes.ledger.up", down: "outcomes.ledger.down", bottom: "outcomes.ledger.toBottom" } as const satisfies Record<Move, string>;
const MOVE_ICONS: Readonly<Record<Move, string>> = { top: "i-v-top", up: "i-up", down: "i-arrow-d", bottom: "i-v-bottom" };

export interface LedgerProps {
  project: string;
  /** Every outcome of the project's, parts and settled ones too, and whether they have all been read. */
  all: Accessor<Row[]>;
  loaded: Accessor<boolean>;
  open: Accessor<Row[]>;
  later: Accessor<Row[]>;
  order: OutcomeOrder;
  figures: Figures;
  /** The row the keyboard goes back to, once it is drawn. */
  back: string | null;
}

export function OutcomeLedger(props: LedgerProps): JSX.Element {
  const { order, figures } = untrack(() => ({ order: props.order, figures: props.figures }));
  // The last one settled first: a settled outcome's row changes no more.
  const settled = createMemo(() => props.all().filter((o) => !o.parent && o.state === "done").sort((a, b) => Number(b.rev ?? 0) - Number(a.rev ?? 0)));
  const parts = createMemo(() => partsOf(props.all()));
  // The tasks in no outcome: as many as the hub counts, when it says, whether or not they are held here.
  const said = useOtherItemCount(() => props.project);
  const other = createMemo<Figure & { open: number }>(() => {
    const held = figures.loose();
    return { ...held, open: Math.max(said() ?? held.open ?? 0, held.active) };
  });
  /** What the rows say is stuck, together. */
  const stuck = createMemo(() => [...props.open(), ...props.later()].reduce((n, o) => n + figures.of(str(o.id)).stuck, other().stuck));

  const some = () => props.open().length > 0 || props.later().length > 0 || other().open > 0;
  const [showSettled, setShowSettled] = createSignal(untrack(() => folds.get(props.project)) ?? null);
  // With nothing else in the list, it starts there.
  const settledOpen = () => showSettled() ?? !some();
  const [limit, setLimit] = createSignal(SETTLED_STEP);

  const placeOf = (id: string): Place => ({ project: props.project, screen: { kind: "outcome", id } });
  let box: HTMLElement | undefined;
  const names = () => [...(box?.querySelectorAll<HTMLElement>(".led-go") ?? [])];

  // The row the keyboard is on: the last one it was in, else the first.
  const [on, setOn] = createSignal<string | null>(untrack(() => props.back), { ownedWrite: true });
  const stop = createMemo(() => {
    const ids = [...props.open().map((o) => str(o.id)), ...props.later().map((o) => str(o.id)), ...(other().open > 0 ? [OTHER_OUTCOME] : []), ...(settledOpen() ? settled().slice(0, limit()).map((o) => str(o.id)) : [])];
    const id = on();
    return id && ids.includes(id) ? id : (ids[0] ?? null);
  });
  const tab = (id: string): 0 | -1 => (stop() === id ? 0 : -1);
  const keys = (e: KeyboardEvent) => {
    if ((e.key !== "ArrowUp" && e.key !== "ArrowDown") || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const all = names();
    const at = all.indexOf(e.target as HTMLElement);
    if (at < 0) return;
    e.preventDefault();
    all[at + (e.key === "ArrowUp" ? -1 : 1)]?.focus();
  };

  let back = false;
  createEffect(
    () => props.loaded() || props.all().length > 0,
    (drawn) => {
      const id = untrack(() => props.back);
      if (!drawn || !id || back) return;
      back = true;
      requestAnimationFrame(() => {
        const at = document.activeElement;
        if (!at || at === document.body) box?.querySelector<HTMLElement>(`li[data-row-id="${CSS.escape(id)}"] .led-go`)?.focus({ preventScroll: true });
      });
    },
  );

  // One Move menu for the list, opened at the handle pressed. The handle is no trigger of the menu's: that would take the
  // arrow keys, and the press a drag starts with.
  const menu = createMenuController<string>();
  onAddressChange(() => void menu.close());
  /** The row it is open for: filled while it is, as nothing else says which outcome is moved. */
  const [moving, setMoving] = createSignal<string | null>(null, { ownedWrite: true });
  let shut = 0;
  const openMove = (e: MouseEvent, id: string) => {
    // The press that closed it was on this same handle: it stays closed.
    if (e.timeStamp - shut < 300 && menu.getPayload() === id) return;
    const from = e.currentTarget as HTMLElement;
    setMoving(id);
    void menu.open({ payload: id, anchor: from }).then(() => {
      shut = performance.now();
      setMoving((at) => (at === id ? null : at));
    });
  };

  /** The row's link: a plain press goes there as any move in the app does; any other is the browser's (a new tab). */
  const link = (id: string) => ({
    href: hashOf(placeOf(id)),
    draggable: "false" as const,
    onClick: (e: MouseEvent) => {
      if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
      e.preventDefault();
      opened.set(props.project, id);
      go(placeOf(id));
    },
  });
  // Each takes the row as it is read, so a change to it is written into the link that is there: its focus stays.
  const name = (id: string, o: () => Row, extra?: JSX.Element) => (
    <span class="led-t">
      <a class="led-go" {...link(id)} tabindex={tab(id)} title={lines(str(o().title))}>
        {lines(str(o().title))}
      </a>
      {extra}
    </span>
  );
  const partsWord = (id: string) => (
    <Show when={parts().get(id)}>{(n) => (
      <span class="led-p num">
        <bdi>{t(n() === 1 ? "outcomes.ledger.parts.one" : "outcomes.ledger.parts.many", { n: n() })}</bdi>
      </span>
    )}</Show>
  );
  const copy = (id: string, o: () => Row) => <CopyIdButton id={id} kind="outcome" class="ib led-c" small tabindex={tab(id)} label={t("project.copyIdFor", { title: str(o().title) })} />;
  const refOf = (o: () => Row) => () => ({ kind: "outcome" as const, id: str(o().id), title: str(o().title) });

  return (
    <Show when={props.loaded() || props.all().length > 0} fallback={<Skeleton lines={8} />}>
      <Show
        when={some() || settled().length > 0}
        fallback={
          <Empty
            icon="h-outcome"
            title={t("project.noOutcomes")}
            text={t("project.noOutcomesHow")}
            actions={
              // Beside a composer the words are said there; a phone's page has none.
              <Show when={phone()}>
                <Btn kind="pri" onClick={() => go({ project: props.project, screen: { kind: "new" } })}>
                  {t("project.newDiscussion")}
                </Btn>
              </Show>
            }
          />
        }
      >
        <section
          class={{ led: true, "led-g": order.on() }}
          aria-labelledby="led-h"
          ref={(el: HTMLElement) => (box = el)}
          onKeyDown={keys}
          onFocusIn={(e: FocusEvent) => {
            const id = (e.target as Element).closest<HTMLElement>("li[data-row-id]")?.dataset.rowId;
            if (id) setOn(id);
          }}
        >
          <div class="led-h">
            <h2 id="led-h">{t("project.outcomes")}</h2>
            <Show when={props.open().length}>{(n) => <span class="led-hn num">{n()}</span>}</Show>
            <PriorityInfo />
            <Show when={stuck()}>{(n) => (
              <span class="led-hs num">
                <bdi>{t("home.glance.stuck", { n: String(n()) })}</bdi>
              </span>
            )}</Show>
          </div>
          <Show when={some()}>
            <ol class={{ "led-l": true, "led-ord": order.on() }} aria-label={t("project.outcomes")} ref={(el: HTMLElement) => order.list(el)}>
              <For each={order.rows()} keyed={(o) => str(o.id)}>
                {(o, i) => {
                  const id = untrack(() => str(o().id));
                  const drag = order.row(refOf(o));
                  return (
                    <li class={{ "led-r": true, lift: order.lifted() === id }} data-row-id={id} data-ranked="" draggable="true" ref={drag.ref} onDragStart={drag.onDragStart} onDragEnd={drag.onDragEnd}>
                      <Show when={order.on()}>
                        <button
                          type="button"
                          class="led-grip"
                          data-id={id}
                          tabindex={tab(id)}
                          aria-label={t("outcomes.ledger.grip", { rank: i() + 1, title: str(o().title) })}
                          aria-haspopup="menu"
                          aria-expanded={moving() === id ? "true" : "false"}
                          aria-keyshortcuts="ArrowUp ArrowDown Home End"
                          data-tip={t("outcomes.ledger.move")}
                          onClick={(e) => openMove(e, id)}
                          onKeyDown={(e) => order.key(e, id)}
                        >
                          <Ic i="i-grip" class="ic s" />
                        </button>
                      </Show>
                      <span class="led-n num">#{i() + 1}</span>
                      {name(id, o, partsWord(id))}
                      {copy(id, o)}
                      <OutcomeFigures of={figures.of(id)} />
                    </li>
                  );
                }}
              </For>
              {/* Put off for later: opened, copied and dragged as a reference as any other is, never put among the ranks. */}
              <For each={props.later()} keyed={(o) => str(o.id)}>
                {(o) => {
                  const id = untrack(() => str(o().id));
                  return (
                    <li
                      class="led-r"
                      data-row-id={id}
                      // A finger's drag is the pointer's, as a ranked row's; a phone has nowhere to drop it.
                      ref={(li: HTMLElement) => pointerRefDrag(li, { ref: () => (phone() ? null : refOf(o)()), off: notTheRow })}
                      {...dragProps(refOf(o))}
                    >
                      <span class="led-n">{t("common.later")}</span>
                      {name(id, o, partsWord(id))}
                      {copy(id, o)}
                      <OutcomeFigures of={figures.of(id)} />
                    </li>
                  );
                }}
              </For>
              <Show when={other().open > 0}>
                <li class="led-r" data-row-id={OTHER_OUTCOME}>
                  <span class="led-t">
                    <a class="led-go" {...link(OTHER_OUTCOME)} tabindex={tab(OTHER_OUTCOME)}>
                      {t("common.other")}
                    </a>
                  </span>
                  <OutcomeFigures of={other()} />
                </li>
              </Show>
            </ol>
          </Show>
          <Show when={settled().length}>
            <div class="led-done">
              <h3>
                <button
                  type="button"
                  class="led-fold"
                  aria-expanded={settledOpen() ? "true" : "false"}
                  onClick={() => {
                    const v = !settledOpen();
                    folds.set(props.project, v);
                    setShowSettled(v);
                  }}
                >
                  <span>{t("common.settled")}</span>
                  <span class="led-fold-n num">{settled().length}</span>
                  <Ic i="i-chev" class="ic s" />
                </button>
              </h3>
              <Show when={settledOpen()}>
                <ul class="led-l">
                  <For each={settled().slice(0, limit())} keyed={(o) => str(o.id)}>
                    {(o) => {
                      const id = untrack(() => str(o().id));
                      return (
                        <li class="led-r" data-row-id={id}>
                          {name(id, o)}
                          {copy(id, o)}
                        </li>
                      );
                    }}
                  </For>
                </ul>
                <Show when={settled().length > limit()}>
                  <button type="button" class="led-more num" onClick={() => setLimit((n) => n + SETTLED_STEP)}>
                    {t("common.showMore", { n: Math.min(SETTLED_STEP, settled().length - limit()) })}
                  </button>
                </Show>
              </Show>
            </div>
          </Show>
          <Menu
            controller={menu}
            presentation={phone() ? "sheet" : "popover"}
            onAction={(v: string) => {
              const id = menu.getPayload();
              if (id) order.move(id, v as Move);
            }}
          >
            <MenuContent<string> class={phone() ? "u-menu u-menu-sheet u-on-float led-move" : "u-menu u-on-float"} side="bottom" align={phone() ? "end" : "start"} sideOffset={4} collisionPadding={8} finalFocus={() => order.handle(menu.getPayload() ?? "")}>
              {(state) => {
                const id = () => state.payload ?? "";
                return (
                  <MenuGroup class="u-menu-gp">
                    <Show when={phone()}>
                      <MenuGroupLabel class="u-menu-g">{lines(str(props.open().find((o) => o.id === id())?.title))}</MenuGroupLabel>
                    </Show>
                    <For each={MOVES}>
                      {(m) => (
                        <MenuItem class="u-menu-i" value={m} disabled={!order.can(id(), m)}>
                          <Ic i={MOVE_ICONS[m]} class="u-ic" />
                          <span class="u-menu-l">{t(MOVE_WORDS[m])}</span>
                        </MenuItem>
                      )}
                    </For>
                  </MenuGroup>
                );
              }}
            </MenuContent>
          </Menu>
        </section>
      </Show>
    </Show>
  );
}
