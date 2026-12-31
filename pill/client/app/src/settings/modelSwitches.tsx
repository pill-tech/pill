// A model's switch, as every list of models in Settings has it (an account's or a provider's, a harness's on one source
// or on several, pill-router's): it moves as it is pressed and is never disabled, so the keyboard stays on it; what the
// hub makes of it is said on its own row (`steady.ts` has the rules).

import { Show, createEffect, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { send } from "../sync";
import { onHubSwitch } from "../shell/hubSwitch";
import { plainWords } from "../shell/refusals";
import { dismissToast, toast } from "../kit/Toast";
import { str } from "../ui";
import { limitWords, presses } from "./steady";
import type { Move } from "./steady";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import "../design/add-models.css";

/** How long a write may be out before its row says so. */
const SAVING_MS = 600;
/** A row that never says the revision its write was applied at is taken at its word after this. */
const LATE_MS = 30_000;

/** Which hub it is, counted: heard for as long as the app runs, so a write left waiting by a page since gone hears it too. */
let hub = 0;
onHubSwitch(() => void hub++);

export interface SwitchesOf {
  /** Whose switches these are (an account's, a harness's on one source): another, and nothing said of the last stands. */
  lane: () => string;
  /** What a press sends, as it is pressed: a write that waits for the one before it goes where it was meant to. */
  command: (key: string, on: boolean) => { name: string; args: Record<string, unknown> };
  /** The revision of the row these switches are read from, as the device holds it. */
  rev: () => number;
  /** A model as its row names it, for what is said away from the row. */
  named: (key: string) => string;
}

/** Whether a switch's row is there to be read: the list left, or the row scrolled off, its refusal is a toast as well. */
function inSight(key: string): boolean {
  const row = document.querySelector(`[data-model="${CSS.escape(key)}"]`);
  if (!row) return false;
  const b = row.getBoundingClientRect();
  return b.height > 0 && b.bottom > 0 && b.top < innerHeight;
}

type Held = Move | string | true;
/** What is held of each key, a signal a key, made as its row first reads it: a change tells that row and no other. */
function perKey<V extends Held>() {
  const cells = new Map<string, { read: () => V | null; write: (value: V | null) => void }>();
  const held = new Map<string, V>();
  const put = (key: string, value: V | null) => {
    if (value === null) held.delete(key);
    else held.set(key, value);
    cells.get(key)?.write(value);
  };
  return {
    get: (key: string): V | null => {
      let cell = cells.get(key);
      if (!cell) {
        const [read, set] = createSignal<Held | null>(held.get(key) ?? null, { ownedWrite: true });
        cells.set(key, (cell = { read: read as () => V | null, write: (value) => void set(() => value) }));
      }
      return cell.read();
    },
    put,
    clear: () => [...held.keys()].forEach((key) => put(key, null)),
  };
}

export function createModelSwitches(of: SwitchesOf) {
  const [moves, setMoves] = createSignal<ReadonlyMap<string, Move>>(new Map(), { ownedWrite: true });
  const move = perKey<Move>();
  const fault = perKey<string>();
  const slow = perKey<true>();
  /** A key's move, told to its own row, and to what reads them all: the count, and the effect that lets them go. */
  const putMove = (key: string, value: Move | null) => {
    move.put(key, value);
    setMoves((was) => {
      if (value === null && !was.has(key)) return was;
      const next = new Map(was);
      if (value === null) next.delete(key);
      else next.set(key, value);
      return next;
    });
  };
  /** A key's two clocks, apart: until its write out is said to be saving, and until its row is taken at its word. */
  type Clock = Map<string, ReturnType<typeof setTimeout>>;
  const saves: Clock = new Map();
  const lates: Clock = new Map();
  const wait = (clock: Clock, key: string, run: (() => void) | null, ms = 0) => {
    clearTimeout(clock.get(key));
    clock.delete(key);
    if (run) clock.set(key, setTimeout(run, ms));
  };
  const letGo = (key: string) => {
    wait(saves, key, null);
    wait(lates, key, null);
    here.lane.forget(key);
    putMove(key, null);
    slow.put(key, null);
  };
  /** One lane's switches: what is on its way there is answered there, whatever is on screen by then. */
  interface Scope {
    of: string;
    lane: ReturnType<typeof presses>;
    /** What each key's last press sends, and its model's name, for what is said away from the row. */
    pressed: Map<string, { command: ReturnType<SwitchesOf["command"]>; named: string }>;
    /** The hub is another: nothing more of it is sent, and what comes back is said nowhere. */
    over: () => boolean;
  }
  // The refusals said away from their rows: each goes with the list it was of, never left over another one's.
  const said: string[] = [];
  const unsay = () => said.splice(0).forEach((id) => dismissToast(id));
  const scoped = (name: string): Scope => {
    const from = hub;
    const lane = presses({
      lane: name,
      send: async (key) => {
        if (scope.over()) return { ok: false };
        const c = scope.pressed.get(key)!.command;
        const a = await send(c.name, c.args).answer;
        if (a.ok) return { ok: true, rev: (a as { output?: { kind?: unknown } }).output?.kind === "skipped" ? 0 : Number((a as { rev?: unknown }).rev ?? 0) || 0 };
        const reason = str((a as { reason?: unknown }).reason);
        return { ok: false, why: limitWords(reason) || plainWords(reason, t("settingsInline.form.notChanged")) };
      },
      change: (key, move) => {
        if (scope !== here) return;
        putMove(key, move);
        wait(lates, key, null);
        if (move?.rev === null) {
          // Pressed again while one is out: it has been out since the first.
          if (!saves.has(key)) wait(saves, key, () => slow.put(key, true), SAVING_MS);
          return;
        }
        wait(saves, key, null);
        slow.put(key, null);
        if (move) wait(lates, key, () => letGo(key), LATE_MS);
      },
      fault: (key, why, on) => {
        if (scope.over()) return;
        if (scope === here) fault.put(key, why || null);
        if (why && (scope !== here || !inSight(key))) said.push(toast({ text: t(on ? "settings.modelSwitches.notTurnedOn" : "settings.modelSwitches.notTurnedOff", { named: scope.pressed.get(key)!.named }), tone: "fault" }));
      },
    });
    const scope: Scope = { of: name, lane, pressed: new Map(), over: () => from !== hub };
    return scope;
  };
  let here = scoped(untrack(of.lane));
  // Another account, source or hub: its rows' own word, whatever was pressed or refused on the last one's.
  const turn = (name: string) => {
    for (const clock of [saves, lates]) {
      clock.forEach((t) => clearTimeout(t));
      clock.clear();
    }
    here = scoped(name);
    unsay();
    setMoves(new Map());
    for (const kept of [move, fault, slow]) kept.clear();
  };
  createEffect(of.lane, (name) => void (name !== here.of && turn(name)));
  createEffect(
    () => [...moves()].filter(([, m]) => m.rev !== null && of.rev() >= m.rev).map(([key]) => key),
    (keys) => keys.forEach(letGo),
  );
  onCleanup(onHubSwitch(() => turn(here.of)));
  onCleanup(unsay);
  onCleanup(() => [saves, lates].forEach((clock) => clock.forEach((t) => clearTimeout(t))));
  return {
    on: (key: string, row: boolean): boolean => move.get(key)?.on ?? row,
    why: (key: string): string => fault.get(key) ?? "",
    saving: (key: string): boolean => slow.get(key) ?? false,
    /** How many of a list are on, `rows` each model's own word: read here, a press tells one count and not every row. */
    tally: (rows: ReadonlyMap<string, boolean>): number => {
      let n = 0;
      rows.forEach((on) => (n += Number(on)));
      moves().forEach((m, key) => (n += rows.has(key) ? Number(m.on) - Number(rows.get(key)) : 0));
      return n;
    },
    press: (key: string, on: boolean): void => {
      const name = untrack(of.lane);
      if (name !== here.of) turn(name);
      here.pressed.set(key, { command: untrack(() => of.command(key, on)), named: untrack(() => of.named(key)) });
      void here.lane.press(key, on);
    },
  };
}
export type ModelSwitches = ReturnType<typeof createModelSwitches>;

/** What a switch's row says of its last press, under the model's name: still saving, or why it went back. */
export function SwitchSays(props: { of: ModelSwitches; model: string; id: string }): JSX.Element {
  return (
    <>
      <Show when={props.of.saving(props.model)}>
        <span class="ms-saving" role="status">
          {t("settingsInline.sandboxes.saving")}
        </span>
      </Show>
      <Show when={props.of.why(props.model)}>
        {(w) => (
          <span class="acx-why fault" id={props.id} role="alert">
            {w()}
          </span>
        )}
      </Show>
    </>
  );
}
