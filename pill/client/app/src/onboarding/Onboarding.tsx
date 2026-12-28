// The setup guide's frame (`OnboardingHost`, mounted once in `App`): drawn over Home while the address is
// `#/onboarding/...`, as a modal (ui-sdk's Dialog: the page behind it inert, Escape closes it). It opens by itself only
// once the device's copy is known to be the workspace's (the app's one first-sync guard: `syncSettled()` held steady,
// the first sync's screen down) on a workspace that cannot run anything, holds no thread and no project, and was never closed here. It can always be opened again by hand: Home's
// setup card, Settings, or its address.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Dialog, DialogContent } from "@ui-sdk/solid/dialog";
import { place } from "../route";
import { status, useListLoaded } from "../sync";
import { announce } from "../shell/Announcer";
import { syncSettled, useHubSetup, useSteady, useSync } from "../shell/hub";
import { LOCKUP } from "../ui";
import { THEMES, setTheme, shownTheme } from "../theme";
import { STEPS } from "./data";
import type { OnboardingStep } from "./data";
import { WELCOME_SEEN, navIndex, navStepOf, resumeStep, shouldAutoOpenOnboarding } from "./state";
import { progress, useSetup } from "./live";
import { SetupContext } from "./context";
import { GuidePick } from "./ApiSources";
import { closeOnboarding, forgetVisit, isOnboardingOpen, markSeen, setGuideDecided } from "./host";
import { Go, I, Lanes, Seg, narrow, openOnboarding, upTo } from "./parts";
import { AssistantStep, BeatStep, ReadyStep, Welcome } from "./steps";
import { HarnessesStep } from "./HarnessesStep";
import { DevicesStep, useVia } from "./DevicesStep";
import { AgentStep } from "./AgentStep";
import { Side, resetMini } from "./MiniPreview";
import { resetTour } from "./tour";
import { resetProgress } from "./live";
import { Flow } from "./flow/Flow";
import { flowOn } from "./flow/on";
import { ReviewFlow, flowRun } from "./flow/ReviewFlow";
import { hasFeature } from "../features";
import { REVIEW } from "../kit/pieces";
import "./onboarding.css";
import "./flow/flow.css";

