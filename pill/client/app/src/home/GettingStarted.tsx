// The first minutes. A fresh workspace already has its machine (the hub's own node), so what is left to set up is
// a harness and how it gets in (its account, or an API provider). The setup guide (`src/onboarding`) opens by itself the
// first time the workspace is opened while the hub says it cannot run anything yet (`hub.status`); the card on Home
// keeps the same two steps until the first thread, with the way back into the guide.
// A harness a connected machine already has installed is offered in one tap; what is still missing is its action.

import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { openSystem } from "../settings/Settings";
import { send, the, useListLoaded, useRows } from "../sync";
import { ASSISTANT_NAME, Ic, Pg, harnessName, str } from "../ui";
import { useModel } from "../model";
import { plainWords } from "../shell/refusals";
import { syncSettled, useSteady } from "../shell/hub";
import { installedHarnesses, known, squash } from "./installedHarnesses";
import { runsNow } from "../settings/harnessAuth";
import { routingRead } from "../settings/sourcesOn";
import { useAuthOf } from "../settings/Auth";
import type { OnboardingStep } from "../onboarding/data";
import { openOnboarding } from "../onboarding/parts";
import { progress } from "../onboarding/live";
import { flowOn } from "../onboarding/flow/on";
import { sampledReady } from "../onboarding/flow/sample";

/** Set once the setup guide has been closed on this device: it is not opened again by itself (`onboarding/state.ts`). */
export const WELCOME_SEEN = "pill.welcome-seen";
const and = (names: string[]) => (names.length <= 1 ? (names[0] ?? "") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`);

interface Steps {
  added: Accessor<Row[]>;
  /** The added harnesses that can run: signed in, or on an API provider. */
  ready: Accessor<Row[]>;
  installed: Accessor<Array<{ harness: string; signedIn: boolean }>>;
  busy: Accessor<string | null>;
  whyFor: (key: string) => string | null;
  addHarness: (harness: string) => void;
}

/** What the two steps read: the harnesses added, those a machine has installed, and which of them can run. */
function useSteps(): Steps {
  const harnesses = useRows("harness", () => ({ kind: "harness", order: [{ field: "name" }] }));
  const accounts = useRows("account", () => ({ kind: "account", order: [{ field: "name" }] }));
  const [machines, setMachines] = createSignal<Row[]>([]);
  const [busy, setBusy] = createSignal<string | null>(null);
  // A tap the hub refused, said plainly beside what was tapped, until the next tap.
  const [why, setWhy] = createSignal<{ key: string; text: string } | null>(null);
  onSettled(() => {
    the()
      .read<Row>("memory.detect", {})
      .then((a) => setMachines((a.machines as Row[] | undefined) ?? []))
      .catch(() => setMachines([]));
  });
  const added = () => harnesses().filter((h: Row) => h.state !== "available");
  const has = (name: string) => added().some((h) => squash(str(h.name)) === squash(name));
  // Harnesses a machine has installed that the workspace has not added yet, each once.
  // Only harnesses Pill supports: the workspace's (available or added) and those it ships.
  const installed = createMemo(() => installedHarnesses(machines(), has, known(harnesses())));
  const addHarness = (harness: string) => {
    setBusy(harness);
    setWhy(null);
    void send("harness.add", { name: harness, version: "latest" })
      .answer.catch((e: unknown) => ({ ok: false, reason: e }) as const)
      .then((a) => {
        if (!a.ok) setWhy({ key: harness, text: plainWords((a as { reason?: unknown }).reason, `Couldn't add ${harnessName(harness)}`) });
        setBusy(null);
      });
  };
  const workspace = useRows("workspace", () => ({ kind: "workspace" }));
  const pillRouter = () => (workspace()[0]?.pill_router as Row | undefined) ?? null;
  const routing = () => routingRead(workspace()[0]?.routing);
  const { authOf } = useAuthOf(accounts, routing, pillRouter);
  const ready = () => added().filter((h) => runsNow(str(h.name), accounts(), routing(), authOf(str(h.name)), pillRouter()));
  return { added, ready, installed, busy, whyFor: (key) => (why()?.key === key ? why()!.text : null), addHarness };
}

