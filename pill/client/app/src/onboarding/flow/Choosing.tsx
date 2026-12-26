// The desktop app with no Pill to show yet (`shell/workspace.ts`): it was disconnected from another device, or cannot
// read its sign-in to one. The guide's first screen again, with the choice as what there is to do, and its connect
// screen, drawn with no hub behind them. Nothing on this computer starts until the person chooses, and quitting here
// opens here again. The shell makes the window anew at each choice, so nothing here follows one.

import { Match, Show, Switch, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Announcer } from "../../shell/Announcer";
import { changed, thisWord } from "../../shell/workspace";
import type { DesktopWorkspace } from "../../shell/workspace";
import { place } from "../../route";
import { mode, shownTheme } from "../../theme";
import { hapticNotify } from "../../platform/haptics";
import { Sweep } from "../../kit/Making";
import { DisconnectOther } from "../../shell/DisconnectOther";
import { openOnboarding } from "../parts";
import { REVIEW } from "../../kit/pieces";
import { Join, printed } from "./Join";
import { Meet } from "./Meet";
import { Pane } from "./parts";
import { ReviewFlow } from "./ReviewFlow";
import { Bar, Room } from "./Room";
import type { JoinHost } from "./here";
import { Take } from "./take";
import "../onboarding.css";
import "./flow.css";

export function Choosing(props: { shell: DesktopWorkspace }): JSX.Element {
  const shell = props.shell;
  const step = createMemo(() => {
    const sc = place().screen;
    if (shell.fault) return "locked";
    return sc.kind === "onboarding" && sc.step === "join" ? "join" : "welcome";
  });
  const act = createMemo(() => (step() === "join" ? "join" : "meet"));
  const take = new Take();
  take.act = act();
  take.facts = { ...take.facts, device: printed() };
  take.pill.onShut = () => take.done && hapticNotify("success");
  createEffect(act, (a) => take.go(a));
  const [landed, setLanded] = createSignal(false, { ownedWrite: true });
  const host: JoinHost = {
    keys: () => [],
    ask: () => null,
    open: async ({ token, ...entry }) => ((await changed(shell.connect({ entry, token, local: shell.local, theme: shownTheme() }))).ok ? null : "notSaved"),
  };
  return (
    <div class="bd">
      <div class="scr pd app r27" data-mode={mode()} data-choosing={step()}>
        <div class="onbw oflw">
          <main class="onb ofl" aria-labelledby="onb-h">
            <Room take={take} step={step() === "join" ? "join" : "welcome"} shown={step} title={(st) => (st === "join" ? "Connect to another device" : st === "locked" ? "Couldn't sign in" : "Welcome to Pill")}>
              <Switch>
                <Match when={step() === "welcome"}>
                  <Meet take={take} first={false} again={<Again shell={shell} />} />
                </Match>
                <Match when={step() === "join"}>
                  <Join take={take} host={host} onLanded={setLanded} />
                </Match>
                <Match when={step() === "locked"}>
                  <Locked shell={shell} take={take} />
                </Match>
              </Switch>
            </Room>
            <Bar first={step() !== "join"} still={landed()} onBack={() => openOnboarding("welcome")} />
            {REVIEW && <ReviewFlow />}
          </main>
        </div>
      </div>
      <Announcer />
    </div>
  );
}

/** Which Pill: the one on this computer, as it was, or another device's. */
function Again(props: { shell: DesktopWorkspace }): JSX.Element {
  const [now, setNow] = createSignal<"" | "starting" | "failed">("", { ownedWrite: true });
  const start = async () => {
    if (now() === "starting") return;
    setNow("starting");
    if (!(await changed(props.shell.useThisComputer(), "start")).ok) setNow("failed");
  };
  return (
    <>
      <button type="button" class="onb-btn pri" aria-disabled={now() === "starting" ? "true" : undefined} aria-busy={now() === "starting" ? "true" : undefined} onClick={() => void start()}>
        {now() === "starting" ? "Starting Pill" : now() === "failed" ? "Try again" : props.shell.local === "unused" ? "Set up Pill" : `Use ${thisWord()}`}
      </button>
      <button type="button" class="onb-btn q" aria-disabled={now() === "starting" ? "true" : undefined} onClick={() => now() !== "starting" && openOnboarding("join")}>
        Connect to another device
      </button>
      <div class="ofl-under">
        <Show when={now() === "starting"}>
          <Sweep class="ofl-sweep" />
        </Show>
        <Show when={now() === "failed"}>
          <p class="onb-fault" role="alert">
            {`Pill couldn't start on ${thisWord()}.`}
          </p>
        </Show>
      </div>
    </>
  );
}

/** Connected, but the sign-in could not be read: the pairing is kept, and nothing is given up unless it is said here. */
function Locked(props: { shell: DesktopWorkspace; take: Take }): JSX.Element {
  const [now, setNow] = createSignal<"" | "asking">("", { ownedWrite: true });
  const [leaving, setLeaving] = createSignal(false);
  props.take.knew("");
  const again = async () => {
    if (now()) return;
    setNow("asking");
    if (!(await changed(props.shell.retry())).ok) setNow("");
  };
  return (
    <Pane
      big
      h="Couldn't sign in"
      lede={`The sign-in saved on ${thisWord()} couldn't be read.`}
      acts={
        <>
          <button type="button" class="onb-btn pri" aria-busy={now() === "asking" ? "true" : undefined} aria-disabled={now() ? "true" : undefined} onClick={() => void again()}>
            Try again
          </button>
          <button type="button" class="onb-btn q" aria-disabled={now() ? "true" : undefined} onClick={() => !now() && setLeaving(true)}>
            Choose again
          </button>
          <div class="ofl-under">
            <Show when={now()}>
              <Sweep class="ofl-sweep" />
            </Show>
          </div>
        </>
      }
    >
      {/* The pairing still holds, and the store may only be locked: asked first. */}
      <DisconnectOther open={leaving()} onClose={() => setLeaving(false)} />
    </Pane>
  );
}