/** The lockup, its gradient ids its own: the sidebar's lockup is in the document too, and an id is one element's. */
const ONB_LOCKUP = LOCKUP.replace(/(id="|url\(#)(lk[dl][bc])/g, "$1onb-$2");

const seen = (): string | null => {
  try {
    return localStorage.getItem(WELCOME_SEEN);
  } catch {
    return null;
  }
};

/**
 * Opens the guide by itself when it should (decided once), and marks it seen whenever it is left: by Later, Start,
 * Escape, Back, or any other screen opened over it. First of all where macOS quit Pill to apply a permission asked for
 * at its step (`resumeStep`): there again, whether or not the guide was closed here before.
 */
function useAutoOpen(): void {
  const hub = useHubSetup();
  const threads = useListLoaded(() => ({ kind: "thread", limit: 1 }));
  const projects = useListLoaded(() => ({ kind: "project", limit: 1 }));
  // The same guard as Home's setup card: never decided under the first sync's screen, nor on a newly paired device's
  // empty first lists before its first whole catch-up (and the lists it filled) have come.
  const sync = useSync();
  const settled = useSteady(() => syncSettled() && !sync().gate && threads() !== undefined && projects() !== undefined);
  let decided = false;
  createEffect(
    () => ({ settled: settled(), spoke: !!status()?.features, ready: hub.setup().ready, threads: threads()?.length, projects: projects()?.length }),
    ({ spoke, ...f }) => {
      if (decided) return;
      const back = isOnboardingOpen() ? null : resumeStep(progress(), Date.now());
      if (back) {
        // Not before the hub has said that step is still offered.
        if (!f.settled || !spoke) return;
        if (REVIEW || (flowOn() && hasFeature("onboarding_permissions"))) {
          decided = true;
          setGuideDecided(true);
          return openOnboarding(back, undefined, { replace: true });
        }
      }
      const d = shouldAutoOpenOnboarding({ ...f, seen: seen() });
      if (d === "wait") return;
      decided = true;
      if (d === "open" && !isOnboardingOpen()) openOnboarding("welcome", undefined, { replace: true });
      setGuideDecided(true);
    },
  );
  let was = false;
  createEffect(
    () => place().screen.kind === "onboarding",
    (open) => {
      if (was && !open) {
        markSeen();
        forgetVisit();
      }
      was = open;
    },
  );
}

/** The guide's frame and its screens. */
function Guide(): JSX.Element {
  const s = useSetup();
  const at = () => {
    const sc = place().screen;
    // The rebuilt guide's Memory and Permissions are no steps of this one: their address is Devices here. Nor is its connect screen.
    return sc.kind === "onboarding" ? { step: sc.step === "memory" || sc.step === "permissions" ? ("devices" as OnboardingStep) : sc.step === "join" ? "welcome" : sc.step, beat: sc.beat ?? 1 } : { step: "welcome" as OnboardingStep, beat: 1 };
  };
  const step = () => at().step;
  const cur = () => navStepOf(step(), s.done());
  const [menu, setMenu] = createSignal(false, { ownedWrite: true });
  const via = useVia(s);
  // Each move puts focus on the screen's heading, the guide's one h1, and the screen back at its top.
  let frame: HTMLDivElement | undefined;
  const key = createMemo(() => `${step()}-${at().beat}`);
  let moves = 0;
  createEffect(key, () => {
    setMenu(false);
    // On a narrow screen the steps are one line of lanes, drawn for the eye: where the screen stands is said once a move
    // lands (not on opening, where the heading is read). Wider, the step bar's current step is read with the heading.
    if (moves++ > 0 && narrow()) announce(progressWords());
    // Two frames: the new screen's parts are drawn by then, so its heading (not the one leaving) takes the focus. Checked
    // once more a frame later, in case the screen leaving took it with it.
    const toHeading = () => {
      const h = frame?.querySelector("#onb-h") as HTMLElement | null;
      if (h && document.activeElement !== h) h.focus({ preventScroll: true });
    };
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        frame?.closest(".onbw")?.scrollTo({ top: 0 });
        toHeading();
        requestAnimationFrame(() => {
          const at = document.activeElement;
          if (!at || at === document.body || !frame?.closest(".onb")?.contains(at)) toHeading();
        });
      }),
    );
  });
  const title = () => {
    const st = step();
    return st === "welcome" ? "Welcome to Pill" : st === "how" ? "How it works" : st === "agent" ? "Hand it to your agent" : (STEPS.find((x) => x.id === st)?.label ?? "Set up Pill");
  };
  createEffect(title, (t) => {
    document.title = `${t} - Set up Pill`;
    return () => (document.title = "pill.dev");
  });
  const later = () => void closeOnboarding();
  const progressWords = () =>
    step() === "welcome" ? "How it works" : step() === "how" ? `How it works, idea ${at().beat} of 5` : step() === "agent" ? "With your agent" : `${STEPS.find((x) => x.id === cur())?.label ?? ""}, step ${navIndex(cur()) + 1} of ${STEPS.length}`;
  // The phone's Menu is a modal sheet: the keyboard goes into it, Tab stays in it, and Escape closes the sheet alone
  // (never the guide under it), the keyboard back on Menu. Caught on the window before the guide's own dialog hears it.
  let menuButton: HTMLButtonElement | undefined;
  let sheet: HTMLDivElement | undefined;
  const closeMenu = () => {
    setMenu(false);
    // The keyboard back on Menu once the sheet is gone. Menu is read from the page each time (never a kept reference,
    // which a header drawn again leaves behind), and asked again each frame for a short while: a focus asked while it
    // cannot take it yet (the sheet still leaving, a part over it still inert) lands nowhere and says nothing, and the
    // guide's own dialog, finding the focus dropped, may move it. Done once Menu has it two frames running.
    const menuB = () => (frame?.querySelector(".onb-menu-b") ?? menuButton ?? null) as HTMLButtonElement | null;
    const lost = (at: Element | null) => !at || at === document.body || at === frame?.closest(".onb") || !frame?.closest(".onb")?.contains(at) || !!at.closest(".onb-sheet");
    let held = 0;
    let tries = 0;
    const back = () => {
      if (menu()) return;
      const b = menuB();
      const at = document.activeElement;
      if (b && at === b) {
        if (++held >= 2) return;
      } else {
        held = 0;
        if (b?.isConnected && lost(at) && !b.closest("[inert]")) b.focus({ preventScroll: true });
      }
      if (++tries < 30) requestAnimationFrame(back);
    };
    requestAnimationFrame(back);
  };
  createEffect(
    () => menu() && narrow(),
    (on) => {
      if (!on) return;
      requestAnimationFrame(() => (sheet?.querySelector("a, button") as HTMLElement | null)?.focus());
      const keys = (e: KeyboardEvent) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopImmediatePropagation();
          closeMenu();
          return;
        }
        if (e.key !== "Tab" || !sheet) return;
        const all = [...sheet.querySelectorAll<HTMLElement>("a[href], button:not([disabled]), [tabindex='0']")].filter((x) => x.tabIndex !== -1);
        if (!all.length) return;
        const at = all.indexOf(document.activeElement as HTMLElement);
        if (e.shiftKey ? at <= 0 : at === -1 || at === all.length - 1) {
          e.preventDefault();
          all[e.shiftKey ? all.length - 1 : 0]!.focus();
        }
      };
      window.addEventListener("keydown", keys, true);
      return () => window.removeEventListener("keydown", keys, true);
    },
  );
  const StepLinks = () => (
    <For each={STEPS}>
      {(x) => {
        const done = () => s.done()[x.id];
        return (
          <Go step={x.id === "how" ? "welcome" : x.id} class="onb-st" current={cur() === x.id}>
            <Show when={done()}>
              <I i="i-check" s />
            </Show>
            {x.label}
            <Show when={done()}>
              <span class="onb-vh">, done</span>
            </Show>
          </Go>
        );
      }}
    </For>
  );
  const laneStates = () => STEPS.map((x, i) => (i === navIndex(cur()) ? "c" : s.done()[x.id] ? "d" : ""));
  return (
    <SetupContext value={s}>
      <GuidePick s={s} />
      <div ref={(el: HTMLDivElement) => (frame = el)} class="onb-frame" style={{ display: "contents" }}>
        <header class="onb-bar">
          <button type="button" class="onb-logo" aria-label="Pill setup, back to the start" onClick={() => openOnboarding("welcome")}>
            <span class="wmk" innerHTML={ONB_LOCKUP} />
          </button>
          <nav class="onb-steps" aria-label="Setup steps">
            <StepLinks />
          </nav>
          <div class="onb-bar-r">
            <Seg label="Theme" value={shownTheme()} options={THEMES} onPick={(v) => setTheme(v as "dark" | "light" | "system")} />
            <Show when={step() !== "ready"}>
              <button type="button" class="onb-lk onb-later" onClick={later}>
                Later
              </button>
            </Show>
          </div>
          <button ref={(el: HTMLButtonElement) => (menuButton = el)} type="button" class="onb-ib onb-menu-b" aria-label="Menu" aria-haspopup="dialog" aria-expanded={menu() ? "true" : "false"} onClick={() => setMenu(true)}>
            <I i="i-more" />
          </button>
        </header>
        <div class="onb-prog">
          <Show
            when={step() === "welcome" || step() === "how"}
            fallback={
              <>
                <span>{step() === "agent" ? "With your agent" : (STEPS.find((x) => x.id === cur())?.label ?? "")}</span>
                <Lanes states={laneStates()} label={`Step ${navIndex(cur()) + 1} of ${STEPS.length}`} />
              </>
            }
          >
            <span>How it works</span>
            <Show when={step() === "how"}>
              <Lanes states={upTo(at().beat)} label={`Idea ${at().beat} of 5`} />
            </Show>
          </Show>
        </div>
        <main class="onb-stage" data-step={step()}>
          <Switch>
            <Match when={step() === "welcome"}>
              <Welcome />
            </Match>
            <Match when={step() === "how"}>
              <BeatStep n={at().beat} />
            </Match>
            <Match when={step() === "assistant"}>
              <AssistantStep s={s} />
            </Match>
            <Match when={step() === "harnesses"}>
              <HarnessesStep s={s} />
            </Match>
            <Match when={step() === "devices"}>
              <DevicesStep s={s} />
            </Match>
            <Match when={step() === "agent"}>
              <AgentStep s={s} />
            </Match>
            <Match when={step() === "ready"}>
              <ReadyStep s={s} />
            </Match>
          </Switch>
          <Side step={step()} beat={at().beat} s={s} canPair={via.canPair()} move={via.move()} />
        </main>
        <Show when={menu() && narrow()}>
          <div
            class="onb-sheet"
            onClick={(e) => {
              if (e.target === e.currentTarget) closeMenu();
            }}
          >
            <div ref={(el: HTMLDivElement) => (sheet = el)} class="onb-sheet-in" role="dialog" aria-modal="true" aria-labelledby="onb-sheet-t">
              <div class="onb-sheet-h">
                <h2 id="onb-sheet-t">Set up Pill</h2>
                <button type="button" class="onb-ib" aria-label="Close" title="Close" onClick={closeMenu}>
                  <I i="i-x" />
                </button>
              </div>
              <StepLinks />
              <div class="row">
                <span>Theme</span>
                <Seg label="Theme" value={shownTheme()} options={THEMES} onPick={(v) => setTheme(v as "dark" | "light" | "system")} />
              </div>
              <Show when={step() !== "ready"}>
                <button type="button" class="onb-btn onb-later" onClick={later}>
                  Finish later
                </button>
              </Show>
            </div>
          </div>
        </Show>
      </div>
    </SetupContext>
  );
}

