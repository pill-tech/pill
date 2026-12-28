// The rebuilt setup guide: its screens over one take (take.ts), two of them only where there is something to do there:
// past sessions to import (Memory.tsx), and the Mac Pill runs on (Permissions.tsx). Its addresses, when it opens by
// itself, how it closes, and everything it reads and sends are the guide's as before (state.ts, host.ts, live.ts); this
// is how it is drawn.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { place } from "../../route";
import { hapticNotify } from "../../platform/haptics";
import { status } from "../../sync";
import { SetupContext } from "../context";
import type { OnboardingStep } from "../data";
import { closeOnboarding } from "../host";
import { forgetResume, progress, useSetup } from "../live";
import { resumeStep } from "../state";
import { draft } from "../name";
import { useVia } from "../DevicesStep";
import { Go, I, openOnboarding } from "../parts";
import { GuidePick } from "../ApiSources";
import { Agent, agentRows } from "./Agent";
import { Connect } from "./Connect";
import { Join, printed } from "./Join";
import { useHere } from "./here";
import { joinOffered } from "./offered";
import { Meet } from "./Meet";
import { Memory } from "./Memory";
import { allowedOf, latched } from "./mac";
import { Name } from "./Name";
import { Permissions } from "./Permissions";
import { Phone } from "./Phone";
import { Ready } from "./Ready";
import { Bar, Room, wide } from "./Room";
import { sampled } from "./sample";
import { Take } from "./take";
import type { Act } from "./take";

const ACT: Readonly<Record<OnboardingStep, Act>> = { welcome: "meet", how: "meet", join: "join", assistant: "name", harnesses: "power", memory: "memory", permissions: "mac", devices: "phone", agent: "agent", ready: "ready" };
/** The things setup does, in order: what the bar lists, those of {@link Extra} only where they are in the guide. */
const STEPS = [
  { id: "assistant", label: "Name", h: "Name your assistant" },
  { id: "harnesses", label: "Connect", h: "Connect what you already use" },
  { id: "memory", label: "Memory", h: "Import your past sessions" },
  { id: "permissions", label: "Permissions", h: "Let Pill use this Mac" },
  { id: "devices", label: "Phone", h: "Add your phone" },
] as const;
type Step = (typeof STEPS)[number]["id"];
/** The steps that are not in every guide. */
const EXTRAS = ["memory", "permissions"] as const;
type ExtraId = (typeof EXTRAS)[number];
interface Extra {
  /** Whether it belongs in the guide; undefined until that is known. */
  listed: () => boolean | undefined;
  /** Its tick in the bar. */
  done: () => boolean;
  /**
   * It may be known to belong only once it was passed by, from wherever before it: not listed then, but its address,
   * asked for, still lists it. Without this it is passed by from Connect on alone.
   */
  late?: boolean;
}
const isExtra = (id: string): id is ExtraId => (EXTRAS as readonly string[]).includes(id);
/** Where a screen stands among the steps, Ready after the last; -1 for one that is none. */
const order = (id: OnboardingStep): number => (id === "ready" ? STEPS.length : STEPS.findIndex((x) => x.id === id));
/** How long such a step's address waits to know whether it is in the guide, once the hub has said what it
 *  offers; and where it may take longer: a hub that says nothing yet, or a Mac starting again after macOS quit Pill,
 *  whose first look at its permissions may take 8 seconds (the node's `CHILD_WAIT`). */
const TELL_MS = 2_000;
const LONG_MS = 10_000;