/** The two steps: a harness, then an account. Done, each is its fact, quiet; to do, each is its way in. */
function StepList(props: { s: Steps; onOpen?: () => boolean | void | Promise<boolean | void> }): JSX.Element {
  const s = props.s;
  // Whoever opened the list may hold the way in (Welcome, while the assistant's name failed to save).
  const open = async (part: string) => {
    if ((await props.onOpen?.()) === false) return;
    openSystem(part, null, true);
  };
  return (
    <ul class="gs-steps">
      <For each={s.installed()} keyed={(h) => squash(h.harness)}>
        {(h) => (
          <li>
            <div class="gr">
              <span class="gn">
                <Pg harness={h().harness} />
                <span class="one">{harnessName(h().harness)}</span>
              </span>
              <button type="button" class="btn pri" disabled={s.busy() === h().harness} onClick={() => s.addHarness(h().harness)}>
                Add
              </button>
              <Show when={s.whyFor(h().harness)}>{(w) => <p class="why gs-why" role="alert">{w()}</p>}</Show>
            </div>
          </li>
        )}
      </For>
      {/* A harness a machine has is offered above in one tap; with none, the way in to connect one. */}
      <Show when={s.added().length || !s.installed().length}>
        <li>
          <Show
            when={s.added().length}
            fallback={
              <button type="button" class="gr" onClick={() => open("Harnesses")}>
                <span class="one">Connect a harness</span>
                <Ic i="i-chev" class="ic s" />
              </button>
            }
          >
            <div class="gr dn">
              <span class="gk">Harnesses</span>
              <span class="gv">{and(s.added().map((h) => harnessName(str(h.name))))}</span>
            </div>
          </Show>
        </li>
      </Show>
      <li>
        <Show
          when={s.ready().length}
          fallback={
            <button type="button" class="gr" onClick={() => open("Harnesses")}>
              <span class="one">Set up a harness</span>
              <Ic i="i-chev" class="ic s" />
            </button>
          }
        >
          <div class="gr dn">
            <span class="gk">Ready</span>
            <span class="gv">{and(s.ready().map((h) => harnessName(str(h.name))))}</span>
          </div>
        </Show>
      </li>
    </ul>
  );
}

/**
 * Home's first steps while the workspace has no thread yet, flat on the ground as every UUX list (no panel); `compact`
 * is the phone's, under Home's list. Said only of a workspace known to have none, on the app's one first-sync guard
 * (`syncSettled`, held steady by `useSteady`), so a device newly paired to a full workspace never flashes it before
 * its rows come. A device holding a copy decides from it at once.
 */
export function GettingStarted(props: { compact?: boolean } = {}): JSX.Element {
  const anyThread = useListLoaded(() => ({ kind: "thread", limit: 1 }));
  const none = useSteady(() => syncSettled() && anyThread()?.length === 0);
  return (
    <Show when={none()}>
      <GettingStartedCard compact={props.compact} />
    </Show>
  );
}

function GettingStartedCard(props: { compact?: boolean }): JSX.Element {
  const s = useSteps();
  // With the rebuilt guide the card is for what is left to do: once something can run, Home is Home.
  return (
    <Show when={!flowOn() || !(s.ready().length || sampledReady())}>
      <GettingStartedSteps s={s} compact={props.compact} />
    </Show>
  );
}

function GettingStartedSteps(props: { s: Steps; compact?: boolean }): JSX.Element {
  const s = props.s;
  const m = useModel();
  // Named here, or anywhere else (an agent, Settings, another device): the guide resumes past it.
  const named = () => progress().nameDone || (!!str(m.workspace()?.assistant_name).trim() && str(m.workspace()?.assistant_name).trim() !== ASSISTANT_NAME);
  // The setup guide, opened where it was left: the tour until it is seen, then the first step still to do.
  const next = (): OnboardingStep => {
    const p = progress();
    if (!p.tourDone && !named()) return "welcome";
    if (!named()) return "assistant";
    if (!s.ready().length) return "harnesses";
    return "devices";
  };
  return (
    <section class={props.compact ? "gs gs-phn" : "gs"} aria-labelledby="gs-h">
      <div class="gsh">
        <h2 id="gs-h">Set up Pill</h2>
        <button type="button" class="lk gs-guide onb-open-guide" onClick={() => openOnboarding(next())}>
          Setup guide
        </button>
      </div>
      <StepList s={s} />
    </section>
  );
}