/** The guide, mounted once in `App`: on screen while the address is `#/onboarding/...`. */
export function OnboardingHost(): JSX.Element {
  useAutoOpen();
  const open = () => place().screen.kind === "onboarding";
  return (
    <Dialog open={open()} onOpenChange={(o: boolean) => void (!o && closeOnboarding())}>
      <Show when={open()}>
        <div class={{ onbw: true, phw: narrow(), oflw: flowOn() }}>
          <DialogContent class={flowOn() ? "onb ofl" : "onb"} inline tabindex="-1" initialFocus="content" aria-labelledby="onb-h">
            <Show when={flowOn()} fallback={<Guide />}>
              <Show when={flowRun()} keyed>
                {(_run) => <Flow />}
              </Show>
            </Show>
            {REVIEW && <ReviewFlow />}
          </DialogContent>
        </div>
      </Show>
    </Dialog>
  );
}

/** For the tests and the layout lint (`window.__pill.onboarding`): open, close and read the guide; start its tour over. */
export const onboardingDebug = {
  open: (step: OnboardingStep = "welcome", beat?: number) => openOnboarding(step, beat),
  close: () => closeOnboarding(),
  isOpen: () => isOnboardingOpen(),
  reset: () => {
    resetTour();
    resetProgress();
    resetMini();
    forgetVisit();
  },
};