export function Flow(): JSX.Element {
  const s = sampled(useSetup());
  const via = useVia(s);
  const step = (): OnboardingStep => {
    const sc = place().screen;
    return sc.kind === "onboarding" ? (sc.step === "how" ? "welcome" : sc.step) : "welcome";
  };
  const extras: Readonly<Record<ExtraId, Extra>> = {
    memory: { listed: s.memory.listed, done: () => s.memory.rows().some((r) => r.now.state !== "new"), late: true },
    permissions: { listed: s.mac.listed, done: () => allowedOf(s.mac.rows()).on > 0 },
  };
  // Which of them are in this visit's guide: each kept as first told (mac.ts `latched`).
  const [told, setTold] = createSignal<Readonly<Partial<Record<ExtraId, boolean>>>>({}, { ownedWrite: true });
  const asked = (id: ExtraId) => extras[id].late === true && step() === id && extras[id].listed() === true;
  const inGuide = (id: ExtraId): boolean | undefined => asked(id) || told()[id];
  let stood = untrack(step);
  createEffect(
    () => ({ now: EXTRAS.map((id) => [id, asked(id), extras[id].listed()] as const), at: step() }),
    ({ now, at }) => {
      const [from, to] = [order(stood), order(at)];
      stood = at;
      setTold((was) => {
        const is = now.map(([id, ask, listed]) => [id, ask || latched(was[id], listed, from < order(id) && to > order(id) && (extras[id].late === true || from >= order("harnesses")))] as const);
        return is.some(([id, v]) => v !== was[id]) ? Object.fromEntries(is) : was;
      });
    },
  );
  const resumed = resumeStep(untrack(progress), Date.now()) !== null;
  const steps = createMemo(() => STEPS.filter((x) => !isExtra(x.id) || inGuide(x.id) === true));
  /** The step after this one. `sure` false: one not known of yet too, whose own address then waits to know. */
  const next = (from: Step, sure = true): Step => STEPS.slice(order(from) + 1).find((x) => !isExtra(x.id) || (sure ? inGuide(x.id) === true : inGuide(x.id) !== false))!.id;
  // The address of one that does not belong, or is not known to in time: on to the next.
  createEffect(
    () => {
      const id = step();
      if (!isExtra(id) || inGuide(id) === true) return "";
      return `${id} ${inGuide(id) === false ? 0 : status()?.features && !resumed ? TELL_MS : LONG_MS}`;
    },
    (waits) => {
      if (!waits) return;
      const [id, ms] = waits.split(" ") as [ExtraId, string];
      if (ms === "0") return void openOnboarding(untrack(() => next(id, false)), undefined, { replace: true });
      const t = setTimeout(() => setTold((was) => ({ ...was, [id]: was[id] ?? false })), Number(ms));
      return () => clearTimeout(t);
    },
  );
  // Nor is connecting to another device's, where this screen is on one already: the first screen.
  createEffect(
    () => step() === "join" && !!status()?.features && !joinOffered(),
    (no) => void (no && openOnboarding("welcome", undefined, { replace: true })),
  );
  // Left: opening Pill again does not come back to it.
  createEffect(step, (st) => {
    if (st !== "permissions") forgetResume();
  });
  /** The screen drawn: none while such a step's address waits. */
  const shown = createMemo(() => {
    const id = step();
    return isExtra(id) && inGuide(id) !== true ? null : id;
  });
  const act = createMemo(() => ACT[step()]);
  const take = new Take();
  const fresh = !untrack(progress).tourDone;
  take.act = untrack(act);
  take.facts = { ...take.facts, device: printed() };
  take.pill.onShut = () => take.done && hapticNotify("success");
  // A name picked comes round on it; one typed is there as it is typed.
  let turn = false;
  const facts = createMemo(() => ({
    name: (draft() ?? s.name()).trim(),
    ready: s.ready().length > 0,
    paired: s.others().length > 0,
    inviting: via.canPair(),
    agent: agentRows(s).filter((r) => r.done).length / 4,
    allowed: inGuide("permissions") === true ? allowedOf(s.mac.rows()).on : -1,
    sessions: inGuide("memory") === true ? s.memory.taken() : 0,
  }));
  const here = useHere(s);
  const [landed, setLanded] = createSignal(false, { ownedWrite: true });
  createEffect(facts, (f) => {
    take.know({ ...take.facts, ...f }, turn);
    turn = false;
  });
  createEffect(act, (a) => take.go(a));

  const at = () => steps().findIndex((x) => x.id === step());
  const back = () => {
    if (step() === "join") return openOnboarding("welcome");
    const i = step() === "ready" ? steps().length : at();
    openOnboarding(i > 0 ? steps()[i - 1]!.id : "welcome");
  };
  const done = (id: Step) => (isExtra(id) ? extras[id].done() : s.done()[id]);
  return (
    <SetupContext value={s}>
      <GuidePick s={s} />
      <Room
        take={take}
        step={step()}
        shown={shown}
        title={(st) => `${st === "welcome" ? "Welcome to Pill" : st === "join" ? "Connect to another device" : st === "agent" ? "Hand it to your agent" : st === "ready" ? "Ready" : STEPS.find((x) => x.id === st)!.h} - Set up Pill`}
        said={() => (at() < 0 ? "" : `${steps()[at()]!.label}, step ${at() + 1} of ${steps().length}`)}
      >
        <Switch>
          <Match when={step() === "welcome"}>
            <Meet take={take} first={fresh} join={joinOffered()} />
          </Match>
          <Match when={step() === "join"}>
            <Join take={take} host={here} onLanded={setLanded} />
          </Match>
          <Match when={step() === "assistant"}>
            <Name s={s} onTurn={() => (turn = true)} />
          </Match>
          <Match when={step() === "harnesses"}>
            <Connect s={s} onNext={() => openOnboarding(next("harnesses"))} />
          </Match>
          <Match when={shown() === "memory"}>
            <Memory s={s} onNext={() => openOnboarding(next("memory"))} />
          </Match>
          <Match when={shown() === "permissions"}>
            <Permissions s={s} onNext={() => openOnboarding(next("permissions"))} />
          </Match>
          <Match when={step() === "devices"}>
            <Phone s={s} />
          </Match>
          <Match when={step() === "agent"}>
            <Agent s={s} />
          </Match>
          <Match when={step() === "ready"}>
            <Ready s={s} take={take} memory={told().memory === true} mac={told().permissions === true} />
          </Match>
        </Switch>
      </Room>
      <Bar
        first={step() === "welcome"}
        still={landed()}
        onBack={back}
        end={
          <Show when={step() !== "ready" && step() !== "join"}>
            <button type="button" class="ofl-later onb-later" onClick={() => void closeOnboarding()}>
              Later
            </button>
          </Show>
        }
      >
        <Show when={step() !== "welcome" && step() !== "join"}>
          <nav class="ofl-steps" aria-label="Setup steps" data-n={steps().length}>
            <For each={steps()}>
              {(x) => (
                <Go step={x.id} class="ofl-st" current={step() === x.id}>
                  <Show when={done(x.id)}>
                    <I i="i-check" s />
                  </Show>
                  <span>{x.label}</span>
                  {/* more than three do not fit every window: the one it is on, and how far that is (flow.css) */}
                  <Show when={steps().length > 3 && step() === x.id}>
                    <span class="ofl-n" dir="auto">{`${at() + 1} of ${steps().length}`}</span>
                  </Show>
                  <Show when={done(x.id)}>
                    <span class="onb-vh">, done</span>
                  </Show>
                </Go>
              )}
            </For>
          </nav>
        </Show>
      </Bar>
    </SetupContext>
  );
}
