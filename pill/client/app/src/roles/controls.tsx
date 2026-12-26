// The controls a role is set by, one of each, as the ledger's rows and a role's own page draw them: what it runs on,
// where its threads run and how many at once. Each saves the role as it is changed and says in place why a change was
// refused.

import { Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { PlaceTargets, Row } from "@pill/sync";
import { AtOnceStepper } from "../kit/AtOnceStepper";
import { chipSpeedWord, sameValue } from "../kit/modelPick";
import { PlaceTargetPicker } from "../settings/PlaceTargetPicker";
import { sourcesOn } from "../settings/sourcesOn";
import { useAct } from "../settings/Form";
import { send } from "../sync";
import { Picker } from "../thread/Picker";
import { sourceSaid } from "../thread/effortChoice";
import { str } from "../ui";
import { atOnceOf } from "./capacity";
import { whereArgs } from "./where";
import type { Inherited } from "./where";

/** A role's harness, model, effort, speed (none: Standard) and source, as the model picker takes them. */
export const choiceOf = (r: Row | null | undefined) => ({ model: str(r?.model) || null, harness: str(r?.harness) || null, effort: str(r?.effort) || null, speed: str(r?.speed) || null, source: str(r?.source) || null, place: null });

/** What the model picker hands back for a role: a speed or a source it does not name is none. */
export type RunsOnPick = Omit<ReturnType<typeof choiceOf>, "place" | "speed" | "source"> & { speed?: string | null; source?: string | null };

/** Where a role's threads run, read once for the whole screen: every row, the page and the sheet share it. */
export type Where = { targets: Accessor<PlaceTargets | null>; inherited: Accessor<Inherited>; tight: Accessor<boolean> };

/**
 * `useAct` for a setting that may be changed again while a change to it is still out. Only the last change speaks for
 * it: `last` says whether this one still is, so an earlier one refused never undoes what was picked after it, and the
 * last one held takes an earlier one's refusal off the screen.
 */
export function useLatest(fallback: string) {
  const { why, busy, act, setWhy, rev } = useAct(fallback);
  let sent = 0;
  const change = async (args: Record<string, unknown>): Promise<{ ok: boolean; last: boolean }> => {
    const mine = ++sent;
    const ok = await act("role.update", args);
    const last = mine === sent;
    if (ok && last) setWhy("");
    return { ok, last };
  };
  return { why, busy, change, setWhy, rev };
}

/**
 * What a control shows of a role, `own` as the role's row says it. A pick is shown from the moment it is made (`hold`), and
 * the row speaks again only once it is as new as the last pick the hub took (`till`): this one, or, this one refused, the
 * one before it, whose row may still be on its way; none taken, at once. In between a row that moved for something else,
 * or for an earlier pick, still says what the member has left: shown, it would undo the pick before their eyes, and going
 * straight back to it would be no change, dropped and never sent.
 */
function useHeld<T>(role: () => Row, own: () => T) {
  const [shown, setShown] = createSignal<{ v: T }>({ v: untrack(own) }, { ownedWrite: true, equals: (a, b) => a.v === b.v });
  /** The revision the role's row is shown from: none while a pick is out. */
  const [from, setFrom] = createSignal(0, { ownedWrite: true });
  createEffect(
    () => [own(), Number(role().rev ?? 0) >= from()] as const,
    ([v, told]) => void (told && setShown({ v })),
  );
  const hold = (v: T) => {
    setFrom(Infinity);
    setShown({ v });
  };
  return { shown: () => shown().v, hold, till: (rev: number) => void setFrom(rev) };
}

/**
 * A choice the device does not draw ahead (where a role runs, what it asks first): shown as picked while the hub takes
 * it; refused, it is what the role has again, and why is said. None is what the role inherits.
 */
export function usePick(role: () => Row, cur: () => string | null, args: (next: string | null) => Record<string, unknown>) {
  const { shown, hold, till } = useHeld(role, cur);
  const { why, change, rev } = useLatest("Not changed");
  const pick = async (next: string | null) => {
    if (next === shown()) return;
    hold(next);
    const { last } = await change(args(next));
    if (last) till(rev());
  };
  return { shown, why, pick };
}

/**
 * Saves what a role runs on. `why`: the refusal, for the row to say; `value`: what the picker shows, the last pick held as
 * `useHeld` says (the picker itself drops one equal to what it shows).
 */
export function useRunsOn(role: () => Row) {
  const { why, change, rev } = useLatest("Not changed");
  const own = createMemo(() => choiceOf(role()), { equals: sameValue });
  const { shown, hold, till } = useHeld(role, own);
  return {
    why,
    value: shown,
    pick: async (c: RunsOnPick) => {
      if (!c.model) return;
      const was = shown();
      hold({ model: c.model, harness: c.harness, effort: c.effort, speed: c.speed ?? null, source: c.source ?? null, place: null });
      // Its source only where several are offered, and only one the member picked: another than the role's, or, gone back
      // to that one before the hub has answered, than the pick still out.
      const source = sourcesOn() ? (sourceSaid(c, role()) ?? sourceSaid(c, was)) : undefined;
      // The speed is always said with its model: Standard as empty, which clears the role's own.
      const { last } = await change({ role: str(role().id), model: c.model, harness: c.harness, effort: c.effort, speed: c.speed ?? "", ...(source ? { source } : {}) });
      if (last) till(rev());
    },
  };
}

/** What a role runs on: its model, the harness that runs it, its effort, its speed and, where several are offered, its source, in the one model picker. */
export function RunsOn(props: { on: ReturnType<typeof useRunsOn>; label: string }): JSX.Element {
  return (
    <span class="cr mc">
      <Picker
        placeless
        allowSource={sourcesOn()}
        none="Choose a model"
        label={(v, row) => [`${props.label}'s harness, model and effort`, chipSpeedWord(row, v)].filter(Boolean).join(", ")}
        value={props.on.value()}
        onChange={(c) => void props.on.pick(c)}
      />
    </span>
  );
}

/**
 * Whether a pointer pressed a `<select>` last (`data-ptr`): its focus is then not the keyboard's, and roles-ux.css draws
 * none. A `<select>` matches `:focus-visible` after a click too (Chromium and WebKit), so CSS alone cannot tell. The next key
 * pressed anywhere takes it off, never the focus leaving: a window left and come back to focuses the select again with no
 * key pressed, and a swipe begun on it presses it with no focus to leave, then Tab may come to it. As Roles.tsx's own
 * `RunsAt` does, for every select here: the ledger's, a role's page's and the Add sheet's.
 */
export function usePointed(): { pointed: Accessor<"" | undefined>; onPointerDown: () => void } {
  const [pressed, setPressed] = createSignal(false, { ownedWrite: true });
  const unpress = () => window.removeEventListener("keydown", onKey, true);
  const onKey = (e: KeyboardEvent) => {
    // A shortcut, or a modifier alone, is no move to the keyboard; Tab is with any (Safari's Option Tab).
    if (e.key !== "Tab" && (e.metaKey || e.ctrlKey || e.altKey || e.key === "Shift")) return;
    setPressed(false);
    unpress();
  };
  onCleanup(unpress);
  return {
    pointed: () => (pressed() ? "" : undefined),
    onPointerDown: () => {
      setPressed(true);
      window.addEventListener("keydown", onKey, true);
    },
  };
}

/**
 * Where a role's threads run, chosen in place: a place of its own, or what it inherits (the project's, else the
 * workspace's). Inheriting, it says the word alone (`Project default`), quietly: where that is is said once beside it,
 * by the strip over the ledger or by the row's own line on the role's page (`order`: its tooltip there is every place
 * it tries, in order). The choice shows at once and holds while
 * the hub takes it; refused, it goes back and says why.
 */
export function RunsAt(props: { role: Row; label: string; where: Where; order?: boolean }): JSX.Element {
  const { shown, why, pick } = usePick(
    () => props.role,
    () => str(props.role.target) || null,
    (next) => whereArgs(str(props.role.id), next),
  );
  const { pointed, onPointerDown } = usePointed();
  return (
    <span class="rx-at" data-inherit={shown() ? undefined : ""} data-ptr={pointed()} onPointerDown={onPointerDown}>
      <PlaceTargetPicker
        value={shown()}
        none={props.where.inherited().word}
        noneTitle={props.order ? props.where.inherited().chain?.full : undefined}
        short={props.where.tight()}
        label={`Where ${props.label} runs`}
        targets={props.where.targets()}
        onChange={(t) => void pick(t)}
      />
      <Show when={why()}>
        <span class="q rx-atn" role="status">
          {why()}
        </span>
      </Show>
    </span>
  );
}

/**
 * A role's limit, stepped or typed in place (kit/AtOnceStepper): saved once a step or typing ends, so a held step sends
 * its last number alone. No limit is the empty field and its floor; a step up from it starts from what runs now, so it
 * never cuts a busy role short.
 */
export function AtOnce(props: { role: Row; used: number; label: string }): JSX.Element {
  const cur = () => atOnceOf(props.role);
  // The stepper tells changes alone, against what it last told: `cur()` takes each save a moment later (sync draws
  // `role.update` of the limit at once, `sync/src/predict.ts`, over the worker's round trip), so a change back in that
  // moment (+ from no limit, then − at once) must not be checked against it here. Drawn ahead, `cur()` is the member's
  // last word while the answers land, so saves the hub merges into one row leave nothing told behind. Answers whether
  // the hub took it: a refusal shows the hub's value again.
  const save = (next: number | null) =>
    send("role.update", next === null ? { role: str(props.role.id), clear: ["at_once"] } : { role: str(props.role.id), at_once: next }).answer.then((a) => a.ok);
  return <AtOnceStepper class="rx-ao" tell="commit" value={cur()} used={props.used} label={props.label} onChange={save} />;
}
