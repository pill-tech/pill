// The model new work starts on (`startOn.ts`), worked out from the device's copy and the hub's own word
// (`settings.defaults` `runs_on`): what a new thread's picker shows and sends, and what a new project's team starts on.

import { createEffect, createMemo, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import type { Model } from "../model";
import { status, the, useRows } from "../sync";
import { usePickerData } from "./pickerData";
import { modelState } from "./modelHarnesses";
import { assistantFor, runsAlone, runsNow, startFrom, startOn, usedModels } from "./startOn";
import type { StartOn } from "./startOn";

const str = (v: unknown): string => (typeof v === "string" ? v : "");

const HINT = "pill.model.last";

/** The model this device last sent on, kept so the next new thread opens on it before anything is read. */
export function rememberModel(v: { model?: string | null; harness?: string | null; effort?: string | null }): void {
  const kept = startFrom(v);
  if (!kept) return;
  try {
    localStorage.setItem(HINT, JSON.stringify(kept));
  } catch {
    // Storage full or off: the threads and the hub still say it.
  }
}

function hinted(): StartOn | null {
  try {
    return startFrom(JSON.parse(localStorage.getItem(HINT) ?? "null"));
  } catch {
    return null;
  }
}

/** How many of the newest threads are looked through. */
const LOOKED = 40;

export interface StartModel {
  /** What new work starts on; null while nothing resolves (`settled` says whether that is known). */
  model: Accessor<StartOn | null>;
  /** Whether the member set a default: the hub then starts on it by itself, and nothing need be sent. */
  set: Accessor<boolean>;
  /** Whether the hub was given a harness of its own: it runs a thread that names nothing. */
  bare: Accessor<boolean>;
  /** Whether a thread or a role that names this harness, and no model, runs (`startOn.ts`). */
  runsAlone: (harness: string) => boolean;
  /** Whether a thread that follows the Assistant's model, its row naming `named` ("": none), runs (`assistantFor`). Not said counts as yes. */
  assistant: (named: string) => boolean | null;
  /** Everything it is worked out from has answered: `model` null then means there is none, not that none is known yet. */
  settled: Accessor<boolean>;
}

/** `on` false: nothing is read (a sheet shut, a queue's edit). */
export function useStartModel(m: Model, on: () => boolean = () => true): StartModel {
  const data = usePickerData(m);
  const set = createMemo(() => startFrom(m.workspace()?.default_model), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
  const reads = createMemo(() => on() && !!m.workspace());
  const looks = createMemo(() => reads() && !set());
  const threads = useRows("thread", () => (looks() ? { kind: "thread", order: [{ field: "last_at", desc: true }], limit: LOOKED } : null));
  // `undefined`: not answered yet. An older hub's answer names none.
  const [hub, setHub] = createSignal<StartOn | null | undefined>(undefined, { ownedWrite: true });
  const [bare, setBare] = createSignal(false, { ownedWrite: true });
  const [assistantRuns, setAssistantRuns] = createSignal(true, { ownedWrite: true });
  const [assistantOwnRuns, setAssistantOwnRuns] = createSignal(true, { ownedWrite: true });
  const [needing, setNeeding] = createSignal<readonly string[] | null>(null, { ownedWrite: true });
  // Asked again when what the hub works it out from changes: a harness, a model or an account added or gone, on or off,
  // signed in or out; the model picked for the Assistant or as the default; what each harness runs on (`routing`); pill-router connected, switched or serving other models
  // (never its health, which a look changes every minute); the line back.
  const asks = createMemo(() => {
    if (!reads() || status()?.line !== "open") return null;
    const pr = data.pillRouter();
    return JSON.stringify([
      data.added(),
      m.models().map((r) => `${str(r.name)}:${modelState(r)}`),
      data.accounts().map((r) => `${str(r.name)}:${str(r.state)}`),
      m.workspace()?.routing ?? null,
      m.workspace()?.assistant_model ?? null,
      m.workspace()?.default_model ?? null,
      pr ? [pr.url ?? null, pr.enabled ?? null, pr.models ?? null] : null,
    ]);
  });
  let asked = 0;
  createEffect(asks, (key) => {
    if (key === null) return;
    const n = ++asked;
    the()
      .read<{ runs_on?: unknown; own_harness?: unknown; harnesses_needing_a_model?: unknown; assistant_runs?: unknown; assistant_own_runs?: unknown }>("settings.defaults", {})
      .then(
        (got) => {
          if (n !== asked) return;
          setBare(got?.own_harness === true);
          setAssistantRuns(got?.assistant_runs !== false);
          setAssistantOwnRuns(got?.assistant_own_runs !== false);
          setNeeding(Array.isArray(got?.harnesses_needing_a_model) ? got.harnesses_needing_a_model.map(String) : null);
          setHub(startFrom(got?.runs_on));
        },
        () => {},
      );
  });
  const walled = createMemo(() => new Set(m.projects().filter((p) => !!p.compartment).map((p) => str(p.id))));
  const model = createMemo((): StartOn | null => {
    if (!on()) return null;
    if (!looks()) return set();
    const index = data.index();
    return startOn({ set: null, used: usedModels(threads(), walled()), hint: hinted(), hub: hub() ?? null, runs: (v) => runsNow(index, v) });
  });
  const assistant = (named: string) => assistantFor(startFrom(m.workspace()?.assistant_model), named, assistantRuns(), assistantOwnRuns());
  return { model, set: () => !!set(), bare, assistant, runsAlone: (harness) => runsAlone(harness, needing(), set(), data.index()), settled: () => !!m.workspace() && (!!set() || hub() !== undefined) };
}
