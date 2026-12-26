// The rebuilt setup guide: its screens over one take (take.ts), one more of them on the Mac Pill runs on
// (Permissions.tsx). Its addresses, when it opens by itself, how it closes, and everything it reads and sends are the
// guide's as before (state.ts, host.ts, live.ts); this is how it is drawn.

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
import { Agent, agentRows } from "./Agent";
import { Connect } from "./Connect";
import { Join, printed } from "./Join";
import { useHere } from "./here";
import { joinOffered } from "./offered";
import { Meet } from "./Meet";
import { allowedOf, latched } from "./mac";
import { Name } from "./Name";
import { Permissions } from "./Permissions";
import { Phone } from "./Phone";
import { Ready } from "./Ready";
import { Bar, Room, wide } from "./Room";
import { sampled } from "./sample";
import { Take } from "./take";
import type { Act } from "./take";

const ACT: Readonly<Record<OnboardingStep, Act>> = { welcome: "meet", how: "meet", join: "join", assistant: "name", harnesses: "power", permissions: "mac", devices: "phone", agent: "agent", ready: "ready" };
/** The things setup does, in order: what the bar lists. The third only where it is in the guide (mac.ts). */
const STEPS = [
  { id: "assistant", label: "Name", h: "Name your assistant" },
  { id: "harnesses", label: "Connect", h: "Connect what you already use" },
  { id: "permissions", label: "Permissions", h: "Let Pill use this Mac" },
  { id: "devices", label: "Phone", h: "Add your phone" },
] as const;
/** How long the Permissions step's address waits to know whether it is in the guide, once the hub has said what it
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
  // Whether the Permissions step is in this visit's guide: kept as first told (mac.ts `latched`).
  const [mac, setMac] = createSignal<boolean | undefined>(undefined, { ownedWrite: true });
  let stood = untrack(step);
  createEffect(
    () => ({ now: s.mac.listed(), at: step() }),
    ({ now, at }) => {
      const past = stood === "harnesses" && (at === "devices" || at === "ready");
      stood = at;
      setMac((was) => latched(was, now, past));
    },
  );
  const resumed = resumeStep(untrack(progress), Date.now()) !== null;
  const steps = createMemo(() => STEPS.filter((x) => x.id !== "permissions" || mac() === true));
  // Its address where it does not belong, or is not known to in time: on to the next.
  createEffect(
    () => (step() !== "permissions" || mac() === true ? null : mac() === false ? 0 : status()?.features && !resumed ? TELL_MS : LONG_MS),
    (wait) => {
      if (wait === null) return;
      if (!wait) return void openOnboarding("devices", undefined, { replace: true });
      const t = setTimeout(() => setMac((was) => was ?? false), wait);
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
  /** The screen drawn: none while that step's address waits. */
  const shown = createMemo(() => (step() === "permissions" && mac() !== true ? null : step()));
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
    allowed: mac() === true ? allowedOf(s.mac.rows()).on : -1,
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
  const done = (id: (typeof STEPS)[number]["id"]) => (id === "permissions" ? allowedOf(s.mac.rows()).on > 0 : s.done()[id]);
  return (
    <SetupContext value={s}>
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
            <Connect s={s} onNext={() => openOnboarding(mac() === true ? "permissions" : "devices")} />
          </Match>
          <Match when={shown() === "permissions"}>
            <Permissions s={s} />
          </Match>
          <Match when={step() === "devices"}>
            <Phone s={s} />
          </Match>
          <Match when={step() === "agent"}>
            <Agent s={s} />
          </Match>
          <Match when={step() === "ready"}>
            <Ready s={s} take={take} mac={mac() === true} />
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
                  {/* four do not fit a narrow window: the one it is on, and how far that is (flow.css) */}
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
